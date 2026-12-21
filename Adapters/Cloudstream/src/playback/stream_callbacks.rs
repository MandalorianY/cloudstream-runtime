//! Guest callbacks retain extension values and inherit the SDK's playback transport defaults.
use super::guest_playlists::Mode;
use dexvm::vm::object::Native;
use dexvm::vm::value::JValue;
use dexvm::vm::{NatErr, NativeEntry, Vm};
use serde_json::{json, Value};
const SUBTITLES: &str = "Lapp/cloudstream/SubtitleCollector;";
const LINKS: &str = "Lapp/cloudstream/LinkCollector;";
// Several providers publish ascending VOD renditions. Bound total retained
// serialized bytes rather than discarding every rendition after the second.
// Keep the original aggregate budget of two 256 KiB manifest trees.
const MAX_SNAPSHOT_BYTES: usize = 512 * 1024;
const MAX_GUEST_ATTEMPTS: usize = 8;

#[derive(Default)]
pub(super) struct LinkOptions {
    pub first_link: bool,
    pub report_links: bool,
    pub guest_mode: Mode,
}

// The SDK applies the entire audio list to every video in a StreamInfo.
// Remember only complete presentations, scoped to this collector's lifetime.
// Reuse the guest strings and keep snapshot entries independent.
pub(crate) fn mark_muxed(vm: &mut Vm, url: JValue) -> Result<(), NatErr> {
    let cid = vm.ensure_class_by_desc(LINKS).map_err(NatErr::Fatal)?;
    if let Some(JValue::Obj(id)) = vm.classes[cid as usize].statics.first() {
        let urls = &mut vm.arena.objects[*id as usize].fields;
        if urls.len() >= 512 {
            return Err(NatErr::Fatal(dexvm::vm::error::JvmError::Resolution(
                "muxed stream limit".into(),
            )));
        }
        urls.push(url);
    }
    Ok(())
}

fn normalize_audio(vm: &Vm, map: usize, link: &mut Value) {
    let Some(url) = link["url"].as_str() else {
        return;
    };
    let complete = vm.arena.objects[map]
        .fields
        .iter()
        .any(|&entry| vm.str_ref_of_jvalue(entry) == Some(url));
    if complete {
        if let Some(audio) = link["audioTracks"].as_array_mut() {
            audio.clear();
        }
    }
}

fn capture(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let JValue::Obj(id) = args[0] else {
        return Ok(JValue::Null);
    };
    let cid = vm.arena.objects[id as usize].class;
    if vm.classes[cid as usize].statics.len() >= 512 {
        return Err(NatErr::Fatal(dexvm::vm::error::JvmError::Resolution(
            "stream callback limit".into(),
        )));
    }
    vm.classes[cid as usize].statics.push(args[1]);
    let fields = &vm.arena.objects[id as usize].fields;
    let first = fields.first() == Some(&JValue::Int(1));
    let report = fields.get(1) == Some(&JValue::Int(1));
    if vm.str_of(vm.classes[cid as usize].descriptor) == LINKS {
        let mut link = crate::jsoncodec::encode(vm, args[1], 0)?;
        normalize_audio(
            vm,
            vm.classes[cid as usize].statics[0].as_obj() as usize,
            &mut link,
        );
        let link = attach_snapshot(vm, id, cid, args[1], link);
        let finish = first && early_candidate(&link) && dexvm::vm::scheduler::active(vm);
        if report {
            report_link(vm, link);
        }
        if finish {
            dexvm::vm::scheduler::finish(vm)?;
        }
    }
    let class_desc = vm.intern("Lkotlin/Unit;");
    let name = vm.intern("INSTANCE");
    let ty = class_desc;
    vm.static_field_get(dexvm::vm::FieldRef {
        class_desc,
        name,
        ty,
    })
    .map_err(NatErr::Fatal)
}

