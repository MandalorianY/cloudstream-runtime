//! java.util.zip.ZipInputStream / ZipEntry host shims: this VM has no real
//! streaming, so the whole archive is decoded eagerly into (name, content)
//! pairs on construction, and `getNextEntry` just walks that list.

use crate::vm::native::*;
use std::io::{Cursor, Read as _};

fn zip_input_stream_init(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = require_payload!(vm, args[1] => Native::ByteArrayInputStream { bytes, pos } =>
        bytes[*pos..].to_vec());
    let entries = match zip::ZipArchive::new(Cursor::new(bytes)) {
        Ok(mut archive) => {
            if archive.len() > 4096 {
                return Err(nat_fatal(JvmError::Fatal(
                    "guest ZIP entry limit exceeded".into(),
                )));
            }
            let mut remaining = 8 * 1024 * 1024u64;
            let mut out = Vec::new();
            for i in 0..archive.len() {
                if let Ok(mut file) = archive.by_index(i) {
                    let name = file
                        .name()
                        .map_err(|_| ioe(vm, "invalid ZIP name"))?
                        .into_owned();
                    let mut content = Vec::new();
                    (&mut file)
                        .take(remaining + 1)
                        .read_to_end(&mut content)
                        .map_err(|_| ioe(vm, "invalid ZIP data"))?;
                    if content.len() as u64 > remaining {
                        return Err(nat_fatal(JvmError::Fatal(
                            "guest ZIP expansion limit exceeded".into(),
                        )));
                    }
                    remaining -= content.len() as u64;
                    out.push((name, content));
                }
            }
            out
        }
        Err(_) => Vec::new(),
    };
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(Native::ZipReader { entries, idx: -1 });
    Ok(JValue::Null)
}

fn zip_input_stream_get_next_entry(vm: &mut Vm, args: &[JValue]) -> R {
    let (name, size) = match payload_mut(vm, args[0]) {
        Some(Native::ZipReader { entries, idx }) => {
            *idx += 1;
            match entries.get(*idx as usize) {
                Some((name, bytes)) => (name.clone(), bytes.len() as i64),
                None => return Ok(JValue::Null),
            }
        }
        _ => return Err(npe(vm)),
    };
    alloc(
        vm,
        "Ljava/util/zip/ZipEntry;",
        Native::ZipEntry { name, size },
    )
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/zip/ZipEntry;"]
        instance "getSize" "()J" => getter!(ZipEntry { size, .. } => JValue::Long(*size));
        instance "isDirectory" "()Z" => getter!(ZipEntry { name, .. } => JValue::Int(i32::from(name.ends_with('/'))));
    ["Ljava/util/zip/ZipInputStream;"]
        instance "<init>" "(Ljava/io/InputStream;)V" => zip_input_stream_init;
        instance "getNextEntry" "()Ljava/util/zip/ZipEntry;" => zip_input_stream_get_next_entry;
        instance "closeEntry" "()V" => return_void;
        instance "close" "()V" => return_void;
    ["Ljava/util/zip/ZipEntry;"]
        instance "getName" "()Ljava/lang/String;" => |vm, args| {
            require_payload!(vm, args[0] => Native::ZipEntry { name, .. });
            let name = name.clone();
            Ok(new_str(vm, &name))
        };
};
