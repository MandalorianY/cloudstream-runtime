//! Submission borrows inputs. Only the channel completion crosses the call boundary.
use super::{buffer, RuntimeBuffer, MAX_HTTP_CALLBACK_BYTES};
use extension_runtime_core::resumable::{Completion, Reply, Submission, Submit};
use extension_runtime_core::TransportFailure;
use std::{
    ffi::c_void,
    ptr,
    sync::{Arc, Weak},
};

include!("http_request.rs");

pub type Start =
    unsafe extern "C" fn(*const HttpRequest, *const RuntimeBuffer, *mut c_void, *mut c_void);
enum Ticket {
    Http(Completion, Weak<()>),
    Command(Completion),
    Media(Box<dyn FnOnce(Option<u16>) + Send>),
}

fn span(bytes: &[u8]) -> RuntimeBuffer {
    RuntimeBuffer {
        data: bytes.as_ptr(),
        length: bytes.len(),
    }
}

use crate::status::{
    EVENTS, HTTP, MAX_HTTP_REQUEST_BYTES, MAX_IDENTITY_BYTES, MAX_IDENTITY_PARTS,
    MAX_IDENTITY_PART_BYTES,
};

fn identity_size(parts: &[Vec<u8>]) -> Option<usize> {
    if !parts.is_empty() && !(2..=MAX_IDENTITY_PARTS).contains(&parts.len()) {
        return None;
    }
    parts.iter().try_fold(0, |total, part| {
        let n = part.len();
        ((1..=MAX_IDENTITY_PART_BYTES).contains(&n) && total + n <= MAX_IDENTITY_BYTES)
            .then(|| total + n)
    })
}

pub(super) fn install(
    host: &mut super::host::HostCapabilities,
    start: Start,
    user: usize,
    services: u32,
) -> Result<(), crate::host::Failure> {
    extension_runtime_core::install_scheduled(host, services, move |frame, tx| {
        // SAFETY: the callback borrows the frame for this call and owns the completion ticket.
        let ticket = Box::into_raw(Box::new(Ticket::Media(tx)));
        unsafe { start(ptr::null(), &span(frame), ticket.cast(), user as *mut _) };
    })?;
    let notify = move |data: &[u8]| unsafe {
        start(ptr::null(), &span(data), ptr::null_mut(), user as *mut _)
    };
    if services & EVENTS != 0 {
        host.events = Some(Arc::new(move |event| notify(event.to_string().as_bytes())));
    }
    Ok(())
}

