use crate::status::*;
use serde_json::{json, Value};

#[derive(Debug)]
pub struct Failure {
    pub code: Status,
    pub missing: u32,
    pub message: String,
    details: Option<Value>,
}
impl Failure {
    pub fn new(code: Status, message: impl Into<String>) -> Self {
        Self {
            details: None,
            code,
            missing: 0,
            message: message.into(),
        }
    }
    pub fn unavailable(missing: u32) -> Self {
        Self {
            details: None,
            code: Status::UnsupportedCapability,
            missing,
            message: "required host capability unavailable".into(),
        }
    }
    pub fn envelope(&self) -> Value {
        let (code, retryable) = self.code.wire();
        let mut issue = json!({"code":code,"retryable":retryable});
        for &(bit, name) in SERVICE_NAMES {
            if self.missing & bit != 0 {
                issue["capability"] = json!(name);
                break;
            }
        }
        let mut out = self
            .details
            .clone()
            .unwrap_or_else(|| json!({"error":self.message}));
        out["issue"] = issue;
        out
    }

    pub(crate) fn retain_diagnostics(&mut self, error: extension_runtime_core::AdapterFailure) {
        self.details = Self::from(error).details;
    }
}
impl std::fmt::Display for Failure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for Failure {}

impl From<&str> for Failure {
    fn from(message: &str) -> Self {
        Self::from(message.to_owned())
    }
}
impl From<extension_runtime_core::AdapterFailure> for Failure {
    fn from(error: extension_runtime_core::AdapterFailure) -> Self {
        Self {
            code: error.code,
            missing: error.missing,
            message: error.message,
            details: error
                .diagnostics
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                .filter(Value::is_object),
        }
    }
}
// Only input validation helpers return untyped errors at this boundary.
impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self::new(Status::InvalidRequest, message)
    }
}
impl From<Failure> for String {
    fn from(f: Failure) -> String {
        f.message
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_failure_can_be_used_as_a_standard_error() {
        let failure = Failure::new(Status::InvalidRequest, "invalid fixture request");
        let error: Box<dyn std::error::Error> = failure.into();
        assert_eq!(error.to_string(), "invalid fixture request");
        assert_eq!(
            error.downcast_ref::<Failure>().unwrap().code,
            Status::InvalidRequest
        );
    }
}
