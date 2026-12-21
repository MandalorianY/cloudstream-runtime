use super::*;
use serde_json::{json, Value};

// The YouTube service is VM-local; these temporary fields are never guest DTO fields.
const DETAIL_LOCATOR: usize = 4;
const DETAIL_SECONDS: usize = 5;

pub(crate) fn begin(vm: &mut Vm, locator: JValue) {
    let Some(service) = installed_service(vm) else {
        return;
    };
    let watch = vm
        .str_ref_of_jvalue(locator)
        .filter(|url| url.len() <= 8192)
        .and_then(client::video_id)
        .is_some();
    let _ = set(
        vm,
        service,
        DETAIL_LOCATOR,
        if watch { locator } else { JValue::Null },
    );
    let _ = set(vm, service, DETAIL_SECONDS, JValue::Null);
}

pub(crate) fn get(vm: &mut Vm, args: &[JValue]) -> ResultValue {
    let value = slot(vm, args[0], 11);
    let JValue::Long(seconds) = value else {
        return Err(NatErr::Throw(vm.err_iae("missing stream field")));
    };
    let Some(service) = installed_service(vm) else {
        return Ok(value);
    };
    let expected = vm
        .str_ref_of_jvalue(slot(vm, service, DETAIL_LOCATOR))
        .and_then(client::video_id);
    let actual = vm.str_ref_of_jvalue(slot(vm, args[0], 7));
    if expected.is_some()
        && expected == actual
        && native_class_is(vm, args[0], INFO)
        && vm.str_ref_of_jvalue(slot(vm, slot(vm, args[0], 0), 0)) == Some("VIDEO_STREAM")
        // A rounded-up legitimate 1-minute value can equal 1 native second.
        && (2..=i32::MAX as i64).contains(&seconds)
    {
        let recorded = slot(vm, service, DETAIL_SECONDS);
        let _ = set(
            vm,
            service,
            DETAIL_SECONDS,
            if recorded.is_null() || recorded == value {
                value
            } else {
                JValue::Long(-1)
            },
        );
    }
    Ok(value)
}

pub(crate) struct VerifiedSeconds {
    locator: String,
    seconds: i64,
}

pub(crate) fn current(vm: &Vm) -> Option<VerifiedSeconds> {
    let service = installed_service(vm)?;
    let JValue::Long(seconds) = slot(vm, service, DETAIL_SECONDS) else {
        return None;
    };
    if seconds <= 0 {
        return None;
    }
    Some(VerifiedSeconds {
        locator: vm
            .str_ref_of_jvalue(slot(vm, service, DETAIL_LOCATOR))?
            .to_owned(),
        seconds,
    })
}

pub(crate) fn finish(vm: &mut Vm) -> Option<VerifiedSeconds> {
    let result = current(vm);
    if let Some(service) = installed_service(vm) {
        let _ = set(vm, service, DETAIL_LOCATOR, JValue::Null);
        let _ = set(vm, service, DETAIL_SECONDS, JValue::Null);
    }
    result
}

