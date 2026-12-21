//! Offline cold Home: fresh guest per sample, no network delay or app caches.
use crate::operations::execute;
use dexvm::vm::native::http::HttpResp;
use extension_runtime_core::HostCapabilities;
use serde_json::json;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use std::time::Instant;

#[test]
#[ignore = "release performance measurement"]
fn cold_home() {
    let package = include_bytes!("../../../../Tests/Fixtures/catalog.cs3");
    let request = json!({
        "operation": "home",
        "page": 1,
        "useBundledSDK": true,
        "pluginClass": "Lapp/cloudstream/CatalogFixture;"
    });
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let host = HostCapabilities {
        http: Some(Arc::new(move |_| {
            count.fetch_add(1, Ordering::Relaxed);
            Ok(HttpResp::ok("{}"))
        })),
        ..Default::default()
    };
    let mut samples = Vec::new();
    let mut expected = None;
    for _ in 0..9 {
        let start = Instant::now();
        let response = execute(package, &[], &request, &host).unwrap();
        let ms = start.elapsed().as_secs_f64() * 1000.;
        let shelves = response["value"]["shelves"].as_array().unwrap();
        let cards: usize = shelves
            .iter()
            .map(|s| s["items"].as_array().unwrap().len())
            .sum();
        let requests = calls.swap(0, Ordering::Relaxed);
        eprintln!(
            "{ms:.2} ms {} shelves {cards} cards {requests} requests",
            shelves.len()
        );
        assert_eq!((shelves.len(), cards, requests), (20, 400, 20));
        assert_eq!(expected.get_or_insert_with(|| response.clone()), &response);
        samples.push(ms);
    }
    eprintln!("first invocation {:.2} ms", samples.remove(0));
    samples.sort_by(f64::total_cmp);
    eprintln!(
        "fresh VM median (SDK initialized) {:.2} ms",
        (samples[3] + samples[4]) / 2.0
    );
}
