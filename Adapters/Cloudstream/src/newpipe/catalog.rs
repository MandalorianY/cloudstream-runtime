//! Per-VM service state. Extractor slots: URL, language, region, cached result, kind.
//! Both the Info and Extractor APIs read the same page; cursors carry their own context.
use super::*;
macro_rules! bind {
    ($class:literal,$name:literal,$sig:literal,$instance:expr,$f:expr) => {
        NativeEntry {
            class: $class,
            name: $name,
            sig: $sig,
            instance: $instance,
            f: $f,
        }
    };
}
mod bindings;
pub(crate) mod duration;
mod page;
pub(crate) mod shorts;
const SERVICE: &str = "Lorg/schabi/newpipe/extractor/services/youtube/YoutubeService;";
const SERVICES: &str = "Lorg/schabi/newpipe/extractor/ServiceList;";
const TYPE: &str = "Lorg/schabi/newpipe/extractor/InfoItem$InfoType;";
const TYPES: [&str; 4] = ["STREAM", "PLAYLIST", "CHANNEL", "COMMENT"];
const HANDLER: &str = "Lorg/schabi/newpipe/extractor/linkhandler/ListLinkHandler;";
const LINK: &str = "Lorg/schabi/newpipe/extractor/linkhandler/LinkHandler;";
const QUERY: &str = "Lorg/schabi/newpipe/extractor/linkhandler/SearchQueryHandler;";
const PAGE: &str = "Lorg/schabi/newpipe/extractor/Page;";
const ITEMS: &str = "Lorg/schabi/newpipe/extractor/ListExtractor$InfoItemsPage;";
const STREAM: &str = "Lorg/schabi/newpipe/extractor/stream/StreamExtractor;";
const BASE: &str = "https://www.youtube.com";
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Stream,
    Search,
    Playlist,
    Channel,
    ChannelTab,
    Kiosk,
}
impl Kind {
    fn prefix(self) -> &'static str {
        match self {
            Self::Stream => "stream/Stream",
            Self::Search => "search/Search",
            Self::Playlist => "playlist/Playlist",
            Self::Channel => "channel/Channel",
            Self::ChannelTab => "channel/tabs/ChannelTab",
            Self::Kiosk => "kiosk/Kiosk",
        }
    }
    fn class(self, suffix: &str) -> String {
        format!("Lorg/schabi/newpipe/extractor/{}{suffix};", self.prefix())
    }
}
fn class(vm: &mut Vm, ty: &str) -> Result<u32, NatErr> {
    vm.define_host_class(ty).map_err(NatErr::Fatal)
}
fn singleton(vm: &mut Vm, owner: &str, name: &str, ty: &str) -> ResultValue {
    let cid = class(vm, owner)?;
    let key = (vm.intern(name), vm.intern(ty));
    let c = &vm.classes[cid as usize];
    if let Some(&(_, i)) = c.static_fields.get(&key) {
        return Ok(c.statics[i as usize]);
    }
    let value = if ty == TYPE {
        let ordinal = TYPES
            .iter()
            .position(|t| *t == name)
            .ok_or_else(|| unavailable(vm, "unknown item type"))?;
        vm.alloc_native(
            TYPE,
            Native::Enum {
                name: name.into(),
                ordinal: ordinal as i32,
            },
        )
        .map_err(NatErr::Fatal)?
    } else {
        object(vm, ty, vec![JValue::Null; 6])?
    };
    let c = &mut vm.classes[cid as usize];
    c.static_fields.insert(key, (cid, c.statics.len() as u32));
    c.statics.push(value);
    c.statics_lazy.push(None);
    Ok(value)
}
fn installed_service(vm: &Vm) -> Option<JValue> {
    let owner = vm.class_by_desc.get(vm.intern_map.get(SERVICES)?)?;
    let key = (*vm.intern_map.get("YouTube")?, *vm.intern_map.get(SERVICE)?);
    let definition = &vm.classes[*owner as usize];
    let (_, index) = definition.static_fields.get(&key)?;
    definition.statics.get(*index as usize).copied()
}

