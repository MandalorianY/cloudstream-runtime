//! Build support is not permission. Never include a path, secret or guest input.
use crate::failure::Failure;
use extension_runtime_core::HostCapabilities;
use serde_json::{json, Value};

pub fn backend() -> Value {
    use dexvm::vm::{Vm, JPEG_ENCODING, NATIVE_TEXT, SYSTEM_TIMEZONE};
    let ciphers = ["DESede/CBC/PKCS5Padding", "RC4", "RSA/ECB/PKCS1Padding"]
        .into_iter()
        .filter(|name| Vm::supports_cipher_transformation(name))
        .collect::<Vec<_>>();
    json!({"jpegEncoding":JPEG_ENCODING,"nativeText":NATIVE_TEXT,
           "systemTimezone":SYSTEM_TIMEZONE,"optionalCiphers":ciphers})
}

pub fn profile(host: &HostCapabilities) -> Value {
    json!({
        "version":1,"backend":backend(),
        "services":{
            "http":host.http.is_some(),"browser":host.browser.is_some(),
            "websocket":host.websocket.is_some(),"environment":host.environment.is_some(),
            "guestMedia":host.guest_media.is_some(),"events":host.events.is_some(),
            "privateFiles":host.private_files.is_some(),"timezoneOffset":host.timezone_offset.is_some(),
            "cancellation":host.cancelled.is_some(),"memoryPressure":host.memory_pressure.is_some(),
            "exactMemoryPressure":host.exact_memory_pressure.is_some()
        }
    })
}

pub fn negotiate(available: u32, granted: u32, required: u32) -> Result<u32, Failure> {
    use crate::status::ALL_SERVICES;
    if (available | granted | required) & !ALL_SERVICES != 0 {
        return Err("invalid broker services".into());
    }
    let enabled = available & granted;
    let missing = required & !enabled;
    if missing != 0 {
        return Err(Failure::unavailable(missing));
    }
    Ok(enabled)
}

#[test]
fn music_active_is_an_environment_command_not_a_renderer_permission() {
    assert_eq!(
        command_service(&json!({"capability":"browser","command":{"op":"musicActive"}})),
        crate::status::ENVIRONMENT
    );
}

pub(crate) fn command_service(command: &Value) -> u32 {
    use crate::status::*;
    match command["capability"].as_str() {
        Some("websocket") => SOCKET,
        Some("browser")
            if dexvm::vm::browser::is_environment_operation(command["command"]["op"].as_str()) =>
        {
            ENVIRONMENT
        }
        Some("browser") => BROWSER,
        _ => 0,
    }
}

/// Restrict both direct and scheduled dispatch without disabling suspension.
pub fn admit(
    services: &HostCapabilities,
    granted: u32,
    required: u32,
) -> Result<HostCapabilities, Failure> {
    use crate::status::*;
    let mut host = services.clone();
    let mut available = 0;
    macro_rules! services {
        ($($field:ident:$bit:ident),*) => {$(
            if host.$field.is_some(){available|=$bit;}
            if granted & $bit==0{host.$field=None;}
        )*};
    }
    services!(http:HTTP,browser:BROWSER,websocket:SOCKET,environment:ENVIRONMENT,guest_media:MEDIA,events:EVENTS);
    let enabled = negotiate(available, granted, required)?;
    if let Some(submit) = host.submit.take() {
        use extension_runtime_core::resumable::{Reply, Submission};
        host.submit = Some(std::sync::Arc::new(move |request, finish| match request {
            Submission::Http(_) if enabled & HTTP == 0 => finish(Reply::Http(Err(
                extension_runtime_core::TransportFailure::Unavailable,
            ))),
            Submission::Command(command) if enabled & command_service(command) == 0 => {
                finish(Reply::Command(Err("command unavailable".into())))
            }
            _ => submit(request, finish),
        }));
    }
    Ok(host)
}
