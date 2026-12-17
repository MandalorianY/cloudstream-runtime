//! Map the JVM SDK's pass-through WebView interceptor to the injected browser.
use dexvm::vm::error::JvmError;
use dexvm::vm::{browser::request, object::Native, value::JValue, NatErr, NativeEntry, Vm};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

const CLASS: &str = "Lcom/lagradost/cloudstream3/network/WebViewResolver;";
pub(super) const TABLE: &[NativeEntry] = &[
    NativeEntry { class: CLASS, name: "<init>", sig: "(Lkotlin/text/Regex;Ljava/util/List;Ljava/lang/String;ZLjava/lang/String;Lkotlin/jvm/functions/Function1;J)V", instance: true, f: init },
    NativeEntry { class: CLASS, name: "intercept", sig: "(Lokhttp3/Interceptor$Chain;)Lokhttp3/Response;", instance: true, f: intercept },
];

fn init(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    // The JVM stub has no instance fields. Retain the guest resolver arguments as GC roots.
    if let JValue::Obj(id) = args[0] {
        let fields = &mut vm.arena.objects[id as usize].fields;
        if fields.is_empty() {
            fields.extend([args[1], args[3], args[5], args[6], args[7]]);
        }
    }
    Ok(JValue::Null)
}

fn safe_headers(headers: &[(String, String)]) -> Vec<(String, String)> {
    headers
        .iter()
        .filter(|(k, _)| {
            matches!(
                k.to_ascii_lowercase().as_str(),
                "referer" | "origin" | "user-agent" | "accept" | "accept-language"
            )
        })
        .cloned()
        .collect()
}

fn matched(event: &Value, matches: impl FnOnce(&str) -> bool) -> Option<Native> {
    let url = event["url"].as_str()?;
    if event["kind"] != "request"
        || event["method"].as_str().unwrap_or("GET") != "GET"
        || !url.starts_with("https://")
        || url.len() > 8192
        || !matches(url)
    {
        return None;
    }
    let headers: Vec<_> = event["headers"]
        .as_array()
        .into_iter()
        .flatten()
        .take(128)
        .filter_map(|pair| Some((pair[0].as_str()?.to_owned(), pair[1].as_str()?.to_owned())))
        .collect();
    Some(Native::Request {
        url: url.to_owned(),
        method: "GET".into(),
        headers: safe_headers(&headers),
        body: None,
    })
}

fn propagate_cancellation(vm: &mut Vm, id: u32) -> Result<(), NatErr> {
    let Some(class) = vm.object_class(JValue::Obj(id)) else {
        return Err(NatErr::Throw(id));
    };
    let cancel = vm
        .ensure_class_by_desc("Ljava/util/concurrent/CancellationException;")
        .map_err(NatErr::Fatal)?;
    if vm.is_assignable(class, cancel).map_err(NatErr::Fatal)? {
        return Err(NatErr::Throw(id));
    }
    Ok(())
}

fn evaluate(vm: &mut Vm, session: &str, script: &str, callback: JValue) -> Result<(), NatErr> {
    let reply = request(
        vm,
        json!({"op":"evaluate","session":session,"script":script}),
    )?;
    if !matches!(callback, JValue::Obj(_)) {
        return Ok(());
    }
    let value = vm.alloc_string(reply["value"].as_str().unwrap_or("null"));
    match vm.invoke_virtual_args(
        callback,
        "invoke",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        vec![value],
    ) {
        Ok(_) => Ok(()),
        // A guest callback is a notification, not the result of the HTTP call.
        // Never swallow VM failures, cancellation or resource limits.
        Err(JvmError::Uncaught(id)) => propagate_cancellation(vm, id),
        Err(error) => Err(NatErr::Fatal(error)),
    }
}