fn service(vm: &mut Vm) -> ResultValue {
    singleton(vm, SERVICES, "YouTube", SERVICE)
}
pub(super) fn install(vm: &mut Vm) -> Result<(), NatErr> {
    for &e in bindings::TABLE {
        class(vm, e.class)?;
        vm.register_native(e).map_err(NatErr::Fatal)?;
    }
    class(vm, PAGE)?;
    let item = "Lorg/schabi/newpipe/extractor/InfoItem;";
    for (child, parent) in [
        (SERVICE, "Lorg/schabi/newpipe/extractor/StreamingService;"),
        (TYPE, "Ljava/lang/Enum;"),
        (QUERY, HANDLER),
        (HANDLER, LINK),
        (
            "Lorg/schabi/newpipe/extractor/services/youtube/extractors/YoutubeStreamExtractor;",
            STREAM,
        ),
        ("Lorg/schabi/newpipe/extractor/stream/StreamInfoItem;", item),
        (
            "Lorg/schabi/newpipe/extractor/channel/ChannelInfoItem;",
            item,
        ),
        (
            "Lorg/schabi/newpipe/extractor/playlist/PlaylistInfoItem;",
            item,
        ),
    ] {
        let id = class(vm, child)?;
        let base = class(vm, parent)?;
        vm.classes[id as usize].superclass = Some(base);
    }
    service(vm)?;
    for t in TYPES {
        singleton(vm, TYPE, t, TYPE)?;
    }
    Ok(())
}
fn values(vm: &mut Vm, _: &[JValue]) -> ResultValue {
    let list = TYPES
        .iter()
        .map(|t| singleton(vm, TYPE, t, TYPE))
        .collect::<Result<Vec<_>, _>>()?;
    vm.alloc_native(
        &format!("[{TYPE}"),
        Native::Array(dexvm::vm::object::ArrayData::Obj(list)),
    )
    .map_err(NatErr::Fatal)
}
fn ordinal(vm: &mut Vm, a: &[JValue]) -> ResultValue {
    match &vm.arena.objects[a[0].as_obj() as usize].native {
        Some(Native::Enum { ordinal, .. }) => Ok(JValue::Int(*ordinal)),
        _ => Err(unavailable(vm, "unknown item type")),
    }
}
fn slot(vm: &Vm, v: JValue, i: usize) -> JValue {
    if let JValue::Obj(id) = v {
        if let Some(Native::List(list)) = &vm.arena.objects[id as usize].native {
            return list.get(i).copied().unwrap_or(JValue::Null);
        }
    }
    JValue::Null
}
fn native_class_is(vm: &Vm, value: JValue, descriptor: &str) -> bool {
    let JValue::Obj(id) = value else { return false };
    let class = &vm.classes[vm.arena.objects[id as usize].class as usize];
    vm.str_of(class.descriptor) == descriptor
}

