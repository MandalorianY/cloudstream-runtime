//! The subset of NewPipe used by the bundled SDK. Keep the guest extractor in
//! charge of link construction, callbacks, quality, and alternate audio.
mod catalog;
mod client;
pub(crate) use catalog::{duration as detail_lengths, shorts as search_shorts};
mod player;
#[cfg(test)]
mod tests;

use dexvm::vm::{object::Native, value::JValue, NatErr, NativeEntry, Vm};

const INFO: &str = "Lorg/schabi/newpipe/extractor/stream/StreamInfo;";
const KIND: &str = "Lorg/schabi/newpipe/extractor/stream/StreamType;";
const VIDEO: &str = "Lorg/schabi/newpipe/extractor/stream/VideoStream;";
const AUDIO: &str = "Lorg/schabi/newpipe/extractor/stream/AudioStream;";
const SUB: &str = "Lorg/schabi/newpipe/extractor/stream/SubtitlesStream;";
type ResultValue = Result<JValue, NatErr>;

macro_rules! getter {
    ($class:expr,$name:literal,$sig:literal,$slot:expr) => {
        NativeEntry {
            class: $class,
            name: $name,
            sig: $sig,
            instance: true,
            f: |vm, args| {
                let Some(Native::List(values)) =
                    &vm.arena.objects[args[0].as_obj() as usize].native
                else {
                    return Err(NatErr::Throw(vm.err_iae("invalid stream receiver")));
                };
                values
                    .get($slot)
                    .copied()
                    .ok_or_else(|| NatErr::Throw(vm.err_iae("missing stream field")))
            },
        }
    };
}

const FORMAT: &str = "Lorg/schabi/newpipe/extractor/MediaFormat;";
const IMAGE: &str = "Lorg/schabi/newpipe/extractor/Image;";
const DESCRIPTION: &str = "Lorg/schabi/newpipe/extractor/stream/Description;";
const LIST: &str = "Ljava/util/ArrayList;";