fn resolve(vm: &mut Vm, receiver: JValue, original: JValue) -> Result<Option<Native>, NatErr> {
    let Some(Native::Request {
        url,
        method,
        headers,
        body: None,
    }) = vm.payload_of(original)
    else {
        return Ok(None);
    };
    if method != "GET" || !url.starts_with("https://") || vm.browser.is_none() {
        return Ok(None);
    }
    let JValue::Obj(id) = receiver else {
        return Ok(None);
    };
    let [pattern, agent, script, callback, timeout] = vm.arena.objects[id as usize].fields[..]
    else {
        return Ok(None);
    };
    let Some(Native::Pattern { re, .. }) = matches!(pattern, JValue::Obj(_))
        .then(|| vm.payload_of(pattern))
        .flatten()
    else {
        return Ok(None);
    };
    if re.is_match(&url).unwrap_or(false) {
        return Ok(None);
    }
    let JValue::Long(millis) = timeout else {
        return Ok(None);
    };
    let duration = Duration::from_millis(millis.clamp(0, 15000) as u64);
    let deadline = Instant::now() + duration;
    let reply = request(vm, json!({"op":"create","initiallyVisible":false}))?;
    let Some(session) = reply["session"]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 128)
    else {
        return Ok(None);
    };
    let result = (|| {
        // A new host session disables page scripts by default. Android's resolver
        // opts in before loading the page so its player can request the manifest.
        request(
            vm,
            json!({"op":"javascript","session":session,"enabled":true}),
        )?;
        request(
            vm,
            json!({"op":"settings","session":session,"name":"mediaGesture","enabled":false}),
        )?;
        if let Some(Native::Str(ua)) = matches!(agent, JValue::Obj(_))
            .then(|| vm.payload_of(agent))
            .flatten()
        {
            request(
                vm,
                json!({"op":"userAgent","session":session,"value":ua.as_str()}),
            )?;
        }
        request(
            vm,
            json!({"op":"load","session":session,"url":url,"method":"GET","headers":safe_headers(&headers)}),
        )?;
        let script = match script {
            JValue::Obj(_) => match vm.payload_of(script) {
                Some(Native::Str(text)) if text.len() <= 256 * 1024 => Some(text),
                _ => None,
            },
            _ => None,
        };
        // Bound script-triggered request feedback independently of the poll size.
        let mut evaluations = 0;
        while Instant::now() < deadline {
            let started = Instant::now();
            let wait = deadline
                .saturating_duration_since(started)
                .as_millis()
                .min(2000) as u64;
            let frame = request(vm, json!({"op":"poll","session":session,"waitMillis":wait}))?;
            for event in frame["events"].as_array().into_iter().flatten().take(128) {
                if let Some(script) = &script {
                    if evaluations < 32 && event["kind"] == "request" && Instant::now() < deadline {
                        evaluations += 1;
                        evaluate(vm, session, script.as_str(), callback)?;
                    }
                }
                if let Some(found) = matched(event, |u| re.is_match(u).unwrap_or(false)) {
                    return Ok(Some(found));
                }
            }
            // Only back off when a host returns immediately without events.
            if frame["events"].as_array().is_none_or(Vec::is_empty)
                && started.elapsed() < Duration::from_millis(10)
            {
                vm.invoke_static(
                    "Ljava/lang/Thread;",
                    "sleep",
                    "(J)V",
                    vec![JValue::Long(10)],
                )
                .map_err(NatErr::Fatal)?;
            }
        }
        Ok(None)
    })();
    let _ = request(vm, json!({"op":"destroy","session":session}));
    result
}