fn set(vm: &mut Vm, v: JValue, i: usize, val: JValue) -> ResultValue {
    if let JValue::Obj(id) = v {
        if let Some(Native::List(list)) = &mut vm.arena.objects[id as usize].native {
            if let Some(field) = list.get_mut(i) {
                *field = val;
                return Ok(JValue::Null);
            }
        }
    }
    Err(unavailable(vm, "invalid extractor"))
}
fn init(vm: &mut Vm, a: &[JValue]) -> ResultValue {
    let arg = if vm.str_of_jvalue(a[1]).is_some() {
        a[1]
    } else {
        slot(vm, a[1], 0)
    };
    vm.arena.objects[a[0].as_obj() as usize].native = Some(Native::List(vec![arg]));
    Ok(JValue::Null)
}
fn init_stream(vm: &mut Vm, a: &[JValue]) -> ResultValue {
    let fields = fields(vm, a[2], Kind::Stream)?;
    vm.arena.objects[a[0].as_obj() as usize].native = Some(Native::List(fields));
    Ok(JValue::Null)
}
fn setup(vm: &mut Vm, a: &[JValue]) -> ResultValue {
    let s = service(vm)?;
    set(vm, s, 0, slot(vm, a[0], 0))?;
    set(vm, s, 1, slot(vm, a[1], 0))
}
fn language(vm: &mut Vm, a: &[JValue]) -> ResultValue {
    set(vm, a[0], 1, slot(vm, a[1], 0))
}
fn country(vm: &mut Vm, a: &[JValue]) -> ResultValue {
    set(vm, a[0], 2, slot(vm, a[1], 0))
}
fn factory(vm: &mut Vm, _: &[JValue]) -> ResultValue {
    object(vm,"Lorg/schabi/newpipe/extractor/services/youtube/linkHandler/YoutubeStreamLinkHandlerFactory;",vec![])
}
fn kiosks(vm: &mut Vm, _: &[JValue]) -> ResultValue {
    object(vm, "Lorg/schabi/newpipe/extractor/kiosk/KioskList;", vec![])
}
fn queries(vm: &mut Vm, _: &[JValue]) -> ResultValue {
    object(
        vm,
        "Lorg/schabi/newpipe/extractor/linkhandler/SearchQueryHandlerFactory;",
        vec![],
    )
}
fn link(vm: &mut Vm, a: &[JValue]) -> ResultValue {
    // Link handlers also accept the SDK's scheme-stripped inputs. Validate
    // the host and video id before constructing the canonical watch URL.
    let raw = vm.str_of_jvalue(a[1]).unwrap_or_default();
    let normalized = if raw.contains("://") {
        raw
    } else {
        format!("https://{}", raw.trim_start_matches('/'))
    };
    let id = client::video_id(&normalized).ok_or_else(|| unavailable(vm, "invalid video link"))?;
    let url = vm.alloc_string(&format!("{BASE}/watch?v={id}"));
    object(vm, LINK, vec![url])
}
fn query(vm: &mut Vm, a: &[JValue]) -> ResultValue {
    let q = vm.str_of_jvalue(a[1]).unwrap_or_default();
    let filter = vm.str_of_jvalue(slot(vm, a[2], 0)).unwrap_or_default();
    let url = vm.alloc_string(&page::search(&q, &filter));
    object(vm, QUERY, vec![url])
}
fn live(vm: &mut Vm, _: &[JValue]) -> ResultValue {
    let url = vm.alloc_string("Live");
    extractor(vm, url, Kind::Kiosk)
}
fn kiosk(vm: &mut Vm, a: &[JValue]) -> ResultValue {
    extractor(vm, a[1], Kind::Kiosk)
}
fn fields(vm: &mut Vm, arg: JValue, k: Kind) -> Result<Vec<JValue>, NatErr> {
    let s = service(vm)?;
    let raw = vm.str_of_jvalue(arg);
    let url = match (k, raw) {
        (Kind::Search, Some(q)) => vm.alloc_string(&page::search(&q, "")),
        (Kind::Kiosk, Some(q)) => {
            let url =
                page::kiosk_url(&q).ok_or_else(|| NatErr::Throw(vm.err_iae("unknown kiosk")))?;
            vm.alloc_string(&url)
        }
        (_, Some(_)) => arg,
        (_, None) => slot(vm, arg, 0),
    };
    Ok(vec![
        url,
        slot(vm, s, 0),
        slot(vm, s, 1),
        JValue::Null,
        JValue::Int(k as i32),
    ])
}
fn extractor(vm: &mut Vm, arg: JValue, k: Kind) -> ResultValue {
    let f = fields(vm, arg, k)?;
    object(vm, &k.class("Extractor"), f)
}
fn load(vm: &mut Vm, arg: JValue, k: Kind) -> ResultValue {
    let e = extractor(vm, arg, k)?;
    cached(vm, &[e])
}
fn cached(vm: &mut Vm, a: &[JValue]) -> ResultValue {
    let e = a[0];
    let old = slot(vm, e, 3);
    if !old.is_null() {
        return Ok(old);
    }
    let kind = slot(vm, e, 4);
    let k = [
        Kind::Stream,
        Kind::Search,
        Kind::Playlist,
        Kind::Channel,
        Kind::ChannelTab,
        Kind::Kiosk,
    ]
    .into_iter()
    .find(|k| matches!(kind,JValue::Int(i) if i==*k as i32))
    .ok_or_else(|| unavailable(vm, "invalid extractor"))?;
    let result = if k == Kind::Stream {
        super::info(vm, &[slot(vm, e, 0)])?
    } else {
        page::request(vm, e, k, false)?
    };
    set(vm, e, 3, result)?;
    Ok(result)
}
fn fetch(vm: &mut Vm, a: &[JValue]) -> ResultValue {
    cached(vm, a)?;
    Ok(JValue::Null)
}
fn read(vm: &mut Vm, a: &[JValue], i: usize) -> ResultValue {
    let info = cached(vm, a)?;
    Ok(slot(vm, info, i))
}
fn initial(vm: &mut Vm, a: &[JValue]) -> ResultValue {
    let info = cached(vm, a)?;
    object(vm, ITEMS, vec![slot(vm, info, 0), slot(vm, info, 1)])
}
fn more(vm: &mut Vm, a: &[JValue]) -> ResultValue {
    let p = a[a.len() - 1];
    let k = if matches!(slot(vm, p, 4), JValue::Int(1)) {
        Kind::Search
    } else {
        Kind::ChannelTab
    };
    page::request(vm, p, k, true)
}
fn has_next(vm: &mut Vm, a: &[JValue]) -> ResultValue {
    Ok(JValue::Int((!slot(vm, a[0], 1).is_null()) as i32))
}

