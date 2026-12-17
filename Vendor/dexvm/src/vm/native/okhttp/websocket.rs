//! Guest callbacks stay on VM workers. The app owns all transport and TLS state.
use super::*;
use crate::vm::{browser, scheduler};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

pub(super) const HOST: &str = "Ldexvm/internal/HostWebSocket;";
pub(super) const LISTENER: &str = "Lokhttp3/WebSocketListener;";
const LIMIT: usize = 128 * 1024;
const INTERVAL: Duration = Duration::from_millis(40);

// OkHttp's abstract listener provides empty defaults for all optional overrides.
pub(super) fn default_callback(_: &mut Vm, _: &[JValue]) -> R {
    Ok(JValue::Null)
}

fn exchange(vm: &mut Vm, command: Value) -> Result<Value, NatErr> {
    if vm.websocket.is_none() {
        return Err(ioe(vm, "socket broker unavailable"));
    }
    browser::capability(vm, "websocket", command)
}

pub(super) fn connect(vm: &mut Vm, a: &[JValue]) -> R {
    let (request, listener) = (a[1], a[2]);
    if listener.is_null_ref() {
        return Err(npe(vm));
    }
    require_payload!(vm, request => Native::Request { url, method, headers, body });
    if method != "GET" || body.is_some() {
        return Err(iae(vm, "WebSocket requires GET"));
    }
    let url = url.clone();
    let command = json!({"op":"connect","url":url,"headers":headers});
    // Request.Builder normalizes wss: to https:. Preserve the same guest and
    // host destination checks as HTTP, with no plaintext fallback.
    http::check_network_url(vm, &url)?;
    let id = match exchange(vm, command) {
        Ok(reply) if reply["kind"] == "connecting" => reply["id"].as_str().map(str::to_owned),
        Err(NatErr::Fatal(e)) => return Err(NatErr::Fatal(e)),
        _ => None,
    };
    let socket = alloc(
        vm,
        HOST,
        Native::HostWebSocket {
            request,
            listener,
            id,
            running: false,
            finished: false,
        },
    )?;
    if scheduler::active(vm) && vm.registration_daemons.is_none() {
        let class = vm
            .ensure_class_by_desc("Ljava/lang/Thread;")
            .map_err(nat_fatal)?;
        let thread = JValue::Obj(vm.alloc_instance(class).map_err(nat_fatal)?);
        inv_virt(vm, thread, "<init>", "(Ljava/lang/Runnable;)V", &[socket])?;
        inv_virt(vm, thread, "start", "()V", &[])?;
    } else {
        enqueue(vm, socket)?;
    }
    Ok(socket)
}

fn enqueue(vm: &mut Vm, socket: JValue) -> R {
    if vm.deferred.len() >= 128 {
        return Err(ioe(vm, "callback queue full"));
    }
    vm.deferred.push(browser::DeferredCall {
        receiver: socket,
        runnable: socket,
        due: Instant::now() + INTERVAL,
    });
    Ok(JValue::Null)
}

pub(super) fn request(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(vm, a[0] => Native::HostWebSocket { request, .. });
    Ok(*request)
}

fn send(vm: &mut Vm, socket: JValue, mut command: Value) -> R {
    let Some(Native::HostWebSocket {
        id: Some(id),
        finished: false,
        ..
    }) = payload(vm, socket)
    else {
        return Ok(JValue::Int(0));
    };
    command["id"] = json!(id);
    let response = exchange(vm, command)?;
    Ok(JValue::Int((response["kind"] == "accepted").into()))
}
pub(super) fn text(vm: &mut Vm, a: &[JValue]) -> R {
    let value = jstr(vm, a[1])?;
    if value.len() > LIMIT {
        return Ok(JValue::Int(0));
    }
    send(vm, a[0], json!({"op":"text","text":value}))
}
pub(super) fn binary(vm: &mut Vm, a: &[JValue]) -> R {
    let bytes = bytes_of(vm, a[1]).ok_or_else(|| npe(vm))?;
    if bytes.len() > LIMIT {
        return Ok(JValue::Int(0));
    }
    send(
        vm,
        a[0],
        json!({"op":"binary","bytes":STANDARD.encode(bytes)}),
    )
}
pub(super) fn close(vm: &mut Vm, a: &[JValue]) -> R {
    let code = a[1].as_int();
    let reason = if a[2].is_null_ref() {
        String::new()
    } else {
        jstr(vm, a[2])?
    };
    if !matches!(code,1000..=1003|1007..=1014|3000..=4999) || reason.len() > 123 {
        return Err(iae(vm, "invalid WebSocket close code or reason"));
    }
    send(vm, a[0], json!({"op":"close","code":code,"text":reason}))
}
pub(super) fn cancel(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(mut vm, a[0] => Native::HostWebSocket { id, .. });
    if let Some(id) = id.take() {
        exchange(vm, json!({"op":"cancel","id":id}))?;
    }
    Ok(JValue::Null)
}