/// An uncertain delivery must not cancel other extractors. The host can still
/// select it from the complete response, including DASH and protected media.
pub(super) fn early_candidate(link: &Value) -> bool {
    if protected_link(link)
        || matches!(link["type"].as_str(), Some("DASH" | "TORRENT" | "MAGNET"))
        || (link["type"].is_null() && link["isDash"] == true)
        || !matches!(&link["audioTracks"], Value::Null | Value::Array(_))
        || link["audioTracks"]
            .as_array()
            .is_some_and(|tracks| !tracks.is_empty())
    {
        return false;
    }
    let Some(url) = link["url"].as_str() else {
        return false;
    };
    if link["guestPlaylists"]
        .get(url)
        .is_some_and(Value::is_string)
    {
        return true;
    }
    let Some(address) = url.strip_prefix("https://") else {
        return false;
    };
    let address = address.split(['?', '#']).next().unwrap_or_default();
    let (host, path) = address.split_once('/').unwrap_or((address, ""));
    !host.is_empty()
        && !host.contains('@')
        && !host.contains(char::is_whitespace)
        && !address.to_ascii_lowercase().ends_with(".mpd")
        && (link["type"].as_str() == Some("M3U8") || !has_ogg_video_suffix(path.as_bytes()))
}

/// Read only the terminal extension, including percent escapes, without changing the URL.
fn has_ogg_video_suffix(mut path: &[u8]) -> bool {
    b".ogv".iter().rev().all(|expected| {
        let (prefix, byte) = match path {
            [prefix @ .., b'%', high, low] => {
                let Some((high, low)) = char::from(*high)
                    .to_digit(16)
                    .zip(char::from(*low).to_digit(16))
                else {
                    return false;
                };
                (prefix, (high * 16 + low) as u8)
            }
            [prefix @ .., byte] => (prefix, *byte),
            [] => return false,
        };
        path = prefix;
        byte.eq_ignore_ascii_case(expected)
    })
}

// A protected callback is not proof the host can play it. Keep collecting alternatives.
fn protected_link(link: &Value) -> bool {
    [
        "uuid",
        "kid",
        "key",
        "kty",
        "licenseUrl",
        "keyRequestParameters",
    ]
    .iter()
    .any(|field| !link[*field].is_null())
}

// The opt-in desktop audit must verify service after the provider has
// returned, not while the link callback still has extraction state on its stack.
pub(super) fn serve_after_load(vm: &mut Vm, mode: Mode) {
    let Ok(cid) = vm.ensure_class_by_desc(LINKS) else {
        return;
    };
    let values = vm.classes[cid as usize].statics.clone();
    let mut attempts = 0;
    for value in values.into_iter().skip(1) {
        if attempts >= MAX_GUEST_ATTEMPTS || vm.execution.check().is_err() {
            break;
        }
        let Ok(link) = crate::jsoncodec::encode(vm, value, 0) else {
            continue;
        };
        if !link["url"]
            .as_str()
            .is_some_and(|url| vm.owns_guest_endpoint(url))
        {
            continue;
        }
        attempts += 1;
        let _ = capture_guest(vm, cid, value, link, mode);
    }
}

fn attach_snapshot(vm: &mut Vm, collector: u32, cid: u32, value: JValue, link: Value) -> Value {
    let fields = &mut vm.arena.objects[collector as usize].fields;
    let plan = fields.get(3) == Some(&JValue::Int(2));
    if fields.get(3) == Some(&JValue::Int(1)) || fields[2].as_int() >= MAX_GUEST_ATTEMPTS as i32 {
        return link;
    }
    if !link["url"]
        .as_str()
        .is_some_and(|url| vm.owns_guest_endpoint(url))
    {
        return link;
    }
    let attempts = &mut vm.arena.objects[collector as usize].fields[2];
    *attempts = JValue::Int(attempts.as_int() + 1);
    capture_guest(
        vm,
        cid,
        value,
        link,
        if plan { Mode::Plan } else { Mode::Finite },
    )
}