#[test]
fn localized_search_paginates_without_refetching() {
    use dexvm::vm::native::http::HttpResp;
    use serde_json::json;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    let mut runtime = crate::Runtime::prepare(
        include_bytes!("../../../../Tests/Fixtures/custom-settings.cs3"),
        crate::bundled_sdk::BUNDLED_SDK,
    )
    .unwrap();
    let count = Arc::new(AtomicUsize::new(0));
    let calls = count.clone();
    runtime.set_http(move|req|{
        if calls.fetch_add(1,Ordering::SeqCst)==0{
            assert_eq!(req.url,"https://www.youtube.com/results?search_query=a%26b&hl=fr&gl=US");
            let body=json!({"contents":[{"videoRenderer":{"videoId":"fixture_123","title":{"runs":[{"text":"Moon"}]},"lengthText":{"simpleText":"1:05"}}},{"continuationItemRenderer":{"continuationEndpoint":{"continuationCommand":{"token":"cursor"}}}}]});
            Ok(HttpResp::ok(format!(r#""INNERTUBE_CLIENT_VERSION":"1.0";var ytInitialData = {body};"#)))
        }else{
            assert_eq!(req.method,"POST");
            let data:serde_json::Value=serde_json::from_slice(req.body.as_ref().unwrap()).unwrap();
            assert_eq!(data["continuation"],"cursor");
            assert_eq!(data["context"]["client"]["hl"],"fr");
            assert_eq!(data["context"]["client"]["clientVersion"],"1.0");
            Ok(HttpResp::ok(json!({"onResponseReceivedCommands":[{"appendContinuationItemsAction":{"continuationItems":[{"channelRenderer":{"channelId":"UCabc","title":{"simpleText":"Earth"}}}]}}]}).to_string()))
        }
    });
    let vm = runtime.context.vm();
    install(vm).unwrap();
    let svc = service(vm).unwrap();
    let arg = vm.alloc_string("a&b");
    let e = vm
        .invoke_virtual_args(
            svc,
            "getSearchExtractor",
            "(Ljava/lang/String;)Lorg/schabi/newpipe/extractor/search/SearchExtractor;",
            vec![arg],
        )
        .unwrap();
    let fr = vm.alloc_string("fr");
    set(vm, e, 1, fr).unwrap();
    vm.invoke_virtual_args(e, "fetchPage", "()V", vec![])
        .unwrap();
    let p = vm
        .invoke_virtual_args(e, "getInitialPage", &format!("(){ITEMS}"), vec![])
        .unwrap();
    let first = slot(vm, slot(vm, p, 0), 0);
    let dur = vm
        .invoke_virtual_args(first, "getDuration", "()J", vec![])
        .unwrap();
    assert!(matches!(dur, JValue::Long(65)));
    let next = vm
        .invoke_virtual_args(
            e,
            "getPage",
            &format!("({PAGE}){ITEMS}"),
            vec![slot(vm, p, 1)],
        )
        .unwrap();
    assert!(slot(vm, next, 1).is_null());
    let channel = slot(vm, slot(vm, next, 0), 0);
    let name = vm
        .invoke_virtual_args(channel, "getName", "()Ljava/lang/String;", vec![])
        .unwrap();
    assert_eq!(vm.str_of_jvalue(name).as_deref(), Some("Earth"));
    assert_eq!(count.load(Ordering::SeqCst), 2);
}

#[test]
fn stream_extractor_shares_metadata_and_track_ranges() {
    use dexvm::vm::native::http::HttpResp;
    use serde_json::json;
    let mut runtime = crate::Runtime::prepare(
        include_bytes!("../../../../Tests/Fixtures/custom-settings.cs3"),
        crate::bundled_sdk::BUNDLED_SDK,
    )
    .unwrap();
    runtime.set_http(|req|{
        if req.url.contains("visitor_id"){return Ok(HttpResp::ok(json!({"responseContext":{"visitorData":"fixture"}}).to_string()))}
        Ok(HttpResp::ok(json!({"videoDetails":{"videoId":"fixture_123","lengthSeconds":"123","shortDescription":"Example","keywords":["orbit"]},
            "playabilityStatus":{"status":"OK"},
            "streamingData":{"adaptiveFormats":[{"url":"https://media.example/video.mp4","height":720,"mimeType":"video/mp4","initRange":{"start":"0","end":"254"}},{"url":"https://media.example/audio.m4a","mimeType":"audio/mp4","audioTrack":{"id":"fr.1"}}]}}).to_string()))
    });
    let vm = runtime.context.vm();
    install(vm).unwrap();
    let url = vm.alloc_string("www.youtube.com/watch?v=fixture_123");
    let handler = link(vm, &[JValue::Null, url]).unwrap();
    let e = extractor(vm, handler, Kind::Stream).unwrap();
    assert!(matches!(
        vm.invoke_virtual_args(e, "getLength", "()J", vec![])
            .unwrap(),
        JValue::Long(123)
    ));
    let audio = vm
        .invoke_virtual_args(e, "getAudioStreams", "()Ljava/util/List;", vec![])
        .unwrap();
    let id = vm
        .invoke_virtual_args(
            slot(vm, audio, 0),
            "getAudioTrackId",
            "()Ljava/lang/String;",
            vec![],
        )
        .unwrap();
    assert_eq!(vm.str_of_jvalue(id).as_deref(), Some("fr.1"));
    let video = vm
        .invoke_virtual_args(e, "getVideoOnlyStreams", "()Ljava/util/List;", vec![])
        .unwrap();
    assert!(matches!(
        vm.invoke_virtual_args(slot(vm, video, 0), "getInitEnd", "()I", vec![])
            .unwrap(),
        JValue::Int(254)
    ));
    let info = cached(vm, &[e]).unwrap();
    assert_eq!(
        vm.str_of_jvalue(slot(vm, slot(vm, info, 13), 0)).as_deref(),
        Some("Example")
    );
}
