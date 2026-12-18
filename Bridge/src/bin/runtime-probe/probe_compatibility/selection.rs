//! Stable selection of catalog cards, episodes, and bounded stream samples.

use serde_json::Value;

pub(super) fn text(value: &Value) -> Option<&str> {
    value
        .as_str()
        .filter(|s| !s.trim().is_empty() && s.len() <= 65536)
}

pub(super) fn card(value: &Value) -> Option<&Value> {
    let shelves = value["shelves"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|s| &s["items"]);
    std::iter::once(&value["items"])
        .chain(shelves)
        .filter_map(Value::as_array)
        .flatten()
        .find(|item| text(&item["url"]).is_some())
}

pub(crate) fn episodes(details: &Value) -> impl Iterator<Item = &Value> {
    let episodes = &details["episodes"];
    let variants = episodes
        .as_object()
        .into_iter()
        .flat_map(|map| map.values());
    std::iter::once(episodes)
        .chain(variants)
        .filter_map(Value::as_array)
        .flatten()
}

pub(crate) fn first_episode<'a>(
    mut candidates: impl Iterator<Item = &'a Value>,
    default_season: Option<i64>,
) -> Option<&'a Value> {
    let first = candidates.next()?;
    std::iter::once(first)
        .chain(candidates)
        .find(|ep| {
            ep["season"].as_i64().or(default_season) == Some(1) && ep["episode"].as_i64() == Some(1)
        })
        .or(Some(first))
}

pub(super) struct TargetEpisode<'a> {
    season: i64,
    number: i64,
    variant: Option<&'a str>,
}

pub(super) fn episode_variant(value: &Value) -> Option<&str> {
    value.as_str().filter(|v| matches!(*v, "Subbed" | "Dubbed"))
}

pub(super) fn target_episode(sample: &Value) -> Option<TargetEpisode<'_>> {
    if sample.as_object()?.len() != 2 || text(&sample["targetTitle"]).is_none() {
        return None;
    }
    let episode = &sample["targetEpisode"];
    if episode
        .as_object()?
        .keys()
        .any(|k| !matches!(k.as_str(), "season" | "number" | "variant"))
    {
        return None;
    }
    let season = episode["season"].as_i64().filter(|n| *n >= 0)?;
    let number = episode["number"].as_i64().filter(|n| *n >= 0)?;
    let variant = match &episode["variant"] {
        Value::Null => None,
        value => Some(episode_variant(value)?),
    };
    Some(TargetEpisode {
        season,
        number,
        variant,
    })
}

pub(super) fn payload<'a>(
    details: &'a Value,
    target: Option<&TargetEpisode<'_>>,
) -> Option<(&'a str, Option<&'a Value>)> {
    if details["episodes"].is_null() {
        return if target.is_some() {
            None
        } else {
            Some((text(&details["dataUrl"])?, None))
        };
    }
    let candidates = episodes(details).filter(|episode| text(&episode["data"]).is_some());
    let episode = if let Some(target) = target {
        let mut matches = candidates.filter(|ep| {
            let season = ep["season"]
                .as_i64()
                .or_else(|| ep["season"].is_null().then_some(1));
            season == Some(target.season)
                && ep["episode"].as_i64() == Some(target.number)
                && target
                    .variant
                    .is_none_or(|v| episode_variant(&ep["variant"]) == Some(v))
        });
        let first = matches.next()?;
        matches.next().is_none().then_some(first)?
    } else {
        first_episode(candidates, Some(1))?
    };
    Some((text(&episode["data"])?, Some(episode)))
}

pub(super) fn sample_indices(sources: &[Value], allowlist: Option<&[String]>) -> Vec<usize> {
    let Some(allowlist) = allowlist else {
        return (0..sources.len().min(2)).collect();
    };
    let mut eligible = sources.iter().enumerate().filter_map(|(index, source)| {
        let url = source["url"].as_str()?;
        let authority = url
            .strip_prefix("https://")?
            .split(['/', '?', '#'])
            .next()?;
        let host = match authority.split_once(':') {
            Some((host, port)) if port == "443" => host,
            Some(_) => return None,
            None => authority,
        };
        (url.len() <= 16_384
            && !url.bytes().any(|b| b <= b' ' || b == 127 || b == b'\\')
            && host.contains('.')
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
            && allowlist
                .iter()
                .any(|allowed| host.eq_ignore_ascii_case(allowed)))
        .then_some((index, host))
    });
    let Some((first, host)) = eligible.next() else {
        return Vec::new();
    };
    let mut fallback = None;
    let alternate = eligible.find_map(|(index, next_host)| {
        fallback.get_or_insert(index);
        (!host.eq_ignore_ascii_case(next_host)).then_some(index)
    });
    // Diversify the two probes; the transport still validates each request and redirect.
    std::iter::once(first)
        .chain(alternate.or(fallback))
        .collect()
}
