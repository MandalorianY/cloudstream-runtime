//! Decoder-only environment view. No renderer, media bytes or device identifiers.
use super::*;

#[cfg(test)]
#[test]
fn decoder_queries_are_environment_only() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let list = alloc(&mut vm, "Landroid/media/MediaCodecList;", Native::Opaque).unwrap();
    vm.environment = Some(std::sync::Arc::new(|request| {
        let cmd = &request["command"];
        if cmd["op"] == "videoDecoders" {
            return Ok(serde_json::json!({"types":["video/hevc","video/avc"]}));
        }
        assert_eq!(cmd["op"], "videoDecoderSize");
        assert_eq!(cmd["mime"], "video/hevc");
        Ok(serde_json::json!({"value":cmd["width"]==1920 && cmd["height"]==1080}))
    }));
    vm.invoke_virtual_args(list, "<init>", "(I)V", vec![JValue::Int(1)])
        .unwrap();
    let infos = vm
        .invoke_virtual(list, "getCodecInfos", "()[Landroid/media/MediaCodecInfo;")
        .unwrap();
    let Some(Native::Array(ArrayData::Obj(items))) = payload(&vm, infos) else {
        panic!()
    };
    assert_eq!(items.len(), 2);
    let info = items[0];
    assert_eq!(
        vm.invoke_virtual(info, "isEncoder", "()Z").unwrap(),
        JValue::Int(0)
    );
    let types = vm
        .invoke_virtual(info, "getSupportedTypes", "()[Ljava/lang/String;")
        .unwrap();
    let Some(Native::Array(ArrayData::Obj(items))) = payload(&vm, types) else {
        panic!()
    };
    assert_eq!(peek_str(&vm, items[0]), Some("video/hevc"));
    let query = |vm: &mut Vm, mime: &str| {
        let arg = vm.alloc_string(mime);
        vm.invoke_virtual_args(
            info,
            "getCapabilitiesForType",
            "(Ljava/lang/String;)Landroid/media/MediaCodecInfo$CodecCapabilities;",
            vec![arg],
        )
    };
    assert!(query(&mut vm, "video/avc").is_err());
    let caps = query(&mut vm, "VIDEO/HEVC").unwrap();
    let video = vm
        .invoke_virtual(
            caps,
            "getVideoCapabilities",
            "()Landroid/media/MediaCodecInfo$VideoCapabilities;",
        )
        .unwrap();
    let supported = |vm: &mut Vm, w| {
        vm.invoke_virtual_args(
            video,
            "isSizeSupported",
            "(II)Z",
            vec![JValue::Int(w), JValue::Int(1080)],
        )
    };
    assert_eq!(supported(&mut vm, 1920).unwrap(), JValue::Int(1));
    assert_eq!(supported(&mut vm, 4096).unwrap(), JValue::Int(0));
    vm.environment = Some(std::sync::Arc::new(|_| Ok(serde_json::json!({"value":1}))));
    assert!(supported(&mut vm, 1920).is_err());
    vm.environment = None;
    assert!(supported(&mut vm, 1920).is_err());
}

use widget_state::{read, store};
const INFO: &str = "Landroid/media/MediaCodecInfo;";
const CAPS: &str = "Landroid/media/MediaCodecInfo$CodecCapabilities;";
const VIDEO: &str = "Landroid/media/MediaCodecInfo$VideoCapabilities;";

fn invalid(vm: &mut Vm) -> NatErr {
    let err = guest_exception(
        vm,
        "Ljava/lang/IllegalStateException;",
        "invalid host decoder capabilities",
    );
    vm.host_exception(err, crate::vm::execution::Fault::EnvironmentUnavailable)
}

fn annotated(vm: &mut Vm, class: &str, mime: JValue) -> R {
    let item = alloc(vm, class, Native::Opaque)?;
    store(vm, &[item, mime], "mime")?;
    Ok(item)
}

fn init(vm: &mut Vm, a: &[JValue]) -> R {
    let reply = crate::vm::browser::request(vm, serde_json::json!({"op":"videoDecoders"}))?;
    let types = reply["types"]
        .as_array()
        .filter(|v| v.len() <= 16)
        .ok_or_else(|| invalid(vm))?;
    let mut infos = Vec::new();
    for kind in types {
        let mime = kind
            .as_str()
            .filter(|s| s.starts_with("video/") && s.len() <= 64 && s.len() > 6 && s.is_ascii())
            .ok_or_else(|| invalid(vm))?;
        let name = vm.alloc_string(mime);
        vm.retain_native_values(&[name]);
        let item = annotated(vm, INFO, name)?;
        vm.retain_native_values(&[item]);
        infos.push(item);
    }
    let array = alloc_arr(vm, INFO, infos.len(), || ArrayData::Obj(infos))?;
    store(vm, &[a[0], array], "decoders")
}
fn infos(vm: &mut Vm, a: &[JValue]) -> R {
    let data = read(vm, a, "decoders")?;
    require_payload!(vm,data=>Native::Array(ArrayData::Obj(v)));
    let copy = v.clone();
    alloc_arr(vm, INFO, copy.len(), || ArrayData::Obj(copy))
}
fn types(vm: &mut Vm, a: &[JValue]) -> R {
    let name = read(vm, a, "mime")?;
    alloc_arr(vm, "Ljava/lang/String;", 1, || ArrayData::Obj(vec![name]))
}
fn capabilities(vm: &mut Vm, a: &[JValue]) -> R {
    let mime = read(vm, a, "mime")?;
    if !jstr(vm, a[1])?.eq_ignore_ascii_case(&jstr(vm, mime)?) {
        return Err(iae(vm, "unsupported codec type"));
    }
    annotated(vm, CAPS, mime)
}
fn video(vm: &mut Vm, a: &[JValue]) -> R {
    let mime = read(vm, a, "mime")?;
    annotated(vm, VIDEO, mime)
}
fn size(vm: &mut Vm, a: &[JValue]) -> R {
    let mime = read(vm, a, "mime")?;
    let mime = jstr(vm, mime)?;
    let (width, height) = (a[1].as_int(), a[2].as_int());
    if !(1..=16384).contains(&width) || !(1..=16384).contains(&height) {
        return Ok(JValue::Int(0));
    }
    let reply = crate::vm::browser::request(
        vm,
        serde_json::json!({"op":"videoDecoderSize","mime":mime,"width":width,"height":height}),
    )?;
    let supported = reply["value"].as_bool().ok_or_else(|| invalid(vm))?;
    Ok(JValue::Int(i32::from(supported)))
}
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Landroid/media/MediaCodecList;"]
        instance "<init>" "(I)V" => rooted_native!(init);
        instance "getCodecInfos" "()[Landroid/media/MediaCodecInfo;" => infos;
    [INFO]
        instance "isEncoder" "()Z" => |_,_| Ok(JValue::Int(0));
        instance "getSupportedTypes" "()[Ljava/lang/String;" => types;
        instance "getCapabilitiesForType" "(Ljava/lang/String;)Landroid/media/MediaCodecInfo$CodecCapabilities;" => capabilities;
    [CAPS]
        instance "getVideoCapabilities" "()Landroid/media/MediaCodecInfo$VideoCapabilities;" => video;
    [VIDEO]
        instance "isSizeSupported" "(II)Z" => rooted_native!(size);
};