fn intercept(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let chain = args[1];
    let Some(Native::Chain {
        request: original, ..
    }) = vm.payload_of(chain)
    else {
        return Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/IllegalArgumentException;",
            "Expected interceptor chain",
        )));
    };
    let selected = match resolve(vm, args[0], original) {
        Ok(Some(request)) => vm
            .alloc_native("Lokhttp3/Request;", request)
            .map_err(NatErr::Fatal)?,
        Err(NatErr::Throw(id)) => {
            propagate_cancellation(vm, id)?;
            original
        }
        Err(error) => return Err(error),
        Ok(None) => original,
    };
    vm.invoke_virtual_args(
        chain,
        "proceed",
        "(Lokhttp3/Request;)Lokhttp3/Response;",
        vec![selected],
    )
    .map_err(|error| match error {
        JvmError::Uncaught(id) => NatErr::Throw(id),
        other => NatErr::Fatal(other),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guest_script_exception_does_not_abort_resolution() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        vm.register_native(NativeEntry {
            class: "Ltest/ScriptCallback;",
            name: "invoke",
            sig: "(Ljava/lang/Object;)Ljava/lang/Object;",
            instance: true,
            f: |vm, args| {
                assert!(
                    matches!(vm.payload_of(args[1]), Some(Native::Str(s)) if s.as_str() == "42")
                );
                let JValue::Obj(id) = args[0] else { panic!() };
                vm.arena.objects[id as usize].fields.push(args[1]);
                Err(NatErr::Throw(
                    vm.throwable_of("Ljava/lang/IllegalStateException;", "guest"),
                ))
            },
        })
        .unwrap();
        let cb = vm
            .alloc_native("Ltest/ScriptCallback;", Native::Opaque)
            .unwrap();
        let destroyed = std::rc::Rc::new(std::cell::Cell::new(false));
        let closed = destroyed.clone();
        vm.browser = Some(std::rc::Rc::new(move |message| {
            let cmd = &message["command"];
            Ok(match cmd["op"].as_str().unwrap() {
                "create" => json!({"session":"page"}),
                "javascript" | "settings" | "load" => json!({}),
                "poll" => {
                    json!({"events":[{"kind":"request","url":"https://media.example/video.m3u8"}]})
                }
                "evaluate" => {
                    assert_eq!(
                        *cmd,
                        json!({"op":"evaluate","session":"page","script":"6*7"})
                    );
                    json!({"value":"42"})
                }
                "destroy" => {
                    closed.set(true);
                    json!({})
                }
                _ => panic!("unexpected browser operation"),
            })
        }));
        let source = vm.alloc_string("m3u8");
        let pattern = vm
            .invoke_static(
                "Ljava/util/regex/Pattern;",
                "compile",
                "(Ljava/lang/String;)Ljava/util/regex/Pattern;",
                vec![source],
            )
            .unwrap();
        let receiver = vm
            .alloc_native("Ljava/lang/Object;", Native::Opaque)
            .unwrap();
        let script = vm.alloc_string("6*7");
        init(
            &mut vm,
            &[
                receiver,
                pattern,
                JValue::Null,
                JValue::Null,
                JValue::Int(0),
                script,
                cb,
                JValue::Long(1000),
            ],
        )
        .unwrap();
        let page = vm
            .alloc_native(
                "Lokhttp3/Request;",
                Native::Request {
                    url: "https://page.example/".into(),
                    method: "GET".into(),
                    headers: vec![],
                    body: None,
                },
            )
            .unwrap();
        assert!(matches!(resolve(&mut vm, receiver, page).unwrap(),
            Some(Native::Request {url, ..}) if url == "https://media.example/video.m3u8"));
        assert!(destroyed.get());
        let JValue::Obj(id) = cb else { panic!() };
        assert_eq!(vm.arena.objects[id as usize].fields.len(), 1);
        vm.execution.cancelled = Some(std::rc::Rc::new(|| true));
        assert!(matches!(
            evaluate(&mut vm, "page", "6*7", cb),
            Err(NatErr::Fatal(_))
        ));
    }

    #[test]
    fn only_observed_https_reads_can_replace_the_request() {
        let mut event = json!({"kind":"request","url":"https://media.example/master.m3u8","method":"GET",
            "headers":[["Referer","https://page.example/"],["Cookie","private"],["Authorization","private"]]});
        let Some(Native::Request { headers, .. }) = matched(&event, |u| u.ends_with(".m3u8"))
        else {
            panic!()
        };
        assert_eq!(headers.len(), 1);
        assert!(matched(&event, |_| false).is_none());
        for (k, v) in [
            ("method", "POST"),
            ("url", "http://media.example/"),
            ("kind", "finished"),
        ] {
            let old = event[k].take();
            event[k] = json!(v);
            assert!(matched(&event, |_| true).is_none());
            event[k] = old;
        }
    }
}
