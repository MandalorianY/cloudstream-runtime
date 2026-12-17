use dexvm::vm::native::http::{apply_identity, decode_text, forward_credentials, sync_cookies};
use serde_json::{json, Value};

#[test]
fn transport_vectors() {
    let input: Value = serde_json::from_str(include_str!("../Fixtures/network.json")).unwrap();
    let expected: Value = serde_json::from_str(include_str!("../Expected/network.json")).unwrap();
    let cases = |key: &str| input[key].as_array().unwrap().iter();
    let actual = json!({
        "redirects":cases("redirects").map(|v|forward_credentials(v[0].as_str().unwrap(),v[1].as_str().unwrap())).collect::<Vec<_>>(),
        "cookies":cases("cookies").map(|v|sync_cookies(v[0].as_bool().unwrap(),v[1].as_bool().unwrap())).collect::<Vec<_>>(),
        "text":cases("text").map(|v|decode_text(serde_json::from_value(v[0].clone()).unwrap(),v[1].as_str().unwrap())).collect::<Vec<_>>(),
        "identity":cases("identity").map(|v|{
            let mut headers=serde_json::from_value(v.clone()).unwrap();
            apply_identity(&mut headers,input["agent"].as_str(),input["cookie"].as_str());
            headers
        }).collect::<Vec<_>>()
    });
    assert_eq!(actual, expected);
}

#[test]
fn permissions_and_errors() {
    use crate::{host::*, status::*};
    let host = HostCapabilities {
        browser: Some(std::sync::Arc::new(|_| panic!("denied"))),
        ..Default::default()
    };
    assert!(admit(&host, HTTP, 0).unwrap().browser.is_none());
    let failure = admit(&host, HTTP, BROWSER).err().unwrap();
    assert_eq!(
        failure.envelope()["issue"],
        json!({"code":"unsupportedCapability","retryable":false,"capability":"browser"})
    );
    assert!(admit(&host, BROWSER, BROWSER).unwrap().browser.is_some());
    let invalid = HostCapabilities {
        required_operation: Some("discover".into()),
        ..Default::default()
    };
    let failure = Invocation {
        adapter: "cloudstream",
        package: &[],
        libraries: &[],
        request: "{}",
    }
    .execute(&invalid)
    .unwrap_err();
    assert_eq!(failure.code, Status::InvalidPackage);
    assert_eq!(failure.envelope()["failure"], "invalidManifest");
}
