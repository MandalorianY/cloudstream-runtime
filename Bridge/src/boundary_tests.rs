use super::*;
use ffi_execute::{RuntimeBuffer, RuntimePackage};
const DEVICE: ffi_execute::DeviceProfile = ffi_execute::DeviceProfile {
    television: 0,
    touchscreen: 1,
};

fn execute(
    adapter: &CStr,
    bytes: &'static [u8],
    request: &CStr,
    libraries: &[RuntimeBuffer],
) -> *mut c_char {
    invoke(adapter, bytes, request, libraries, Default::default())
}

fn invoke(
    adapter: &CStr,
    bytes: &'static [u8],
    request: &CStr,
    libraries: &[RuntimeBuffer],
    execution: ffi_execute::ERHostServices,
) -> *mut c_char {
    unsafe extern "C" fn release(_: *mut std::ffi::c_void) {}
    let package = RuntimePackage {
        data: bytes.as_ptr(),
        length: bytes.len(),
        owner: bytes.as_ptr().cast_mut().cast(),
        release: Some(release),
    };
    unsafe {
        let mut invocation = ffi_execute::ERInvocation {
            adapter: adapter.as_ptr(),
            package,
            libraries: libraries.as_ptr(),
            count: libraries.len(),
            request: RuntimeBuffer {
                data: request.as_ptr().cast(),
                length: request.to_bytes().len(),
            },
            ..Default::default()
        };
        let policy = ffi_execute::ERExecutionPolicy {
            timezone_mode: if execution.timezone_offset.is_some() {
                2
            } else {
                0
            },
            ..Default::default()
        };
        ffi_execute::er_runtime_execute(
            &mut invocation,
            &ffi_execute::ERHostServices {
                device: DEVICE,
                ..execution
            },
            &policy,
        )
        .data
    }
}

fn response(adapter: &CStr, request: &str, libraries: &[RuntimeBuffer]) -> Value {
    let result = execute(adapter, &[], &CString::new(request).unwrap(), libraries);
    assert!(!result.is_null());
    unsafe {
        let response = serde_json::from_slice(CStr::from_ptr(result).to_bytes()).unwrap();
        er_runtime_string_free(result);
        response
    }
}

#[test]
fn rejects_oversized_requests_before_parsing() {
    assert_eq!(
        response(
            c"cloudstream",
            &" ".repeat(host::MAX_REQUEST_BYTES + 1),
            &[]
        )["error"],
        "runtime request limit"
    );
}

#[test]
fn adapter_is_selected_by_host_without_rewriting_payload() {
    let text = r#" {"adapter":"payload-owned-value","query":"headless"} "#;
    assert_eq!(response(c"fixture.echo", text, &[])["value"], text);
    assert_eq!(
        response(c"unknown", r#"{"adapter":"cloudstream"}"#, &[])["error"],
        "unsupported extension adapter"
    );
}

#[test]
fn invalid_guest_inputs_fail_before_execution() {
    for (request, expected) in [
        (
            r#"{"operation":"unknown","pluginClass":"Luntrusted;"}"#,
            "unsupported runtime operation",
        ),
        (
            r#"{"schemaVersion":2}"#,
            "unsupported adapter schema version",
        ),
        (
            r#"{"pluginClass":"Luntrusted;","expectedFingerprint":"invalid"}"#,
            "integrity mismatch",
        ),
    ] {
        let reply = response(c"cloudstream", request, &[]);
        assert!(
            reply["error"].as_str().unwrap().contains(expected),
            "{reply}"
        );
    }
}

#[test]
fn cloudstream_controls_are_validated_before_preparing_a_guest() {
    for request in [
        json!({"operation":"home","pluginClass":"Lfixture/Plugin;","provider":-1,"page":1}),
        json!({"operation":"home","pluginClass":"Lfixture/Plugin;","page":2147483648u64}),
        json!({"operation":"streams","pluginClass":"Lfixture/Plugin;","query":{"id":"fixture"}}),
    ] {
        let request = request.to_string();
        let invocation = host::Invocation {
            adapter: "cloudstream",
            package: &[],
            libraries: &[],
            request: &request,
        };
        let rust = invocation.execute(&Default::default()).unwrap_err();
        assert_eq!(rust.code, status::Status::InvalidRequest, "{rust:?}");
        let c = response(c"cloudstream", &request, &[]);
        assert_eq!(c["error"], rust.message);
        assert_eq!(c["issue"]["code"], "invalidRequest");
    }
}

#[test]
fn library_descriptor_and_aggregate_limits() {
    for (count, length, expected) in [
        (17, 0, "runtime library limit"),
        (1, 1, "runtime buffer limit"),
        (1, host::MAX_LIBRARY_BYTES + 1, "runtime buffer limit"),
    ] {
        let libraries: Vec<_> = (0..count)
            .map(|_| RuntimeBuffer {
                data: std::ptr::null(),
                length,
            })
            .collect();
        assert_eq!(
            response(c"fixture.echo", "{}", &libraries)["error"],
            expected
        );
    }
    let bytes = vec![0u8; host::MAX_LIBRARY_BYTES];
    let libraries: Vec<_> = (0..3)
        .map(|_| RuntimeBuffer {
            data: bytes.as_ptr(),
            length: bytes.len(),
        })
        .collect();
    assert_eq!(
        response(c"fixture.echo", "{}", &libraries)["error"],
        "runtime library limit"
    );
}

#[test]
fn owned_package_releases_the_host_reference_on_success_and_rejection() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    unsafe extern "C" fn release(owner: *mut std::ffi::c_void) {
        (*(owner.cast::<AtomicUsize>())).fetch_add(1, Ordering::SeqCst);
    }

    let releases = AtomicUsize::new(0);
    let bytes = [42u8];
    for (index, length) in [bytes.len(), 64 * 1024 * 1024 + 1].into_iter().enumerate() {
        let package = ffi_execute::RuntimePackage {
            data: bytes.as_ptr(),
            length,
            owner: (&releases as *const AtomicUsize).cast_mut().cast(),
            release: Some(release),
        };
        unsafe {
            let mut invocation = ffi_execute::ERInvocation {
                adapter: c"fixture.echo".as_ptr(),
                package,
                request: RuntimeBuffer {
                    data: b"{}".as_ptr(),
                    length: 2,
                },
                ..Default::default()
            };
            let result = ffi_execute::er_runtime_execute(
                &mut invocation,
                &Default::default(),
                &Default::default(),
            )
            .data;
            assert!(invocation.package.data.is_null());
            let response: Value =
                serde_json::from_slice(CStr::from_ptr(result).to_bytes()).unwrap();
            er_runtime_string_free(result);
            assert_eq!(response.get("error").is_some(), index != 0);
        }
        assert_eq!(releases.load(Ordering::SeqCst), index + 1);
    }
}

