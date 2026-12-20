//! Optional, provider-owned discovery metadata. No provider names or endpoint policies live here.
use crate::{detail_callbacks, Runtime};
use serde_json::Value;

pub(crate) struct Metadata(Value);

impl Runtime {
    pub(crate) fn catalog_metadata(&mut self, provider: u32) -> Option<Metadata> {
        const METHOD: &str = "getCatalogDiscoveryMetadata";
        const SIGNATURE: &str = "()Ljava/lang/String;";
        if !detail_callbacks::supports(self.context.vm(), provider, METHOD, SIGNATURE) {
            return None;
        }
        let value = self
            .context
            .invoke_on(provider, METHOD, SIGNATURE, &[])
            .ok()?;
        let text = self.context.vm().str_ref_of_jvalue(value)?;
        Metadata::parse(text)
    }
}

impl Metadata {
    fn parse(text: &str) -> Option<Self> {
        if text.len() > 1024 * 1024 {
            return None;
        }
        let value: Value = serde_json::from_str(text).ok()?;
        (value["version"].as_u64() == Some(1) && value["items"].as_object()?.len() <= 1024)
            .then_some(Self(value))
    }

    pub(crate) fn shelf_role(&self, key: &str) -> Option<&str> {
        self.0["shelves"][key]
            .as_str()
            .filter(|role| matches!(*role, "trending" | "popular" | "recent" | "editorial"))
    }

    pub(crate) fn apply(&self, card: &mut Value) {
        if let Some(extra) = card["url"]
            .as_str()
            .and_then(|key| self.0["items"].get(key))
        {
            merge_card(card, extra);
        }
    }
}

fn merge_card(card: &mut Value, extra: &Value) {
    for key in [
        "overview",
        "posterUrl",
        "backgroundPosterUrl",
        "originalLanguage",
        "releaseDate",
    ] {
        if let Some(value) = extra[key].as_str().filter(|text| text.len() <= 16384) {
            card[key] = Value::String(value.into());
        }
    }
    if extra["popularity"]
        .as_f64()
        .is_some_and(|value| value.is_finite() && value >= 0.0)
    {
        card["popularity"] = extra["popularity"].clone();
    }
    // Swift's native wire decoder expects an integer; fractional or overflowing votes
    // must not make an otherwise valid catalog undecodable.
    if extra["voteCount"].as_i64().is_some_and(|value| value >= 0) {
        card["voteCount"] = extra["voteCount"].clone();
    }
    if let Some(tags) = extra["tags"].as_array().filter(|tags| {
        tags.len() <= 32
            && tags
                .iter()
                .all(|tag| tag.as_str().is_some_and(|s| s.len() <= 128))
    }) {
        card["tags"] = Value::Array(tags.clone());
    }
}

#[cfg(test)]
mod tests {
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
}