fn dispatch(vm: &mut Vm, socket: JValue, listener: JValue, event: &Value) -> R {
    match event["kind"].as_str() {
        Some("open") => {
            let headers: Vec<(String, String)> =
                serde_json::from_value(event["headers"].clone()).unwrap_or_default();
            let request = request(vm, &[socket])?;
            let response = alloc(
                vm,
                RESPONSE,
                Native::Response {
                    request,
                    code: 101,
                    message: "Switching Protocols".into(),
                    headers,
                    body: None,
                    prior: JValue::Null,
                },
            )?;
            inv_virt(
                vm,
                listener,
                "onOpen",
                "(Lokhttp3/WebSocket;Lokhttp3/Response;)V",
                &[socket, response],
            )
        }
        Some("text") => {
            let text = new_str(
                vm,
                event["text"]
                    .as_str()
                    .ok_or_else(|| NatErr::Fatal(JvmError::Fatal("invalid socket frame".into())))?,
            );
            inv_virt(
                vm,
                listener,
                "onMessage",
                "(Lokhttp3/WebSocket;Ljava/lang/String;)V",
                &[socket, text],
            )
        }
        Some("binary") => {
            let bytes = STANDARD
                .decode(event["bytes"].as_str().unwrap_or_default())
                .map_err(|_| ioe(vm, "invalid binary frame"))?;
            let value = alloc(
                vm,
                "Lokio/ByteString;",
                Native::Array(ArrayData::Byte(
                    bytes.into_iter().map(|b| b as i8).collect(),
                )),
            )?;
            inv_virt(
                vm,
                listener,
                "onMessage",
                "(Lokhttp3/WebSocket;Lokio/ByteString;)V",
                &[socket, value],
            )
        }
        Some("closed") => {
            let code = JValue::Int(event["code"].as_i64().unwrap_or(1005) as i32);
            let reason = new_str(vm, event["text"].as_str().unwrap_or_default());
            let signature = "(Lokhttp3/WebSocket;ILjava/lang/String;)V";
            vm.with_native_roots(&[listener, socket, code, reason], |vm, a| {
                inv_virt(vm, a[0], "onClosing", signature, &a[1..])?;
                inv_virt(vm, a[0], "onClosed", signature, &a[1..])
            })
        }
        Some("pending") => Ok(JValue::Null),
        _ => {
            let error = JValue::Obj(vm.throwable_of(
                "Ljava/io/IOException;",
                "WebSocket connection failed or cancelled",
            ));
            inv_virt(
                vm,
                listener,
                "onFailure",
                "(Lokhttp3/WebSocket;Ljava/lang/Throwable;Lokhttp3/Response;)V",
                &[socket, error, JValue::Null],
            )
        }
    }
}

fn events(vm: &mut Vm, socket: JValue, listener: JValue) -> Result<bool, NatErr> {
    loop {
        let wait = if scheduler::active(vm) && vm.registration_daemons.is_none() {
            5000
        } else {
            0
        };
        let event = match payload(vm, socket) {
            Some(Native::HostWebSocket { id: Some(id), .. }) => {
                let command = json!({"op":"poll","id":id,"waitMillis":wait});
                match exchange(vm, command) {
                    Ok(reply) => reply,
                    Err(NatErr::Fatal(e)) => return Err(NatErr::Fatal(e)),
                    _ => json!({"kind":"failure"}),
                }
            }
            _ => json!({"kind":"failure"}),
        };
        dispatch(vm, socket, listener, &event)?;
        if !matches!(
            event["kind"].as_str(),
            Some("pending" | "text" | "binary" | "open")
        ) {
            return Ok(true);
        }
        if !scheduler::active(vm) || vm.registration_daemons.is_some() {
            enqueue(vm, socket)?;
            return Ok(false);
        }
        if event["kind"] == "pending" {
            scheduler::sleep(vm, Instant::now() + INTERVAL)?;
        }
    }
}

pub(super) fn run(vm: &mut Vm, a: &[JValue]) -> R {
    let socket = a[0];
    require_payload!(mut vm, socket => Native::HostWebSocket { listener, running, finished, .. });
    if *running || *finished {
        return Ok(JValue::Null);
    }
    *running = true;
    let listener = *listener;
    let result = events(vm, socket, listener);
    if let Some(Native::HostWebSocket {
        running, finished, ..
    }) = payload_mut(vm, socket)
    {
        *running = false;
        *finished = !matches!(result, Ok(false));
    }
    if result.is_err() {
        let _ = cancel(vm, a);
    }
    result.map(|_| JValue::Null)
}