fn images(vm: &mut Vm, urls: &[String]) -> ResultValue {
    let mut list = Vec::new();
    for url in urls {
        let text = vm.alloc_string(url);
        list.push(object(vm, IMAGE, vec![text])?);
    }
    object(vm, LIST, list)
}
fn description(vm: &mut Vm, text: &str) -> ResultValue {
    let value = vm.alloc_string(text);
    object(vm, DESCRIPTION, vec![value])
}
fn track_fields(vm: &mut Vm, fields: &mut Vec<JValue>, track: player::Track) -> Result<(), NatErr> {
    let class = vm.ensure_class_by_desc(FORMAT).map_err(NatErr::Fatal)?;
    let format = vm.alloc_instance(class).map_err(NatErr::Fatal)?;
    let mime = vm.alloc_string(&track.mime);
    vm.instance_field_set(format, "mimeType", mime);
    fields.push(JValue::Obj(format));
    fields.extend(track.ranges.map(JValue::Int));
    fields.push(
        track
            .audio_id
            .as_deref()
            .map_or(JValue::Null, |id| vm.alloc_string(id)),
    );
    Ok(())
}
pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    let cid = vm.define_host_class(FORMAT).map_err(|e| e.to_string())?;
    let key = (vm.intern("mimeType"), vm.intern("Ljava/lang/String;"));
    let class = &mut vm.classes[cid as usize];
    if !class.field_offsets.contains_key(&key) {
        class
            .field_offsets
            .insert(key, class.instance_fields.len() as u32);
        class.instance_fields.push((key.0, key.1, 1));
    }
    if vm.application_dexes().any(|dex| {
        (0..dex.types.len()).any(|i| {
            matches!(
                dex.type_descriptor(i as u32),
                "Lorg/schabi/newpipe/extractor/ServiceList;"
                    | "Lorg/schabi/newpipe/extractor/StreamingService;"
                    | "Lorg/schabi/newpipe/extractor/stream/StreamExtractor;"
            )
        })
    }) {
        catalog::install(vm).map_err(|e| format!("{e:?}"))?;
    }
    Ok(())
}
pub(super) const TABLE: &[NativeEntry] = &[
    getter!(
        VIDEO,
        "getFormat",
        "()Lorg/schabi/newpipe/extractor/MediaFormat;",
        8
    ),
    getter!(VIDEO, "getInitStart", "()I", 9),
    getter!(VIDEO, "getInitEnd", "()I", 10),
    getter!(VIDEO, "getIndexStart", "()I", 11),
    getter!(VIDEO, "getIndexEnd", "()I", 12),
    getter!(
        AUDIO,
        "getFormat",
        "()Lorg/schabi/newpipe/extractor/MediaFormat;",
        4
    ),
    getter!(AUDIO, "getInitStart", "()I", 5),
    getter!(AUDIO, "getInitEnd", "()I", 6),
    getter!(AUDIO, "getIndexStart", "()I", 7),
    getter!(AUDIO, "getIndexEnd", "()I", 8),
    getter!(AUDIO, "getAudioTrackId", "()Ljava/lang/String;", 9),
    getter!(IMAGE, "getUrl", "()Ljava/lang/String;", 0),
    getter!(DESCRIPTION, "getContent", "()Ljava/lang/String;", 0),
    getter!(
        INFO,
        "getDescription",
        "()Lorg/schabi/newpipe/extractor/stream/Description;",
        13
    ),
    getter!(INFO, "getThumbnails", "()Ljava/util/List;", 14),
    getter!(INFO, "getUploaderAvatars", "()Ljava/util/List;", 15),
    getter!(INFO, "getTags", "()Ljava/util/List;", 16),
    getter!(INFO, "getLikeCount", "()J", 17),
    getter!(SUB, "getUrl", "()Ljava/lang/String;", 0),
    getter!(SUB, "getLocale", "()Ljava/util/Locale;", 3),
    NativeEntry {
        class: INFO,
        name: "getInfo",
        sig: "(Ljava/lang/String;)Lorg/schabi/newpipe/extractor/stream/StreamInfo;",
        instance: false,
        f: info,
    },
    getter!(
        INFO,
        "getStreamType",
        "()Lorg/schabi/newpipe/extractor/stream/StreamType;",
        0
    ),
    getter!(INFO, "getVideoStreams", "()Ljava/util/List;", 5),
    getter!(INFO, "getDashMpdUrl", "()Ljava/lang/String;", 6),
    getter!(INFO, "getId", "()Ljava/lang/String;", 7),
    getter!(INFO, "getUrl", "()Ljava/lang/String;", 8),
    getter!(INFO, "getName", "()Ljava/lang/String;", 9),
    getter!(INFO, "getUploaderName", "()Ljava/lang/String;", 10),
    NativeEntry {
        class: INFO,
        name: "getDuration",
        sig: "()J",
        instance: true,
        f: catalog::duration::get,
    },
    getter!(INFO, "getViewCount", "()J", 12),
    getter!(VIDEO, "getWidth", "()I", 3),
    getter!(VIDEO, "getFps", "()I", 4),
    getter!(VIDEO, "getBitrate", "()I", 5),
    getter!(VIDEO, "isVideoOnly", "()Z", 6),
    getter!(VIDEO, "getResolution", "()Ljava/lang/String;", 7),
    getter!(AUDIO, "getCodec", "()Ljava/lang/String;", 1),
    getter!(AUDIO, "getBitrate", "()I", 2),
    getter!(AUDIO, "getAverageBitrate", "()I", 3),
    getter!(INFO, "getHlsUrl", "()Ljava/lang/String;", 1),
    getter!(INFO, "getVideoOnlyStreams", "()Ljava/util/List;", 2),
    getter!(INFO, "getAudioStreams", "()Ljava/util/List;", 3),
    getter!(INFO, "getSubtitles", "()Ljava/util/List;", 4),
    getter!(VIDEO, "getContent", "()Ljava/lang/String;", 0),
    getter!(VIDEO, "getHeight", "()I", 1),
    getter!(VIDEO, "getCodec", "()Ljava/lang/String;", 2),
    getter!(AUDIO, "getContent", "()Ljava/lang/String;", 0),
    getter!(SUB, "getContent", "()Ljava/lang/String;", 0),
    getter!(SUB, "getDisplayLanguageName", "()Ljava/lang/String;", 1),
    getter!(SUB, "getLanguageTag", "()Ljava/lang/String;", 2),
    NativeEntry {
        class: KIND,
        name: "name",
        sig: "()Ljava/lang/String;",
        instance: true,
        f: |vm, args| field_name(vm, args[0]),
    },
];

fn field_name(vm: &mut Vm, value: JValue) -> ResultValue {
    match &vm.arena.objects[value.as_obj() as usize].native {
        Some(Native::List(v)) if !v.is_empty() => Ok(v[0]),
        _ => Err(NatErr::Throw(vm.err_iae("invalid stream type"))),
    }
}

// Materialize the enum once per VM, rooted in its own static fields.
pub(super) fn kind(vm: &mut Vm, selected: &str) -> ResultValue {
    let cid = vm.ensure_class_by_desc(KIND).map_err(NatErr::Fatal)?;
    let ty = vm.intern(KIND);
    let mut result = JValue::Null;
    for name in [
        "VIDEO_STREAM",
        "LIVE_STREAM",
        "AUDIO_LIVE_STREAM",
        "POST_LIVE_STREAM",
        "POST_LIVE_AUDIO_STREAM",
    ] {
        let key = (vm.intern(name), ty);
        let class = &vm.classes[cid as usize];
        let value = if let Some(&(_, index)) = class.static_fields.get(&key) {
            class.statics[index as usize]
        } else {
            let label = vm.alloc_string(name);
            let value = object(vm, KIND, vec![label])?;
            let class = &mut vm.classes[cid as usize];
            class
                .static_fields
                .insert(key, (cid, class.statics.len() as u32));
            class.statics.push(value);
            class.statics_lazy.push(None);
            value
        };
        if name == selected {
            result = value;
        }
    }
    Ok(result)
}

