//! Optional, host-owned browser capability. No renderer, ecosystem or networking implementation.
#[cfg(feature = "android")]
pub use super::native::android::browser::application_context;
use super::{error::JvmError, value::JValue, NatErr, Vm};
use serde_json::json;
pub use serde_json::Value;
use std::{
    io::{self, Write},
    rc::Rc,
    time::{Duration, Instant},
};
pub type MediaCall = std::sync::Arc<dyn Fn(&[u8]) -> Option<u16> + Send + Sync>;
pub type SharedBrowserCall = std::sync::Arc<dyn Fn(&Value) -> Result<Value, String> + Send + Sync>;
pub type BrowserCall = Rc<dyn Fn(&Value) -> Result<Value, String>>;
pub struct DeferredCall {
    pub receiver: JValue,
    pub runnable: JValue,
    pub due: Instant,
}

struct JsonBudget(usize);

impl Write for JsonBudget {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 = self
            .0
            .checked_sub(bytes.len())
            .ok_or(io::ErrorKind::WriteZero)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub fn request(vm: &mut Vm, command: Value) -> Result<Value, NatErr> {
    capability(vm, "browser", command)
}

/// Environment commands share the wire envelope but never renderer permissions.
pub fn is_environment_operation(op: Option<&str>) -> bool {
    matches!(
        op,
        Some(
            "displayMetrics"
                | "networkPaths"
                | "musicActive"
                | "playerVolumeStep"
                | "localNotification"
                | "videoDecoders"
                | "videoDecoderSize"
        )
    )
}

/// The broker transports versioned envelopes, not arbitrary synthetic HTTP requests.
pub(crate) fn capability(
    vm: &mut Vm,
    capability: &'static str,
    command: Value,
) -> Result<Value, NatErr> {
    vm.check_coroutine_deadlines()?;
    let environment = capability == "browser" && is_environment_operation(command["op"].as_str());
    let (shared, local) = match capability {
        "websocket" => (vm.websocket.clone(), None),
        "browser" if environment => (vm.environment.clone(), None),
        "browser" => (vm.shared_browser.clone(), vm.browser.clone()),
        _ => (None, None),
    };
    use super::execution::Fault;
    if shared.is_none() && local.is_none() {
        vm.execution.failure.set(Some(match capability {
            "websocket" => Fault::SocketUnavailable,
            "browser" if environment => Fault::EnvironmentUnavailable,
            _ => Fault::BrowserUnavailable,
        }));
        return Err(NatErr::Fatal(JvmError::Resolution(
            "host capability unavailable".into(),
        )));
    }
    // Measure escaped JSON without allocating a second copy of browser content.
    if serde_json::to_writer(JsonBudget(512 * 1024), &command).is_err() {
        return Err(NatErr::Fatal(JvmError::Fatal(
            "browser request limit".into(),
        )));
    }
    let budget = vm
        .execution
        .deadline
        .into_iter()
        .chain(vm.execution.coroutine_deadline)
        .map(|d| {
            d.saturating_duration_since(Instant::now())
                .as_nanos()
                .div_ceil(1_000_000)
        })
        .min()
        .unwrap_or(25000)
        .min(25000);
    let budget = budget as u64;
    let mut command = command;
    // Keep long waits within both the guest deadline and renderer limits.
    if command["op"] == "poll" {
        if let Some(wait) = command["waitMillis"].as_u64() {
            let maximum = if capability == "websocket" {
                10000
            } else {
                5000
            };
            command["waitMillis"] = json!(wait.min(maximum).min(budget.saturating_sub(1)));
        }
    }
    if capability == "browser" {
        let valid = match command["op"].as_str() {
            Some("evaluate") => command["script"]
                .as_str()
                .is_some_and(|s| s.len() <= 256 * 1024),
            Some("load") => {
                matches!(command["method"].as_str(), Some("GET" | "POST"))
                    && command["headers"].as_array().is_some_and(|pairs| {
                        pairs.len() <= 128
                            && pairs.iter().all(|p| {
                                p.as_array().is_some_and(|pair| {
                                    pair.len() == 2 && pair.iter().all(Value::is_string)
                                })
                            })
                    })
            }
            _ => true,
        };
        if !valid {
            return Err(NatErr::Throw(vm.throwable_of(
                "Ljava/lang/IllegalArgumentException;",
                "invalid browser command",
            )));
        }
    }
    let mut envelope = json!({"capability":capability, "version":1, "timeoutMillis":budget});
    envelope["command"] = command;
    let result = match shared {
        Some(broker) if super::scheduler::active(vm) => {
            super::scheduler::command(vm, broker, envelope)?
        }
        Some(broker) => broker(&envelope),
        None => local.expect("checked capability")(&envelope),
    };
    vm.check_coroutine_deadlines()?;
    let result = result.map_err(|_| {
        if environment {
            let err = NatErr::Throw(
                vm.throwable_of("Ljava/io/IOException;", "environment operation unavailable"),
            );
            return vm.host_exception(err, Fault::EnvironmentUnavailable);
        }
        let err = NatErr::Throw(
            vm.throwable_of("Ljava/io/IOException;", "browser host operation failed"),
        );
        vm.host_exception(
            err,
            if capability == "websocket" {
                Fault::Network
            } else {
                Fault::Browser
            },
        )
    })?;
    if serde_json::to_writer(JsonBudget(1024 * 1024), &result).is_err() {
        return Err(NatErr::Fatal(JvmError::Fatal(
            "browser response limit".into(),
        )));
    }
    if result["error"].is_string() {
        if environment {
            let err = NatErr::Throw(vm.throwable_of(
                "Ljava/lang/IllegalStateException;",
                "environment operation rejected",
            ));
            return Err(vm.host_exception(err, Fault::EnvironmentUnavailable));
        }
        return Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/IllegalStateException;",
            "browser host rejected operation",
        )));
    }
    Ok(result)
}
#[cfg(feature = "android")]
pub fn present_settings_page(
    vm: &mut Vm,
    view: JValue,
    title: JValue,
    keep_open: impl Fn(&mut Vm) -> bool,
) -> Result<JValue, NatErr> {
    super::native::android::ui::present_settings_page(vm, view, title, keep_open)
}