fn capture_guest(vm: &mut Vm, cid: u32, value: JValue, mut link: Value, mode: Mode) -> Value {
    let Some(url) = link["url"]
        .as_str()
        .filter(|url| vm.owns_guest_endpoint(url))
    else {
        return link;
    };
    let map = vm.classes[cid as usize].statics[0].as_obj() as usize;
    let Some(Native::Map(items)) = &mut vm.arena.objects[map].native else {
        return link;
    };
    if items.len() >= MAX_GUEST_ATTEMPTS || items.iter().any(|entry| entry.0 == value) {
        return link;
    }
    items.push((value, JValue::Null));
    let captured = super::guest_playlists::snapshot(vm, url, mode, &link);
    let stored = captured.as_ref().and_then(|value| {
        let text = value.to_string();
        if text.len() > remaining_snapshot_bytes(vm, map)? {
            return None;
        }
        vm.execution.check_allocation(text.len()).ok()?;
        Some(vm.alloc_text(std::borrow::Cow::Owned(text)))
    });
    if let Some(Native::Map(items)) = &mut vm.arena.objects[map].native {
        if let Some(stored) = stored {
            if let Some(entry) = items.iter_mut().find(|entry| entry.0 == value) {
                entry.1 = stored;
            }
        } else {
            items.retain(|entry| entry.0 != value);
        }
    }
    if let Some(captured) = captured.filter(|_| stored.is_some()) {
        attach_capture(&mut link, captured);
    }
    link
}

fn remaining_snapshot_bytes(vm: &Vm, map: usize) -> Option<usize> {
    let Some(Native::Map(items)) = &vm.arena.objects[map].native else {
        return None;
    };
    items
        .iter()
        .try_fold(MAX_SNAPSHOT_BYTES, |remaining, (_, value)| {
            match value {
                JValue::Null => Some(remaining), // Pending guest request.
                value => remaining.checked_sub(vm.str_ref_of_jvalue(*value)?.len()),
            }
        })
}

fn attach_capture(link: &mut Value, mut capture: Value) {
    if capture["progressivePair"].is_object() && !protected_link(link) {
        let pair = &mut capture["progressivePair"];
        link["url"] = pair["url"].take();
        link["audioTracks"] = pair["audioTracks"].take();
        link["type"] = json!("VIDEO");
        link["isDash"] = json!(false);
    }
    for name in ["guestPlaylists", "guestProbe", "guestMedia"] {
        if !capture[name].is_null() {
            link[name] = capture[name].take();
        }
    }
}

fn report_link(vm: &mut Vm, value: Value) -> Option<()> {
    let emit = vm.event_sink.clone()?;
    let mut links = vec![value];
    // Only the final source set can disambiguate overlapping subtitle prefixes.
    if let Some(agent) = playback_user_agent(vm) {
        inherit_user_agent(&mut links, &agent);
    }
    let mut event = json!({"runtimeEvent": {"links": links}});
    crate::canonical::normalize(
        crate::operation::Operation::Streams,
        &mut event["runtimeEvent"],
    );
    emit(&event);
    Some(())
}
pub fn collectors(vm: &mut Vm, options: LinkOptions) -> Result<(JValue, JValue), NatErr> {
    let function = vm
        .ensure_class_by_desc("Lkotlin/jvm/functions/Function1;")
        .map_err(NatErr::Fatal)?;
    let mut values = Vec::new();
    for desc in [SUBTITLES, LINKS] {
        let cid = vm.ensure_class_by_desc(desc).map_err(NatErr::Fatal)?;
        vm.classes[cid as usize].interfaces.push(function);
        vm.classes[cid as usize].statics.clear();
        values.push(JValue::Obj(vm.alloc_instance(cid).map_err(NatErr::Fatal)?));
    }
    let link_class = vm.arena.objects[values[1].as_obj() as usize].class;
    let map_class = vm
        .ensure_class_by_desc("Ljava/util/HashMap;")
        .map_err(NatErr::Fatal)?;
    let map = JValue::Obj(vm.arena.alloc(map_class, vec![], Some(Native::Map(vec![]))));
    vm.classes[link_class as usize].statics.push(map);
    // Private state of the host-created link collector, scoped to this invocation.
    vm.arena.objects[values[1].as_obj() as usize]
        .fields
        .push(JValue::Int(i32::from(options.first_link)));
    vm.arena.objects[values[1].as_obj() as usize]
        .fields
        .push(JValue::Int(i32::from(options.report_links)));
    vm.arena.objects[values[1].as_obj() as usize]
        .fields
        .push(JValue::Int(0));
    vm.arena.objects[values[1].as_obj() as usize]
        .fields
        .push(JValue::Int(match options.guest_mode {
            Mode::Plan => 2,
            Mode::Finite => 0,
            _ => 1,
        }));
    Ok((values[0], values[1]))
}
fn encode_collection(vm: &mut Vm, desc: &str) -> Result<Vec<Value>, NatErr> {
    let cid = vm.ensure_class_by_desc(desc).map_err(NatErr::Fatal)?;
    let values = &vm.classes[cid as usize].statics;
    if values.len() > 512 {
        return Err(NatErr::Fatal(dexvm::vm::error::JvmError::Resolution(
            "stream callback limit".into(),
        )));
    }
    let map = (desc == LINKS)
        .then(|| values.first().copied())
        .flatten()
        .map(|value| value.as_obj() as usize);
    values
        .iter()
        .copied()
        .skip(usize::from(map.is_some()))
        .map(|value| {
            let mut item = crate::jsoncodec::encode(vm, value, 0)?;
            if let Some(id) = map {
                normalize_audio(vm, id, &mut item);
            }
            if let Some(Native::Map(items)) =
                map.and_then(|id| vm.arena.objects[id].native.as_ref())
            {
                if let Some((_, text)) = items.iter().find(|entry| entry.0 == value) {
                    if let Some(body) = vm.str_ref_of_jvalue(*text) {
                        if let Ok(snapshot) = serde_json::from_str::<Value>(body) {
                            attach_capture(&mut item, snapshot);
                        }
                    }
                }
            }
            Ok(item)
        })
        .collect()
}