#[test]
fn public_contract_matches_dispatch_and_fixture_across_both_entry_points() {
    use crate::host::{contract, HostCapabilities, Invocation};
    use cloudstream_adapter::operations::Operation;
    use std::ffi::{CStr, CString};
    let read = |ptr: *mut std::ffi::c_char| {
        assert!(!ptr.is_null());
        unsafe {
            let result =
                serde_json::from_slice::<serde_json::Value>(CStr::from_ptr(ptr).to_bytes());
            crate::er_runtime_string_free(ptr);
            result.unwrap()
        }
    };
    let document = read(crate::er_runtime_contract_json());
    assert_eq!(document, contract());
    assert_eq!(document["abiVersion"], 2);
    let adapter = &document["adapters"][0];
    let request = &adapter["request"]["properties"];
    assert_eq!(adapter["identifier"], request["adapter"]["const"]);
    for op in request["operation"]["enum"].as_array().unwrap() {
        Operation::parse(&serde_json::json!({"operation": op})).unwrap();
    }
    let package = include_bytes!("../../Tests/Fixtures/custom-settings.cs3");
    let input = include_str!("../../Adapters/Cloudstream/Contracts/v1/example.json");
    let invocation = Invocation {
        adapter: adapter["identifier"].as_str().unwrap(),
        package,
        libraries: &[],
        request: input,
    };
    let c_input = CString::new(input).unwrap();
    let name = CString::new(invocation.adapter).unwrap();
    let actual = std::thread::scope(|scope| {
        let rust = scope.spawn(|| invocation.execute(&HostCapabilities::default()).unwrap());
        let reply = read(execute(&name, package, &c_input, &[]));
        assert_eq!(
            reply,
            serde_json::from_str::<serde_json::Value>(&rust.join().unwrap()).unwrap()
        );
        reply
    });
    assert!(actual.get("value").is_some(), "{actual}");
    assert!(actual["preferences"].is_object());
}

#[test]
fn timezone_and_broker_permissions_are_invocation_scoped() {
    unsafe extern "C" fn offset(at: i64, _: *mut std::ffi::c_void) -> i32 {
        if at == 1234 {
            -12600000
        } else {
            0
        }
    }
    let call = |execution| unsafe {
        let p = invoke(c"fixture.echo", &[], c"{}", &[], execution);
        assert!(!p.is_null());
        let reply = serde_json::from_slice::<Value>(CStr::from_ptr(p).to_bytes());
        er_runtime_string_free(p);
        reply.unwrap()
    };
    assert_eq!(
        call(ffi_execute::ERHostServices {
            timezone_offset: Some(offset),
            ..Default::default()
        })["value"],
        -12600000
    );
    assert_eq!(call(Default::default())["value"], "{}");
    assert!(call(ffi_execute::ERHostServices {
        available: 1,
        ..Default::default()
    })["error"]
        .is_string());
}
