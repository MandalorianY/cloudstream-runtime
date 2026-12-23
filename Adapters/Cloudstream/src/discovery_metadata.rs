//! Optional, provider-owned discovery metadata. No provider names or endpoint policies live here.
use crate::{provider_discovery, Guest};
use serde_json::Value;

pub(crate) struct Metadata(Value);

impl Guest<'_> {
    pub(crate) fn catalog_metadata(&mut self, provider: u32) -> Option<Metadata> {
        const METHOD: &str = "getCatalogDiscoveryMetadata";
        const SIGNATURE: &str = "()Ljava/lang/String;";
        if !provider_discovery::supports(self.context.vm(), provider, METHOD, SIGNATURE) {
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
        "logoUrl",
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
mod tests;