impl VerifiedSeconds {
    pub(crate) fn apply(&self, detail: &mut Value) {
        if detail["url"] != self.locator
            || detail["dataUrl"] != self.locator
            || !detail["episodes"].is_null()
            || detail["type"] == "Live"
            || detail["duration"].as_i64() != Some(self.seconds)
        {
            return;
        }
        // The SDK field normally contains minutes. Here the exact standalone
        // video wrote the unchanged host-observed NewPipe seconds to that field.
        let fields = detail
            .as_object_mut()
            .expect("a validated standalone detail is an object");
        fields.remove("duration");
        fields.insert("durationSeconds".into(), json!(self.seconds));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{bundled_sdk::BUNDLED_SDK, canonical, operation::Operation, Runtime};
    const VIDEO: &str = "https://www.youtube.com/watch?v=fixture_123";
    const OTHER: &str = "https://www.youtube.com/watch?v=fixture_456";
    const ALIAS: &str = "https://youtu.be/fixture_123";

    fn runtime() -> Runtime {
        Runtime::prepare(
            include_bytes!("../../../../../Tests/Fixtures/custom-settings.cs3"),
            BUNDLED_SDK,
        )
        .unwrap()
    }

    fn observe(vm: &mut Vm, id: &str, seconds: i64, format: &str) {
        let stream_type = kind(vm, format).unwrap();
        let id = vm.alloc_string(id);
        let mut fields = vec![JValue::Null; 18];
        fields[0] = stream_type;
        fields[7] = id;
        fields[11] = JValue::Long(seconds);
        let obj = object(vm, INFO, fields).unwrap();
        assert_eq!(
            vm.invoke_virtual_args(obj, "getDuration", "()J", vec![])
                .unwrap(),
            JValue::Long(seconds)
        );
    }

    fn sample() -> Value {
        json!({"url":VIDEO,"dataUrl":VIDEO,"duration":900,"type":"Others"})
    }

    #[test]
    fn exact_native_seconds_are_scoped_and_do_not_reinterpret_minutes() {
        let mut first = runtime();
        let mut second = runtime();
        let a = first.context.vm();
        let b = second.context.vm();
        install(a).unwrap();
        install(b).unwrap();
        let request_a = a.alloc_string(VIDEO);
        let request_b = b.alloc_string(OTHER);

        begin(a, request_a);
        // The raw integer coincides with the video's known duration, but
        // without the native observation it is legitimate SDK minutes.
        let mut same_number = sample();
        assert!(finish(a).is_none());
        canonical::normalize(Operation::Details, &mut same_number);
        assert_eq!(same_number["durationSeconds"], 54_000);

        begin(a, request_a);
        let mut unrelated_object = vec![JValue::Null; 12];
        unrelated_object[0] = kind(a, "VIDEO_STREAM").unwrap();
        unrelated_object[7] = a.alloc_string("fixture_123");
        unrelated_object[11] = JValue::Long(900);
        let unrelated_object = object(a, LIST, unrelated_object).unwrap();
        assert_eq!(get(a, &[unrelated_object]).unwrap(), JValue::Long(900));
        assert!(current(a).is_none());
        begin(b, request_b);
        // Same immutable SDK and same invocation time, different VM and video IDs.
        observe(b, "fixture_456", 13, "VIDEO_STREAM");
        observe(a, "fixture_456", 900, "VIDEO_STREAM");
        assert!(current(a).is_none());
        for seconds in [-1, 0, 1] {
            observe(a, "fixture_123", seconds, "VIDEO_STREAM");
            assert!(current(a).is_none());
        }
        observe(a, "fixture_123", 900, "LIVE_STREAM");
        assert!(current(a).is_none());
        observe(a, "fixture_123", 900, "VIDEO_STREAM");
        let preview = current(a).unwrap();
        let mut interim = sample();
        preview.apply(&mut interim);
        canonical::normalize(Operation::Details, &mut interim);
        assert_eq!(interim["durationSeconds"], 900);
        assert!(interim.get("duration").is_none());
        assert_eq!(finish(b).unwrap().seconds, 13);
        assert_eq!(current(a).unwrap().seconds, 900);
        let duration = finish(a).unwrap();
        let mut final_reply = sample();
        duration.apply(&mut final_reply);
        canonical::normalize(Operation::Details, &mut final_reply);
        assert_eq!(interim, final_reply);
        assert!(finish(a).is_none());
        assert!(finish(b).is_none());
        observe(a, "fixture_123", 900, "VIDEO_STREAM"); // No active details scope.
        assert!(current(a).is_none());
        begin(a, request_a);
        observe(a, "fixture_123", 900, "VIDEO_STREAM");
        observe(a, "fixture_123", 901, "VIDEO_STREAM"); // Conflicting live-time metadata must abstain.
        observe(a, "fixture_123", 900, "VIDEO_STREAM");
        assert!(finish(a).is_none());

        // Published extensions with valid minutes (including ones using the same
        // NewPipe lookup), redirects, ambiguous containers, and app live mode
        // retain original SDK behavior and never inherit corrected seconds.
        for (field, replacement, expected) in [
            ("duration", json!(127), 7620),
            ("url", json!(OTHER), 54000),
            ("dataUrl", json!(OTHER), 54000),
            ("url", json!(ALIAS), 54000),
            ("dataUrl", json!(ALIAS), 54000),
            ("episodes", json!([]), 54000),
            ("type", json!("Live"), 54000),
        ] {
            let mut unrelated = sample();
            unrelated[field] = replacement;
            let untouched = unrelated.clone();
            duration.apply(&mut unrelated);
            assert_eq!(unrelated, untouched, "{field}");
            canonical::normalize(Operation::Details, &mut unrelated);
            assert_eq!(unrelated["durationSeconds"], expected, "{field}");
        }
    }
}
