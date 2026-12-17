//! Optional, provider-owned discovery metadata. No provider names or endpoint policies live here.
use crate::{jsoncodec, Runtime};
use serde_json::Value;

impl Runtime {
    pub(crate) fn enrich_discovery(&mut self, object: u32, response: &mut Value) {
        let vm = self.context.vm();
        let name = vm.intern("getCatalogDiscoveryMetadata");
        let signature = vm.intern("()Ljava/lang/String;");
        let mut class = Some(vm.arena.objects[object as usize].class);
        let mut supported = false;
        while let Some(id) = class {
            let definition = &vm.classes[id as usize];
            if definition.dispatch.contains_key(&(name, signature)) {
                supported = true;
                break;
            }
            class = definition.superclass;
        }
        if !supported {
            strip_requests(response);
            return;
        }
        let metadata = self
            .context
            .invoke_on(
                object,
                "getCatalogDiscoveryMetadata",
                "()Ljava/lang/String;",
                &[],
            )
            .ok()
            .and_then(|value| jsoncodec::encode(self.context.vm(), value, 0).ok());
        if let Some(text) = metadata
            .as_ref()
            .and_then(Value::as_str)
            .filter(|s| s.len() <= 1024 * 1024)
        {
            if let Ok(metadata) = serde_json::from_str::<Value>(text) {
                merge(response, &metadata);
            }
        }
        strip_requests(response);
    }
}

fn strip_requests(response: &mut Value) {
    if let Some(shelves) = response.get_mut("shelves").and_then(Value::as_array_mut) {
        for shelf in shelves {
            if let Some(object) = shelf.as_object_mut() {
                object.remove("request");
            }
        }
    }
}

fn merge(response: &mut Value, metadata: &Value) {
    if metadata["version"].as_u64() != Some(1) {
        return;
    }
    let Some(items) = metadata["items"]
        .as_object()
        .filter(|items| items.len() <= 1024)
    else {
        return;
    };
    if let Some(shelves) = response.get_mut("shelves").and_then(Value::as_array_mut) {
        for shelf in shelves {
            if let Some(role) = shelf["request"]
                .as_str()
                .and_then(|key| metadata["shelves"][key].as_str())
                .filter(|role| matches!(*role, "trending" | "popular" | "recent" | "editorial"))
            {
                shelf["discoveryRole"] = Value::String(role.into());
            }
            if let Some(cards) = shelf["items"].as_array_mut() {
                for card in cards {
                    merge_card(card, items);
                }
            }
        }
    }
    if response.get("url").is_some() {
        merge_card(response, items);
        if let Some(cards) = response
            .get_mut("recommendations")
            .and_then(Value::as_array_mut)
        {
            for card in cards {
                merge_card(card, items);
            }
        }
    }
    if let Some(cards) = response.get_mut("items").and_then(Value::as_array_mut) {
        for card in cards {
            merge_card(card, items);
        }
    }
}

fn merge_card(card: &mut Value, items: &serde_json::Map<String, Value>) {
    let Some(extra) = card["url"].as_str().and_then(|key| items.get(key)) else {
        return;
    };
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
    use serde_json::json;
    #[test]
    fn metadata_preserves_identity_and_ignores_credentials_and_unknown_roles() {
        let mut response = json!({"shelves":[{"request":"opaque","items":[{"url":"id","name":"Localized title","posterHeaders":{"Accept":"image/*"}}]}]});
        merge(
            &mut response,
            &json!({"version":1,"shelves":{"opaque":"trending"},"items":{"id":{"name":"Injected","url":"different","posterHeaders":{"Authorization":"secret"},"tags":["Drama"],"originalLanguage":"fr","popularity":42}}}),
        );
        assert_eq!(response["shelves"][0]["discoveryRole"], "trending");
        let card = &response["shelves"][0]["items"][0];
        assert_eq!(card["url"], "id");
        assert_eq!(card["name"], "Localized title");
        assert!(card["posterHeaders"]["Authorization"].is_null());
        assert_eq!(card["tags"], json!(["Drama"]));
        strip_requests(&mut response);
        assert!(response["shelves"][0]["request"].is_null());
    }
    #[test]
    fn details_and_related_cards_receive_metadata_without_replacing_native_plot() {
        let mut response = json!({"url":"detail","plot":"Native synopsis","recommendations":[{"url":"related","name":"Related"}]});
        merge(
            &mut response,
            &json!({"version":1,"items":{"detail":{"tags":["Comedy"],"originalLanguage":"en","voteCount":900},"related":{"popularity":12}}}),
        );
        assert_eq!(response["plot"], "Native synopsis");
        assert_eq!(response["tags"], json!(["Comedy"]));
        assert_eq!(response["originalLanguage"], "en");
        assert_eq!(response["recommendations"][0]["popularity"], 12);
    }
    #[test]
    fn malformed_metadata_does_not_damage_native_cards() {
        let mut response = json!({"items":[{"url":"id"}]});
        merge(
            &mut response,
            &json!({"version":1,"items":{"id":{"tags":[5],"popularity":-1,"voteCount":2.5,"overview":4}}}),
        );
        assert_eq!(response, json!({"items":[{"url":"id"}]}));
        merge(
            &mut response,
            &json!({"version":2,"items":{"id":{"overview":"ignored"}}}),
        );
        assert_eq!(response, json!({"items":[{"url":"id"}]}));
    }
}
