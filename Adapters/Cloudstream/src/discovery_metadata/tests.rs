use super::*;
use crate::{canonical, operation::Operation};
use serde_json::json;

#[test]
fn metadata_preserves_identity_and_ignores_credentials_and_unknown_roles() {
    let mut shelves = vec![
        json!({"items":[{"url":"id","name":"Localized title","posterHeaders":{"Accept":"image/*"}}]}),
    ];
    let metadata = Metadata::parse(&json!({"version":1,"shelves":{"opaque":"trending","bad":"unknown"},"items":{"id":{"name":"Injected","url":"different","posterHeaders":{"Authorization":"secret"},"tags":["Drama"],"originalLanguage":"fr","popularity":42}}}).to_string()).unwrap();
    canonical::home_shelves(&mut shelves, Some((&metadata, "opaque")));
    assert_eq!(shelves[0]["discoveryRole"], "trending");
    assert!(metadata.shelf_role("bad").is_none());
    let card = &shelves[0]["items"][0];
    assert_eq!(card["url"], "id");
    assert_eq!(card["name"], "Localized title");
    assert!(card["posterHeaders"]["Authorization"].is_null());
    assert_eq!(card["tags"], json!(["Drama"]));
}

#[test]
fn details_and_related_cards_receive_metadata_without_replacing_native_plot() {
    let mut response = json!({"url":"detail","plot":"Native synopsis","recommendations":[{"url":"related","name":"Related"}]});
    let metadata = Metadata::parse(&json!({"version":1,"items":{"detail":{"tags":["Comedy"],"originalLanguage":"en","voteCount":900},"related":{"popularity":12}}}).to_string()).unwrap();
    canonical::normalize_result(Operation::Details, &mut response, None, Some(&metadata));
    assert_eq!(response["plot"], "Native synopsis");
    assert_eq!(response["tags"], json!(["Comedy"]));
    assert_eq!(response["originalLanguage"], "en");
    assert_eq!(response["recommendations"][0]["popularity"], 12);
}

#[test]
fn malformed_metadata_does_not_damage_native_cards() {
    let mut response = json!({"items":[{"url":"id"}]});
    let metadata = Metadata::parse(&json!({"version":1,"items":{"id":{"tags":[5],"popularity":-1,"voteCount":2.5,"overview":4}}}).to_string()).unwrap();
    canonical::normalize_result(Operation::Search, &mut response, None, Some(&metadata));
    assert_eq!(response["items"], json!([{"url":"id"}]));
    assert!(Metadata::parse(r#"{"version":2,"items":{}}"#).is_none());
}