fn object(vm: &mut Vm, class: &str, fields: Vec<JValue>) -> ResultValue {
    vm.alloc_native(class, Native::List(fields))
        .map_err(NatErr::Fatal)
}

fn unavailable(vm: &mut Vm, reason: &'static str) -> NatErr {
    let code = match reason {
        "indirect stream descriptors" => "indirectFormats",
        "no direct adaptive audio/video pair" => "noDirectPair",
        "playback unavailable" => "unavailable",
        "login required" => "loginRequired",
        "missing player response" => "missingPlayer",
        "unexpected player video" => "wrongVideo",
        "oversized player section" => "oversized",
        "watch response unavailable" | "player response unavailable" => "transport",
        "invalid video link" | "invalid watch URL" => "invalidLink",
        "catalog request failed" => "catalogTransport",
        "invalid catalog data" | "invalid catalog encoding" => "catalogData",
        "catalog unavailable" => "catalogUnavailable",
        "invalid catalog URL" => "catalogUrl",
        _ => "invalidPlayer",
    };
    if let Some(events) = vm.http_diagnostics.as_mut().filter(|v| v.len() < 32) {
        events.push(format!("media:{code}"));
    }
    NatErr::Throw(vm.err_iae(reason))
}

fn info(vm: &mut Vm, args: &[JValue]) -> ResultValue {
    let JValue::Obj(id) = args[0] else {
        return Err(NatErr::Throw(vm.err_npe()));
    };
    let Some(Native::Str(url)) = &vm.arena.objects[id as usize].native else {
        return Err(NatErr::Throw(vm.err_iae("missing watch URL")));
    };
    let Some(video) = client::video_id(url) else {
        return Err(NatErr::Throw(vm.err_iae("invalid watch URL")));
    };
    let video = video.to_owned();
    let parsed = client::streams(vm, &video)?;
    let stream_type = kind(vm, parsed.kind)?;
    let hls = parsed
        .hls
        .as_deref()
        .map_or(JValue::Null, |v| vm.alloc_string(v));
    let mut videos = vec![];
    let mut progressive = vec![];
    let mut audio = vec![];
    let mut subtitles = vec![];
    for track in parsed.video {
        let url = vm.alloc_string(&track.url);
        if track.muxed && !parsed.audio.is_empty() {
            crate::stream_callbacks::mark_muxed(vm, url)?;
        }
        let mut fields = vec![
            url,
            JValue::Int(track.height),
            vm.alloc_string(&track.codec),
            JValue::Int(track.width),
            JValue::Int(track.fps),
            JValue::Int(track.bitrate),
            JValue::Int(i32::from(!track.muxed)),
            vm.alloc_string(&if track.height > 0 {
                format!("{}p", track.height)
            } else {
                String::new()
            }),
        ];
        track_fields(vm, &mut fields, track.track)?;
        let value = object(vm, VIDEO, fields)?;
        if track.muxed && track.height > 0 {
            progressive.push(value);
        }
        // Keep the bundled SDK's existing combined callback path.
        videos.push(value);
    }
    for track in parsed.audio {
        let mut fields = vec![
            vm.alloc_string(&track.url),
            vm.alloc_string(&track.codec),
            JValue::Int(track.bitrate),
            JValue::Int(track.average),
        ];
        track_fields(vm, &mut fields, track.track)?;
        audio.push(object(vm, AUDIO, fields)?);
    }
    for track in parsed.captions {
        let mut fields = vec![
            vm.alloc_string(&track.url),
            vm.alloc_string(&track.name),
            vm.alloc_string(&track.lang),
        ];
        fields.push(
            vm.alloc_native("Ljava/util/Locale;", Native::Str(track.lang))
                .map_err(NatErr::Fatal)?,
        );
        subtitles.push(object(vm, SUB, fields)?);
    }
    let list = "Ljava/util/ArrayList;";
    let tags = parsed.tags.iter().map(|t| vm.alloc_string(t)).collect();
    let slots = vec![
        stream_type,
        hls,
        object(vm, list, videos)?,
        object(vm, list, audio)?,
        object(vm, list, subtitles)?,
        object(vm, list, progressive)?,
        parsed
            .dash
            .as_deref()
            .map_or(JValue::Null, |v| vm.alloc_string(v)),
        vm.alloc_string(&video),
        vm.alloc_string(&format!("https://www.youtube.com/watch?v={video}")),
        vm.alloc_string(&parsed.title),
        vm.alloc_string(&parsed.author),
        JValue::Long(parsed.duration),
        JValue::Long(parsed.views),
        description(vm, &parsed.description)?,
        images(vm, &parsed.thumbnails)?,
        images(vm, &parsed.avatars)?,
        object(vm, LIST, tags)?,
        JValue::Long(parsed.likes),
    ];
    object(vm, INFO, slots)
}