pub(super) fn transport(start: Option<Start>, user: usize, services: u32) -> Submit {
    let Some(start) = start else {
        return Arc::new(|_, _| unreachable!("no services enabled"));
    };
    transport_enabled(start, user, services)
}
fn transport_enabled(start: Start, user: usize, services: u32) -> Submit {
    // Each invocation owns its submitter. Outstanding C tickets must not
    // extend that lifetime or inherit a replacement invocation's owner.
    let owner = Arc::new(());
    Arc::new(move |input, finish| match input {
        Submission::Http(request) => {
            if services & HTTP == 0 {
                return finish(Reply::Http(Err(TransportFailure::Unavailable)));
            }
            let body = request.body.as_deref();
            let proxy = request.proxy.as_ref();
            let Some(identity_bytes) = identity_size(&request.client_identity) else {
                return finish(Reply::Http(Err(TransportFailure::Limit)));
            };
            let size = request.headers.iter().fold(
                request.url.len() + request.method.len() + body.map_or(0, <[u8]>::len),
                |n, (key, value)| n.saturating_add(key.len() + value.len()),
            );
            if size.saturating_add(proxy.map_or(0, |p| p.host.len() + p.kind.len()))
                > MAX_HTTP_REQUEST_BYTES - identity_bytes
                || request.headers.len() > 128
            {
                return finish(Reply::Http(Err(TransportFailure::Limit)));
            }
            let headers: Vec<_> = request
                .headers
                .iter()
                .flat_map(|(key, value)| [span(key.as_bytes()), span(value.as_bytes())])
                .collect();
            let identity: Vec<_> = request
                .client_identity
                .iter()
                .map(|part| span(part))
                .collect();
            let input = HttpRequest {
                client_identity: identity.as_ptr(),
                client_identity_count: identity.len(),
                proxy_kind: span(proxy.map_or("", |p| p.kind).as_bytes()),
                proxy_host: span(proxy.map_or("", |p| p.host.as_str()).as_bytes()),
                proxy_port: proxy.map_or(0, |p| p.port),
                url: span(request.url.as_bytes()),
                method: span(request.method.as_bytes()),
                body: body.map(span).unwrap_or(RuntimeBuffer {
                    data: ptr::null(),
                    length: 0,
                }),
                headers: headers.as_ptr(),
                header_count: request.headers.len(),
                connect_millis: request.connect_timeout_ms.map_or(-1, i64::from),
                read_millis: request.read_timeout_ms.map_or(-1, i64::from),
                follow_redirects: request.follow_redirects.unwrap_or(true).into(),
                use_caches: request.use_caches.unwrap_or(true).into(),
                pool_epoch: request.pool_epoch,
            };
            let ticket = Box::into_raw(Box::new(Ticket::Http(finish, Arc::downgrade(&owner))));
            unsafe { start(&input, ptr::null(), ticket.cast(), user as *mut _) };
        }
        Submission::Command(command) => {
            let bit = crate::profile::command_service(command);
            if services & bit == 0 {
                return finish(Reply::Command(Err("command unavailable".into())));
            }
            let mut bytes = Vec::new();
            if command["capability"] == "websocket" {
                bytes.push(1);
            }
            if serde_json::to_writer(&mut bytes, command).is_err() || bytes.len() > 512 * 1024 {
                return finish(Reply::Command(Err("command request limit".into())));
            }
            let ticket = Box::into_raw(Box::new(Ticket::Command(finish)));
            unsafe { start(ptr::null(), &span(&bytes), ticket.cast(), user as *mut _) };
        }
    })
}

/// # Safety
/// Consume a ticket once. Both borrowed spans must be readable until return.
/// has_body distinguishes an empty successful body from no response body.
#[no_mangle]
pub unsafe extern "C" fn er_runtime_complete_v1(
    ticket: *mut c_void,
    bytes: *const u8,
    len: usize,
    body: *const u8,
    size: usize,
    has_body: u8,
) {
    if ticket.is_null() {
        return;
    }
    match *Box::from_raw(ticket.cast::<Ticket>()) {
        Ticket::Media(tx) => {
            tx(buffer(bytes, len, 2)
                .ok()
                .and_then(|b| b.try_into().ok())
                .map(u16::from_be_bytes));
        }
        Ticket::Http(finish, owner) => {
            if owner.strong_count() == 0 {
                // Consume the C ticket and settle the Rust completion without
                // reading either borrowed span after its transport has retired.
                return finish(Reply::Http(Err(TransportFailure::Cancelled)));
            }
            let reply = buffer(bytes, len, crate::status::HTTP_METADATA_BYTES)
                .ok()
                .and_then(|fields| {
                    let raw = match (has_body, size) {
                        (0, 0) => None,
                        (1, _) => Some(buffer(body, size, MAX_HTTP_CALLBACK_BYTES - len).ok()?),
                        _ => return None,
                    };
                    super::http_reply(fields, raw)
                })
                .ok_or(if len == 0 && size == 0 && has_body == 0 {
                    TransportFailure::Network
                } else {
                    TransportFailure::InvalidReply
                });
            finish(Reply::Http(reply));
        }
        Ticket::Command(finish) => {
            let reply = buffer(bytes, len, 1024 * 1024).and_then(|bytes| {
                serde_json::from_slice(bytes).map_err(|_| "invalid command response".to_owned())
            });
            finish(Reply::Command(reply));
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
impl HttpRequest {
    pub(super) fn url(&self) -> RuntimeBuffer {
        self.url
    }
}