pub fn locale_rtl(vm: &mut Vm) -> Result<bool, NatErr> {
    if vm.environment.is_none() {
        return Ok(false);
    }
    let metrics = request(vm, serde_json::json!({"op":"displayMetrics"}))?;
    Ok(metrics["rtl"].as_bool().unwrap_or(false))
}

pub fn available(vm: &mut Vm) -> Result<bool, NatErr> {
    if vm.browser.is_none() && vm.shared_browser.is_none() {
        return Ok(false);
    }
    Ok(request(vm, json!({"op":"available"}))?["available"]
        .as_bool()
        .unwrap_or(false))
}

/// Executes queued callbacks on the owning VM thread, never on the renderer thread.
pub fn pump(vm: &mut Vm) -> Result<(), NatErr> {
    vm.check_coroutine_deadlines()?;
    super::native::timer::poll(vm)?;
    #[cfg(feature = "android")]
    super::native::android::browser::poll(vm)?;
    if let Some(index) = vm
        .deferred
        .iter()
        .position(|call| call.due <= Instant::now())
    {
        let call = vm.deferred.remove(index);
        vm.invoke_virtual_args(call.runnable, "run", "()V", vec![])
            .map_err(|error| match error {
                JvmError::Uncaught(id) => NatErr::Throw(id),
                error => NatErr::Fatal(error),
            })?;
    } else if super::scheduler::active(vm) {
        super::scheduler::sleep(vm, Instant::now() + Duration::from_millis(10))?;
    } else {
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

/// Stable host facade, available only when a renderer capability is injected.
#[cfg(feature = "android")]
pub fn activity(vm: &mut Vm) -> Result<JValue, NatErr> {
    // The host resolved this facade immediately before entering registration.
    // Re-querying availability would suspend a child initializer mid-registration.
    if vm.registration_daemons.is_some() {
        return Ok(vm.browser_activity.unwrap_or(JValue::Null));
    }
    if !available(vm)? {
        return Ok(JValue::Null);
    }
    if let Some(value) = vm.browser_activity {
        return Ok(value);
    }
    let class = vm
        .ensure_class_by_desc("Landroidx/appcompat/app/AppCompatActivity;")
        .map_err(NatErr::Fatal)?;
    let value = JValue::Obj(vm.alloc_instance(class).map_err(NatErr::Fatal)?);
    super::native::android::activity_init(vm, &[value])?;
    vm.browser_activity = Some(value);
    Ok(value)
}

#[cfg(test)]
mod deadline_tests {
    use super::*;

    #[test]
    fn browser_does_not_grant_environment_or_socket_access() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        vm.browser = Some(Rc::new(|_| panic!("wrong capability")));
        assert!(!locale_rtl(&mut vm).unwrap());
        assert!(request(&mut vm, json!({"op":"networkPaths"})).is_err());
        assert!(capability(&mut vm, "websocket", json!({"op":"connect"})).is_err());
    }

    #[test]
    fn environment_and_sockets_do_not_grant_webview_access() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        vm.environment = Some(std::sync::Arc::new(|message| {
            assert_eq!(message["command"]["op"], "displayMetrics");
            Ok(json!({"rtl": true}))
        }));
        vm.websocket = Some(std::sync::Arc::new(|message| {
            assert_eq!(message["capability"], "websocket");
            Ok(json!({"kind": "open"}))
        }));
        assert!(locale_rtl(&mut vm).unwrap());
        assert_eq!(
            capability(&mut vm, "websocket", json!({"op":"connect"})).unwrap()["kind"],
            "open"
        );
        assert!(!available(&mut vm).unwrap());
        assert!(request(&mut vm, json!({"op":"create"})).is_err());
    }

    #[test]
    fn browser_timeout_is_catchable_but_host_cancellation_is_fatal() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        vm.browser = Some(Rc::new(|_| Ok(json!({}))));
        vm.execution.coroutine_deadline = Some(Instant::now());
        assert!(matches!(request(&mut vm, json!({})), Err(NatErr::Throw(_))));
        vm.execution.cancelled = Some(Rc::new(|| true));
        assert!(matches!(request(&mut vm, json!({})), Err(NatErr::Fatal(_))));
    }

    #[test]
    fn a_failed_browser_call_can_be_handled_by_the_guest_source() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        vm.browser = Some(Rc::new(|_| Err("host unavailable".into())));
        assert!(matches!(
            request(&mut vm, json!({"op":"available"})),
            Err(NatErr::Throw(_))
        ));
        vm.browser = Some(Rc::new(|_| Ok(json!({"error":"rejected"}))));
        assert!(matches!(request(&mut vm, json!({})), Err(NatErr::Throw(_))));
        vm.execution.cancelled = Some(Rc::new(|| true));
        assert!(matches!(request(&mut vm, json!({})), Err(NatErr::Fatal(_))));
    }

    #[test]
    fn a_host_error_returned_after_the_scope_deadline_is_a_timeout() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        vm.browser = Some(Rc::new(|_| {
            std::thread::sleep(Duration::from_millis(15));
            Err("request timed out".into())
        }));
        vm.execution.coroutine_deadline = Some(Instant::now() + Duration::from_millis(10));
        assert!(matches!(request(&mut vm, json!({})), Err(NatErr::Throw(_))));
    }
}
