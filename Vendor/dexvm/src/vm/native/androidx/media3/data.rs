//! Guest Media3 descriptors, headers and callbacks. No OS access or player.
use super::*;
const SNAPSHOT: &str = "Lorg/dexvm/media3/HeaderSnapshot;";
const ERROR: &str = "Landroidx/media3/datasource/HttpDataSource$HttpDataSourceException;";

pub(super) fn builder(vm: &mut Vm, a: &[JValue]) -> R {
    set(vm, a[0], "uri", Null)?;
    set(vm, a[0], "mimeType", Null)
}
pub(super) fn uri(vm: &mut Vm, a: &[JValue]) -> R {
    let uri = if a[1].is_null_ref() {
        Null
    } else {
        let text = jstr(vm, a[1])?;
        alloc(vm, "Landroid/net/Uri;", Native::URI(text))?
    };
    set(vm, a[0], "uri", uri)?;
    Ok(a[0])
}
pub(super) fn mime(vm: &mut Vm, a: &[JValue]) -> R {
    set(vm, a[0], "mimeType", a[1])?;
    Ok(a[0])
}
pub(super) fn build(vm: &mut Vm, a: &[JValue]) -> R {
    let uri = field(vm, a[0], "uri")?;
    let item = opaque_object(vm, "Landroidx/media3/common/MediaItem;")?;
    if !uri.is_null_ref() {
        let mime = field(vm, a[0], "mimeType")?;
        let local = opaque_object(vm, "Landroidx/media3/common/MediaItem$LocalConfiguration;")?;
        set(vm, local, "uri", uri)?;
        set(vm, local, "mimeType", mime)?;
        set(vm, item, "localConfiguration", local)?;
    }
    Ok(item)
}
pub(super) fn size(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].as_int() < 0 || a[2].as_int() < 0 {
        return Err(iae(vm, "Negative video dimensions"));
    }
    set(vm, a[0], "width", a[1])?;
    set(vm, a[0], "height", a[2])
}
pub(super) fn spec(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].is_null_ref() {
        return Err(npe(vm));
    }
    let (position, length) = if a.len() == 4 {
        (long_of(vm, a[2]), long_of(vm, a[3]))
    } else {
        (0, -1)
    };
    if position < 0 || (length <= 0 && length != -1) {
        return Err(iae(vm, "Invalid media range"));
    }
    let headers = alloc(vm, SNAPSHOT, Native::Map(vec![]))?;
    set(vm, a[0], "uri", a[1])?;
    set(vm, a[0], "position", Long(position))?;
    set(vm, a[0], "length", Long(length))?;
    set(vm, a[0], "httpRequestHeaders", headers)
}
pub(super) fn properties(vm: &mut Vm, a: &[JValue]) -> R {
    vm.arena.objects[a[0].as_obj() as usize].native = Some(Native::Map(vec![]));
    Ok(Null)
}
pub(super) fn put(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].is_null_ref() || a[2].is_null_ref() {
        return Err(npe(vm));
    }
    map_put(vm, a)?;
    Ok(Null)
}
pub(super) fn remove(vm: &mut Vm, a: &[JValue]) -> R {
    map_remove(vm, a)?;
    Ok(Null)
}
pub(super) fn replace(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(vm,a[1]=>Native::Map(values));
    let entries = values.clone();
    require_payload!(mut vm,a[0]=>Native::Map(dst));
    *dst = entries;
    vm.arena.update_payload_size(a[0].as_obj());
    Ok(Null)
}
pub(super) fn snapshot(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(vm,a[0]=>Native::Map(values));
    alloc(vm, SNAPSHOT, Native::Map(values.clone()))
}
pub(super) fn readonly(vm: &mut Vm, _: &[JValue]) -> R {
    Err(uoe(vm, "Media3 request snapshot is immutable"))
}
pub(super) fn base(vm: &mut Vm, a: &[JValue]) -> R {
    let list = alloc(vm, "Ljava/util/ArrayList;", Native::List(vec![]))?;
    set(vm, a[0], "listeners", list)?;
    set(vm, a[0], "network", a[1])?;
    set(vm, a[0], "activeSpec", Null)
}
pub(super) fn listen(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].is_null_ref() {
        return Err(npe(vm));
    }
    let list = field(vm, a[0], "listeners")?;
    require_payload!(vm,list=>Native::List(values));
    if !values.contains(&a[1]) {
        list_add(vm, &[list, a[1]])?;
    }
    Ok(Null)
}
pub(super) fn transfer<const EVENT: usize>(vm: &mut Vm, a: &[JValue]) -> R {
    let list = field(vm, a[0], "listeners")?;
    let network = field(vm, a[0], "network")?;
    let spec = if EVENT < 2 {
        a[1]
    } else {
        field(vm, a[0], "activeSpec")?
    };
    if spec.is_null_ref() {
        return Err(iae(vm, "Missing active data spec"));
    }
    if EVENT == 1 {
        set(vm, a[0], "activeSpec", spec)?;
    }
    require_payload!(vm,list=>Native::List(values));
    let listeners = values.clone();
    let method = [
        "onTransferInitializing",
        "onTransferStart",
        "onBytesTransferred",
        "onTransferEnd",
    ][EVENT];
    for listener in listeners {
        if EVENT == 2 {
            inv_virt(
                vm,
                listener,
                method,
                "(Landroidx/media3/datasource/DataSource;Landroidx/media3/datasource/DataSpec;ZI)V",
                &[a[0], spec, network, a[1]],
            )?;
        } else {
            inv_virt(
                vm,
                listener,
                method,
                "(Landroidx/media3/datasource/DataSource;Landroidx/media3/datasource/DataSpec;Z)V",
                &[a[0], spec, network],
            )?;
        }
    }
    if EVENT == 3 {
        set(vm, a[0], "activeSpec", Null)?;
    }
    Ok(Null)
}
pub(super) fn exception(vm: &mut Vm, a: &[JValue]) -> R {
    let code = if a[3] == Int(2000) && a[4] == Int(1) {
        Int(2001)
    } else {
        a[3]
    };
    tinit_cause(vm, &a[..2])?;
    set(vm, a[0], "reason", code)?;
    set(vm, a[0], "dataSpec", a[2])?;
    set(vm, a[0], "type", a[4])
}
pub(super) fn io_error(vm: &mut Vm, a: &[JValue]) -> R {
    let Obj(id) = a[0] else {
        return Err(npe(vm));
    };
    let class = obj_class(vm, id);
    let timeout = vm
        .ensure_class_by_desc("Ljava/net/SocketTimeoutException;")
        .map_err(nat_fatal)?;
    let interrupted = vm
        .ensure_class_by_desc("Ljava/io/InterruptedIOException;")
        .map_err(nat_fatal)?;
    let code = if vm.is_assignable(class, timeout).map_err(nat_fatal)? {
        2002
    } else if vm.is_assignable(class, interrupted).map_err(nat_fatal)? {
        1004
    } else if matches!(payload(vm,a[0]),Some(Native::Throwable{message:Some(m),..}) if m.to_ascii_lowercase().starts_with("cleartext") && m.to_ascii_lowercase().contains("not permitted"))
    {
        2007
    } else {
        2001
    };
    let value = Obj(vm.throwable_of(ERROR, "Media3 input failure"));
    exception(vm, &[value, a[0], a[1], Int(code), a[2]])?;
    Ok(value)
}