pub fn output(vm: &mut Vm) -> Result<Value, NatErr> {
    let mut collections = [
        encode_collection(vm, SUBTITLES)?,
        encode_collection(vm, LINKS)?,
    ];
    if let Some(agent) = playback_user_agent(vm) {
        for resources in &mut collections {
            inherit_user_agent(resources, &agent);
        }
    }
    Ok(json!({"subtitles":collections[0],"links":collections[1]}))
}

/// Android's player uses MainAPI's USER_AGENT whenever a resource does not override it.
/// Read it from the loaded SDK rather than duplicating a browser version in the host app.
fn playback_user_agent(vm: &mut Vm) -> Option<String> {
    let field = dexvm::vm::FieldRef {
        class_desc: vm.intern("Lcom/lagradost/cloudstream3/MainAPIKt;"),
        name: vm.intern("USER_AGENT"),
        ty: vm.intern("Ljava/lang/String;"),
    };
    let value = vm.static_field_get(field).ok()?;
    match crate::jsoncodec::encode(vm, value, 0).ok()? {
        Value::String(agent) if !agent.is_empty() => Some(agent),
        _ => None,
    }
}

fn inherit_user_agent(resources: &mut [Value], agent: &str) {
    for resource in resources {
        if let Some(tracks) = resource
            .get_mut("audioTracks")
            .and_then(Value::as_array_mut)
        {
            apply_agent(tracks, agent);
        }
        apply_agent(std::slice::from_mut(resource), agent);
    }
}

fn apply_agent(resources: &mut [Value], agent: &str) {
    for resource in resources {
        let Some(object) = resource.as_object_mut() else {
            continue;
        };
        let headers = object.entry("headers").or_insert_with(|| json!({}));
        if headers.is_null() {
            *headers = json!({});
        }
        let Some(headers) = headers.as_object_mut() else {
            continue;
        };
        if !headers
            .keys()
            .any(|key| key.eq_ignore_ascii_case("User-Agent"))
        {
            headers.insert("User-Agent".into(), Value::String(agent.into()));
        }
    }
}

#[cfg(test)]
#[path = "stream_callbacks/tests.rs"]
mod tests;
pub const TABLE: &[NativeEntry] = &[
    NativeEntry {
        class: SUBTITLES,
        name: "invoke",
        sig: "(Ljava/lang/Object;)Ljava/lang/Object;",
        instance: true,
        f: capture,
    },
    NativeEntry {
        class: LINKS,
        name: "invoke",
        sig: "(Ljava/lang/Object;)Ljava/lang/Object;",
        instance: true,
        f: capture,
    },
];
