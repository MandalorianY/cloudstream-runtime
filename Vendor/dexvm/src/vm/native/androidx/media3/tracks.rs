//! Immutable Media3 track metadata, not a player or codec capability probe.
use super::*;

pub(super) fn immutable(vm: &mut Vm, a: &[JValue]) -> R {
    if a.iter().any(|v| v.is_null_ref()) {
        return Err(npe(vm));
    }
    alloc(
        vm,
        "Lcom/google/common/collect/ImmutableList;",
        Native::List(a.to_vec()),
    )
}
pub(super) fn copy(vm: &mut Vm, a: &[JValue]) -> R {
    let values = coll_elems(vm, a[0])?;
    immutable(vm, &values)
}
pub(super) fn readonly(vm: &mut Vm, _: &[JValue]) -> R {
    Err(uoe(vm, "immutable list"))
}
pub(super) fn tracks(vm: &mut Vm, a: &[JValue]) -> R {
    let groups = copy(vm, &a[1..])?;
    set(vm, a[0], "groups", groups)
}
pub(super) fn formats(vm: &mut Vm, a: &[JValue]) -> R {
    let id = if a.len() == 3 {
        a[1]
    } else {
        vm.alloc_string("")
    };
    require_payload!(vm,a[a.len()-1]=>Native::Array(ArrayData::Obj(values)));
    let values = values.clone();
    let Some(&first) = values.first() else {
        return Err(iae(vm, "empty track group"));
    };
    let mime = field(vm, first, "sampleMimeType")?;
    let kind = match peek_str(vm, mime).unwrap_or_default().split('/').next() {
        Some("audio") => 1,
        Some("video") => 2,
        Some("text") => 3,
        Some("image") => 4,
        _ if peek_str(vm, mime).is_some_and(|s| {
            matches!(
                s,
                "application/ttml+xml"
                    | "application/x-subrip"
                    | "application/cea-608"
                    | "application/cea-708"
            )
        }) =>
        {
            3
        }
        _ => -1,
    };
    let formats = immutable(vm, &values)?;
    set(vm, a[0], "formats", formats)?;
    set(vm, a[0], "id", id)?;
    set(vm, a[0], "type", Int(kind))?;
    set(vm, a[0], "length", Int(values.len() as i32))
}
pub(super) fn format(vm: &mut Vm, a: &[JValue]) -> R {
    let values = field(vm, a[0], "formats")?;
    list_get(vm, &[values, a[1]])
}
pub(super) fn group(vm: &mut Vm, a: &[JValue]) -> R {
    let n = field(vm, a[1], "length")?.as_int() as usize;
    require_payload!(vm,a[3]=>Native::Array(ArrayData::Int(support)));
    require_payload!(vm,a[4]=>Native::Array(ArrayData::Bool(selected)));
    if n != support.len() || n != selected.len() {
        return Err(iae(vm, "track group length mismatch"));
    }
    let support = support.clone();
    let selected = selected.clone();
    let support = alloc_arr(vm, "I", n, || ArrayData::Int(support))?;
    let selected = alloc_arr(vm, "Z", n, || ArrayData::Bool(selected))?;
    set(vm, a[0], "length", Int(n as i32))?;
    set(vm, a[0], "tracks", a[1])?;
    set(
        vm,
        a[0],
        "adaptive",
        Int(i32::from(n > 1 && !a[2].is_zero())),
    )?;
    set(vm, a[0], "support", support)?;
    set(vm, a[0], "selected", selected)
}
pub(super) fn track_format(vm: &mut Vm, a: &[JValue]) -> R {
    let group = field(vm, a[0], "tracks")?;
    format(vm, &[group, a[1]])
}
pub(super) fn kind(vm: &mut Vm, a: &[JValue]) -> R {
    let group = field(vm, a[0], "tracks")?;
    field(vm, group, "type")
}
pub(super) fn selected(vm: &mut Vm, a: &[JValue]) -> R {
    let value = field(vm, a[0], "selected")?;
    require_payload!(vm,value=>Native::Array(ArrayData::Bool(flags)));
    let selected = if let Some(index) = a.get(1) {
        flags
            .get(index.as_int() as usize)
            .copied()
            .ok_or_else(|| NatErr::Throw(vm.err_ioobe(index.as_int())))?
    } else {
        flags.iter().any(|v| *v)
    };
    Ok(Int(selected.into()))
}
pub(super) fn support(vm: &mut Vm, a: &[JValue]) -> R {
    let value = field(vm, a[0], "support")?;
    require_payload!(vm,value=>Native::Array(ArrayData::Int(flags)));
    flags
        .get(a[1].as_int() as usize)
        .copied()
        .map(Int)
        .ok_or_else(|| NatErr::Throw(vm.err_ioobe(a[1].as_int())))
}
pub(super) fn error(vm: &mut Vm, a: &[JValue]) -> R {
    tinit_str_cause(vm, &a[..3])?;
    set(vm, a[0], "errorCode", a[3])
}
pub(super) fn error_name(vm: &mut Vm, a: &[JValue]) -> R {
    let code = match a[0] {
        Int(code) => code,
        _ => field(vm, a[0], "errorCode")?.as_int(),
    };
    // Public PlaybackException constants (Media3 1.11).
    let name = match code {
        -2 => "ERROR_CODE_INVALID_STATE",
        -3 => "ERROR_CODE_BAD_VALUE",
        -4 => "ERROR_CODE_PERMISSION_DENIED",
        -6 => "ERROR_CODE_NOT_SUPPORTED",
        -100 => "ERROR_CODE_DISCONNECTED",
        -102 => "ERROR_CODE_AUTHENTICATION_EXPIRED",
        -103 => "ERROR_CODE_PREMIUM_ACCOUNT_REQUIRED",
        -104 => "ERROR_CODE_CONCURRENT_STREAM_LIMIT",
        -105 => "ERROR_CODE_PARENTAL_CONTROL_RESTRICTED",
        -106 => "ERROR_CODE_NOT_AVAILABLE_IN_REGION",
        -107 => "ERROR_CODE_SKIP_LIMIT_REACHED",
        -108 => "ERROR_CODE_SETUP_REQUIRED",
        -109 => "ERROR_CODE_END_OF_PLAYLIST",
        -110 => "ERROR_CODE_CONTENT_ALREADY_PLAYING",
        1000 => "ERROR_CODE_UNSPECIFIED",
        1001 => "ERROR_CODE_REMOTE_ERROR",
        1002 => "ERROR_CODE_BEHIND_LIVE_WINDOW",
        1003 => "ERROR_CODE_TIMEOUT",
        1004 => "ERROR_CODE_FAILED_RUNTIME_CHECK",
        2000 => "ERROR_CODE_IO_UNSPECIFIED",
        2001 => "ERROR_CODE_IO_NETWORK_CONNECTION_FAILED",
        2002 => "ERROR_CODE_IO_NETWORK_CONNECTION_TIMEOUT",
        2003 => "ERROR_CODE_IO_INVALID_HTTP_CONTENT_TYPE",
        2004 => "ERROR_CODE_IO_BAD_HTTP_STATUS",
        2005 => "ERROR_CODE_IO_FILE_NOT_FOUND",
        2006 => "ERROR_CODE_IO_NO_PERMISSION",
        2007 => "ERROR_CODE_IO_CLEARTEXT_NOT_PERMITTED",
        2008 => "ERROR_CODE_IO_READ_POSITION_OUT_OF_RANGE",
        3001 => "ERROR_CODE_PARSING_CONTAINER_MALFORMED",
        3002 => "ERROR_CODE_PARSING_MANIFEST_MALFORMED",
        3003 => "ERROR_CODE_PARSING_CONTAINER_UNSUPPORTED",
        3004 => "ERROR_CODE_PARSING_MANIFEST_UNSUPPORTED",
        4001 => "ERROR_CODE_DECODER_INIT_FAILED",
        4002 => "ERROR_CODE_DECODER_QUERY_FAILED",
        4003 => "ERROR_CODE_DECODING_FAILED",
        4004 => "ERROR_CODE_DECODING_FORMAT_EXCEEDS_CAPABILITIES",
        4005 => "ERROR_CODE_DECODING_FORMAT_UNSUPPORTED",
        4006 => "ERROR_CODE_DECODING_RESOURCES_RECLAIMED",
        5001 => "ERROR_CODE_AUDIO_TRACK_INIT_FAILED",
        5002 => "ERROR_CODE_AUDIO_TRACK_WRITE_FAILED",
        5003 => "ERROR_CODE_AUDIO_TRACK_OFFLOAD_WRITE_FAILED",
        5004 => "ERROR_CODE_AUDIO_TRACK_OFFLOAD_INIT_FAILED",
        6000 => "ERROR_CODE_DRM_UNSPECIFIED",
        6001 => "ERROR_CODE_DRM_SCHEME_UNSUPPORTED",
        6002 => "ERROR_CODE_DRM_PROVISIONING_FAILED",
        6003 => "ERROR_CODE_DRM_CONTENT_ERROR",
        6004 => "ERROR_CODE_DRM_LICENSE_ACQUISITION_FAILED",
        6005 => "ERROR_CODE_DRM_DISALLOWED_OPERATION",
        6006 => "ERROR_CODE_DRM_SYSTEM_ERROR",
        6007 => "ERROR_CODE_DRM_DEVICE_REVOKED",
        6008 => "ERROR_CODE_DRM_LICENSE_EXPIRED",
        7000 => "ERROR_CODE_VIDEO_FRAME_PROCESSOR_INIT_FAILED",
        7001 => "ERROR_CODE_VIDEO_FRAME_PROCESSING_FAILED",
        1_000_000.. => "custom error code",
        _ => "invalid error code",
    };
    Ok(vm.alloc_string(name))
}
