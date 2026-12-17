//! okio host shims: in-memory `BufferedSource`/`Buffer` over a byte cursor.

use super::*;
#[cfg(test)]
use crate::permission::{FilesystemPermission, Permission};
use crate::vm::native::okhttp::resp_body_bytes;
use base64::engine::general_purpose::STANDARD as BASE64_STD;
use base64::Engine as _;
use sha2::{Digest, Sha256, Sha512};
use std::io::Write as _;

// ---- okio.ByteString: an immutable byte sequence, backed by a plain byte array ----

fn byte_string_decode_hex(vm: &mut Vm, args: &[JValue]) -> R {
    let text = jstr(vm, args[1])?;
    if text.len() % 2 != 0 {
        return Err(iae(vm, "odd hexadecimal length"));
    }
    let mut out = Vec::new();
    for pair in text.as_bytes().chunks(2) {
        let hex = std::str::from_utf8(pair).map_err(|_| iae(vm, "invalid hex"))?;
        out.push(u8::from_str_radix(hex, 16).map_err(|_| iae(vm, "invalid hex"))?);
    }
    byte_string_alloc(vm, out)
}
fn options_of(vm: &mut Vm, args: &[JValue]) -> R {
    let values = require_payload!(vm, args[1] => Native::Array(ArrayData::Obj(v)) => v.clone());
    for value in &values {
        if bytes_of(vm, *value).is_none() {
            return Err(iae(vm, "invalid byte string"));
        }
    }
    alloc(vm, "Lokio/Options;", Native::List(values))
}
fn source_select(vm: &mut Vm, args: &[JValue]) -> R {
    let values = require_payload!(vm, args[1] => Native::List(v) => v.clone());
    let Some(bytes) = okio_bytes_of(vm, args[0]) else {
        return Err(npe(vm));
    };
    for (index, value) in values.iter().enumerate() {
        let Some(prefix) = bytes_of(vm, *value) else {
            return Err(npe(vm));
        };
        if bytes.starts_with(&prefix) {
            match payload_mut(vm, args[0]) {
                Some(Native::OkioBuf { pos, .. })
                | Some(Native::ByteArrayInputStream { pos, .. }) => *pos += prefix.len(),
                _ => return Err(npe(vm)),
            }
            return Ok(JValue::Int(index as i32));
        }
    }
    Ok(JValue::Int(-1))
}

fn byte_string_alloc(vm: &mut Vm, bytes: Vec<u8>) -> R {
    let data: Vec<i8> = bytes.iter().map(|&b| b as i8).collect();
    alloc(
        vm,
        "Lokio/ByteString;",
        Native::Array(ArrayData::Byte(data)),
    )
}

fn byte_string_decode_base64(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[1])?;
    match BASE64_STD.decode(s.trim()) {
        Ok(bytes) => byte_string_alloc(vm, bytes),
        Err(_) => Ok(JValue::Null),
    }
}

fn byte_string_get_byte(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Array(ArrayData::Byte(bytes)));
    let i = int_of(vm, args[1]);
    match bytes.get(i as usize) {
        Some(&b) => Ok(JValue::Int(i32::from(b))),
        None => Err(iae(vm, format!("index {i} out of bounds"))),
    }
}

pub(crate) fn okio_source_input_stream(vm: &mut Vm, args: &[JValue]) -> R {
    let (bytes, pos) = match payload(vm, args[0]) {
        Some(Native::ByteArrayInputStream { bytes, pos }) => (bytes.clone(), *pos),
        Some(Native::Str(s)) => (s.as_bytes().to_vec().into(), 0),
        _ => return Err(npe(vm)),
    };
    alloc(vm, "Lokio/BufferedSource;", Native::OkioBuf { bytes, pos })
}

/// `Okio.source(File)` — reads the file's real bytes; throws
/// `java.io.FileNotFoundException` when the file does not exist, exactly
/// like okio. Callers rely on the exception to fall back to the network.
pub(crate) fn okio_source_file(vm: &mut Vm, args: &[JValue]) -> R {
    let path = require_payload!(vm, args[0] => Native::File { path } => path.clone());
    let bytes = super::private_files::read(vm, &path, usize::MAX)?;
    buffered_source(vm, "Lokio/BufferedSource;", bytes)
}

fn buffered_source(vm: &mut Vm, class: &str, bytes: impl Into<std::rc::Rc<Vec<u8>>>) -> R {
    alloc(
        vm,
        class,
        Native::OkioBuf {
            bytes: bytes.into(),
            pos: 0,
        },
    )
}

pub(crate) fn okio_source_response_body(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = resp_body_bytes(vm, args[0])?;
    buffered_source(vm, "Lokio/BufferedSource;", bytes)
}

fn okio_bytes_of(vm: &Vm, v: JValue) -> Option<&[u8]> {
    unread_bytes(vm, v).or_else(|| peek_str(vm, v).map(str::as_bytes))
}

/// `InflaterSource(source, inflater)`: eagerly reads and decompresses the
/// wrapped source, then behaves exactly like any other in-memory
/// `BufferedSource` from then on.
pub(crate) fn okio_inflater_source_init(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(compressed) = okio_bytes_of(vm, args[1]) else {
        return Err(npe(vm));
    };
    let nowrap = matches!(
        payload(vm, args[2]),
        Some(Native::Inflater { nowrap: true, .. })
    );
    let decompressed = if nowrap {
        miniz_oxide::inflate::decompress_to_vec_with_limit(&compressed, 8 * 1024 * 1024)
    } else {
        miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&compressed, 8 * 1024 * 1024)
    }
    .map_err(|_| ioe(vm, "invalid deflate data"))?;
    initialize_receiver!(
        vm,
        args,
        Native::OkioBuf {
            bytes: decompressed.into(),
            pos: 0,
        }
    )
}

/// `Okio.cipherSource(source, cipher)`: eagerly reads the wrapped source and
/// runs it through the already-initialized `Cipher` (decrypt or encrypt,
/// whichever mode the caller set up), yielding another in-memory source.
pub(crate) fn okio_cipher_source(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(input) = okio_bytes_of(vm, args[0]) else {
        return Err(npe(vm));
    };
    let len = input.len() as i32;
    let data: Vec<i8> = input.iter().map(|&b| b as i8).collect();
    let arr = alloc_arr(vm, "B", data.len(), move || ArrayData::Byte(data))?;
    let out = crate::vm::native::java::javax_crypto::cipher_do_final(
        vm,
        &[args[1], arr, JValue::Int(0), JValue::Int(len)],
    )?;
    let bytes = bytes_of(vm, out).unwrap_or_default();
    buffered_source(vm, "Lokio/CipherSource;", bytes)
}

/// `ForwardingSource(delegate)`: this VM has no partial reads to forward
/// through, so it's equivalent to just aliasing the delegate's buffer.
pub(crate) fn okio_forwarding_source_init(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(bytes) = okio_bytes_of(vm, args[1]).map(<[u8]>::to_vec) else {
        return Err(npe(vm));
    };
    initialize_receiver!(
        vm,
        args,
        Native::OkioBuf {
            bytes: bytes.into(),
            pos: 0,
        }
    )
}

/// `ForwardingSource.read(sink, byteCount)`: drains up to `byteCount` bytes
/// into `sink`'s buffer (both share the same in-memory `OkioBuf` shape).
pub(crate) fn okio_forwarding_source_read(vm: &mut Vm, args: &[JValue]) -> R {
    let want = long_of(vm, args[2]).max(0) as usize;
    require_payload!(vm, args[0] => Native::OkioBuf { bytes, pos });
    let window = ByteWindow::remaining(bytes, *pos);
    let count = window.range.len().min(want);
    if count == 0 {
        return Ok(JValue::Long(-1));
    }
    // A forwarding source commits its cursor only after the sink accepts the data.
    append_bytes_bounded(vm, args[1], &window.slice()[..count])?;
    if let Some(Native::OkioBuf { pos, .. }) = payload_mut(vm, args[0]) {
        *pos = window.range.start + count;
    }
    Ok(JValue::Long(count as i64))
}

fn file_arg_path(vm: &mut Vm, arg: JValue) -> Result<String, NatErr> {
    require_payload!(vm, arg => Native::File { path });
    Ok(path.clone())
}

pub(crate) fn okio_sink_file(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_arg_path(vm, args[0])?;
    let append = args.get(1).is_some_and(|v| int_of(vm, *v) != 0);
    super::private_files::write(vm, &path, 0, || {
        std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(!append)
            .append(append)
            .open(&path)
    })?
    .map_err(|e| fnf(vm, e.to_string()))?;
    alloc(
        vm,
        "Lokio/BufferedSink;",
        Native::OkioSink {
            path,
            bytes: Vec::new(),
            closed: false,
        },
    )
}

/// `source()` is already a BufferedSource for our in-memory payloads.
pub(crate) fn okio_identity(vm: &mut Vm, args: &[JValue]) -> R {
    let _ = vm;
    Ok(args[0])
}

pub(super) fn flush_sink(vm: &mut Vm, sink: JValue, create: bool) -> Result<(), NatErr> {
    let Some(Native::OkioSink {
        path,
        bytes,
        closed: false,
    }) = payload_mut(vm, sink)
    else {
        return Ok(());
    };
    if bytes.is_empty() {
        return Ok(());
    }
    let path = path.clone();
    let mut pending = std::mem::take(bytes);
    let mut written = 0;
    let result = super::private_files::write(vm, &path, pending.len() as u64, || {
        let mut file = std::fs::OpenOptions::new()
            .create(create)
            .append(true)
            .open(&path)?;
        while written < pending.len() {
            match file.write(&pending[written..]) {
                Ok(0) => return Err(std::io::ErrorKind::WriteZero.into()),
                Ok(count) => written += count,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
        Ok(())
    });
    if written < pending.len() {
        // Restore only the unwritten suffix so a retry never writes bytes twice.
        pending.drain(..written);
        if let Some(Native::OkioSink { bytes, .. }) = payload_mut(vm, sink) {
            *bytes = pending;
        }
    }
    vm.arena.update_payload_size(sink.as_obj());
    result?.map_err(|e| ioe(vm, e.to_string()))
}

pub(crate) fn okio_flush(vm: &mut Vm, args: &[JValue]) -> R {
    flush_sink(vm, args[0], true)?;
    Ok(JValue::Null)
}

pub(crate) fn okio_close(vm: &mut Vm, args: &[JValue]) -> R {
    flush_sink(vm, args[0], true)?;
    if let Some(Native::OkioSink { closed, .. }) = payload_mut(vm, args[0]) {
        *closed = true;
    }
    Ok(JValue::Null)
}

pub(crate) fn okio_sink_write_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let data = bytes_of(vm, args[1]).ok_or_else(|| npe(vm))?;
    let (offset, length) = if args.len() >= 4 {
        let offset = usize::try_from(int_of(vm, args[2])).unwrap_or(usize::MAX);
        let length = usize::try_from(int_of(vm, args[3])).unwrap_or(usize::MAX);
        (offset, length)
    } else {
        (0, data.len())
    };
    let Some(end) = offset.checked_add(length).filter(|end| *end <= data.len()) else {
        return Err(iae(vm, "byte range out of bounds"));
    };
    append_bytes_bounded(vm, args[0], &data[offset..end])?;
    Ok(args[0])
}

pub(crate) fn okio_get_buffer(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::OkioBuf { bytes, pos });
    let (bytes, pos) = (bytes.clone(), *pos);
    alloc(vm, "Lokio/Buffer;", Native::OkioBuf { bytes, pos })
}

pub(crate) fn okio_request(vm: &mut Vm, args: &[JValue]) -> R {
    let want = usize::try_from(args[1].as_long()).map_err(|_| iae(vm, "invalid byte count"))?;
    require_payload!(vm, args[0] => Native::OkioBuf { bytes, pos });
    Ok(JValue::Int(i32::from(want <= bytes.len() - *pos)))
}

pub(crate) fn okio_read_byte_array(vm: &mut Vm, args: &[JValue]) -> R {
    let size = match args.get(1) {
        Some(count) => {
            Some(usize::try_from(count.as_long()).map_err(|_| iae(vm, "invalid byte count"))?)
        }
        None => None,
    };
    require_payload!(mut vm, args[0] => Native::OkioBuf { bytes, pos });
    let remaining = bytes.len() - *pos;
    let len = size.unwrap_or(remaining);
    if len > remaining {
        return Err(guest_exception(
            vm,
            "Ljava/io/EOFException;",
            "end of buffer",
        ));
    }
    vm.execution.check_allocation(len).map_err(nat_fatal)?;
    require_payload!(mut vm, args[0] => Native::OkioBuf { bytes, pos });
    ByteWindow::take(bytes, pos, len).guest_array(vm)
}

fn okio_read_string(vm: &mut Vm, args: &[JValue]) -> R {
    let charset = jstr(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::OkioBuf { pos, bytes }
        | Native::ByteArrayInputStream { pos, bytes });
    let window = ByteWindow::take(bytes, pos, usize::MAX);
    Ok(vm.alloc_text(decode_octets(window.slice(), &charset)))
}

pub(crate) fn okio_read_utf8(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::OkioBuf { bytes, pos });
    let window = ByteWindow::take(bytes, pos, usize::MAX);
    Ok(vm.alloc_text(String::from_utf8_lossy(window.slice())))
}

/// okio.Buffer.get(long): indexed byte access, relative to the unread cursor.
pub(crate) fn okio_buffer_get(vm: &mut Vm, args: &[JValue]) -> R {
    let i = match args[1] {
        JValue::Long(n) => n,
        JValue::Int(n) => n as i64,
        _ => return Err(iae(vm, "invalid index")),
    };
    require_payload!(vm, args[0] => Native::OkioBuf { bytes, pos });
    let idx = *pos as i64 + i;
    match bytes.get(idx as usize) {
        Some(&b) => Ok(JValue::Int(b as i8 as i32)),
        None => Err(iae(vm, format!("index {i} out of bounds"))),
    }
}

fn okio_buffer_size(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::OkioBuf { bytes, pos });
    Ok(JValue::Long((bytes.len() - pos) as i64))
}

fn okio_buffer_write_range(vm: &mut Vm, args: &[JValue]) -> R {
    let input = bytes_of(vm, args[1]).ok_or_else(|| npe(vm))?;
    let off = int_of(vm, args[2]).max(0) as usize;
    let len = int_of(vm, args[3]).max(0) as usize;
    let end = off.saturating_add(len).min(input.len());
    let slice = if off <= end { &input[off..end] } else { &[] };
    append_bytes_bounded(vm, args[0], slice)?;
    Ok(args[0])
}

fn okio_buffer_input_stream(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::OkioBuf { bytes, pos });
    alloc(
        vm,
        "Ljava/io/InputStream;",
        Native::ByteArrayInputStream {
            bytes: bytes.clone(),
            pos: *pos,
        },
    )
}

fn okio_buffer_write_all(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(source) = okio_bytes_of(vm, args[1]).map(<[u8]>::to_vec) else {
        return Err(npe(vm));
    };
    let n = source.len() as i64;
    append_bytes_bounded(vm, args[0], &source)?;
    Ok(JValue::Long(n))
}

fn okio_buffer_read_into(vm: &mut Vm, args: &[JValue]) -> R {
    let want = long_of(vm, args[2]).max(0) as usize;
    require_payload!(mut vm, args[1] => Native::OkioBuf { bytes, pos });
    let window = ByteWindow::take(bytes, pos, want);
    if window.range.is_empty() {
        return Ok(JValue::Long(-1));
    }
    append_bytes_bounded(vm, args[0], window.slice())?;
    Ok(JValue::Long(window.range.len() as i64))
}

fn okio_buffer_read_byte(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::OkioBuf { bytes, pos });
    match ByteWindow::read_byte(bytes, pos) {
        Some(byte) => Ok(JValue::Int(byte as i8 as i32)),
        None => Err(guest_exception(
            vm,
            "Ljava/io/EOFException;",
            "end of buffer",
        )),
    }
}

fn okio_buffer_output_stream(vm: &mut Vm, args: &[JValue]) -> R {
    let buffer = args[0].as_obj();
    alloc(
        vm,
        "Ljava/io/OutputStream;",
        Native::OkioOutputStream(buffer),
    )
}

fn buffer_init(vm: &mut Vm, args: &[JValue]) -> R {
    let id = args[0].as_obj();
    vm.arena.objects[id as usize].native = Some(Native::OkioBuf {
        bytes: Default::default(),
        pos: 0,
    });
    vm.arena.update_payload_size(id);
    Ok(JValue::Null)
}

pub(crate) const OKIO_TABLE: &[NativeEntry] = binding_table! {
    ["Lokio/Buffer;"] instance "<init>" "()V" => buffer_init;
    ["Lokio/BufferedSource;"] instance "readString" "(Ljava/nio/charset/Charset;)Ljava/lang/String;" => okio_read_string;
    ["Lokio/Buffer;"] instance "readString" "(Ljava/nio/charset/Charset;)Ljava/lang/String;" => okio_read_string;
    ["Lokio/ByteString$Companion;"] instance "decodeHex" "(Ljava/lang/String;)Lokio/ByteString;" => byte_string_decode_hex;
    ["Lokio/Options$Companion;"] instance "of" "([Lokio/ByteString;)Lokio/Options;" => options_of;
    ["Lokio/BufferedSource;"] instance "select" "(Lokio/Options;)I" => source_select;
    ["Lokio/Buffer;"] instance "select" "(Lokio/Options;)I" => source_select;
    ["Lokio/ByteString$Companion;"]
        instance "decodeBase64" "(Ljava/lang/String;)Lokio/ByteString;" => byte_string_decode_base64;
        instance "encodeUtf8" "(Ljava/lang/String;)Lokio/ByteString;" => |vm, args| {
            let s = jstr(vm, args[1])?;
            byte_string_alloc(vm, s.into_bytes())
        };
    ["Lokio/ByteString;"]
        instance "hex" "()Ljava/lang/String;" => |vm, args| {
            let bytes = bytes_of(vm, args[0]).ok_or_else(|| npe(vm))?;
            let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            Ok(new_str(vm, &hex))
        };
        instance "toByteArray" "()[B" => |vm, args| {
            let bytes = bytes_of(vm, args[0]).ok_or_else(|| npe(vm))?;
            byte_array(vm, bytes)
        };
        instance "sha256" "()Lokio/ByteString;" => |vm, args| {
            let bytes = bytes_of(vm, args[0]).ok_or_else(|| npe(vm))?;
            byte_string_alloc(vm, Sha256::digest(&bytes).to_vec())
        };
        instance "sha512" "()Lokio/ByteString;" => |vm, args| {
            let bytes = bytes_of(vm, args[0]).ok_or_else(|| npe(vm))?;
            byte_string_alloc(vm, Sha512::digest(&bytes).to_vec())
        };
        instance "getByte" "(I)B" => byte_string_get_byte;
        instance "size" "()I" => |vm, args| {
            let bytes = bytes_of(vm, args[0]).ok_or_else(|| npe(vm))?;
            Ok(JValue::Int(bytes.len() as i32))
        };
        instance "utf8" "()Ljava/lang/String;" => |vm, args| {
            let bytes = bytes_of(vm, args[0]).ok_or_else(|| npe(vm))?;
            let s = String::from_utf8_lossy(&bytes).into_owned();
            Ok(new_str(vm, &s))
        };
    ["Lokio/Okio;"]
        static "source" "(Ljava/io/InputStream;)Lokio/Source;" => okio_source_input_stream;
        static "source" "(Ljava/io/File;)Lokio/Source;" => okio_source_file;
        static "sink" ["(Ljava/io/File;)Lokio/Sink;", "(Ljava/io/File;Z)Lokio/Sink;"] => okio_sink_file;
        static "sink$default" "(Ljava/io/File;ZILjava/lang/Object;)Lokio/Sink;" => okio_sink_file;
        static "buffer" ["(Lokio/Source;)Lokio/BufferedSource;", "(Lokio/Sink;)Lokio/BufferedSink;"] => okio_identity;
        static "cipherSource" "(Lokio/Source;Ljavax/crypto/Cipher;)Lokio/CipherSource;" => okio_cipher_source;
    ["Lokio/InflaterSource;"] instance "<init>" "(Lokio/Source;Ljava/util/zip/Inflater;)V" => okio_inflater_source_init;
    ["Lokio/ForwardingSource;"]
        instance "<init>" "(Lokio/Source;)V" => okio_forwarding_source_init;
        instance "read" "(Lokio/Buffer;J)J" => okio_forwarding_source_read;
    ["Lokio/Buffer;"]
        instance "writeAll" "(Lokio/Source;)J" => okio_buffer_write_all;
        instance "read" "(Lokio/Buffer;J)J" => okio_buffer_read_into;
        instance "writeByte" "(I)Lokio/Buffer;" => |vm, args| {
            let b = int_of(vm, args[1]) as u8;
            append_bytes_bounded(vm, args[0], &[b])?;
            Ok(args[0])
        };
        instance "readByte" "()B" => okio_buffer_read_byte;
        instance "write" ["([BII)Lokio/Buffer;", "([BII)Lokio/BufferedSink;"] => okio_buffer_write_range;
        instance "writeUtf8" "(Ljava/lang/String;)Lokio/Buffer;" => |vm, args| {
            let s = jstr(vm, args[1])?;
            append_bytes_bounded(vm, args[0], s.as_bytes())?;
            Ok(args[0])
        };
        instance "writeIntLe" "(I)Lokio/Buffer;" => |vm, args| {
            let v = int_of(vm, args[1]);
            append_bytes_bounded(vm, args[0], &v.to_le_bytes())?;
            Ok(args[0])
        };
        instance "inputStream" "()Ljava/io/InputStream;" => okio_buffer_input_stream;
    ["Lokio/ByteStreams;"]
        static "source" "(Ljava/io/InputStream;)Lokio/Source;" => okio_source_input_stream;
        static "buffer" "(Lokio/Source;)Lokio/BufferedSource;" => okio_identity;
    ["Lokio/ByteStreamsKt;"]
        static "source" "(Ljava/io/InputStream;)Lokio/Source;" => okio_source_input_stream;
        static "buffer" "(Lokio/Source;)Lokio/BufferedSource;" => okio_identity;
    ["Lokio/BufferedSource;"]
        instance "getBuffer" "()Lokio/Buffer;" => okio_get_buffer;
        instance "request" "(J)Z" => okio_request;
        instance "readByteArray" ["()[B", "(J)[B"] => okio_read_byte_array;
        instance "readUtf8" "()Ljava/lang/String;" => okio_read_utf8;
        instance "exhausted" "()Z" => getter!(OkioBuf { bytes, pos } => JValue::Int(i32::from(*pos >= bytes.len())));
    ["Lokio/Buffer;"]
        instance "get" "(J)B" => okio_buffer_get;
        instance "getByte" "(J)B" => okio_buffer_get;
        instance "size" "()J" => okio_buffer_size;
        instance "write" "([B)Lokio/Buffer;" => |vm, args| {
            let input = bytes_of(vm, args[1]).ok_or_else(|| npe(vm))?;
            append_bytes_bounded(vm, args[0], &input)?;
            Ok(args[0])
        };
        instance "outputStream" "()Ljava/io/OutputStream;" => okio_buffer_output_stream;
        instance "readByteArray" ["()[B", "(J)[B"] => okio_read_byte_array;
        instance "close" "()V" => okio_close;
    ["Lokio/Source;"] instance "close" "()V" => okio_close;
    ["Lokio/Sink;"] instance "close" "()V" => okio_close;
    ["Lokio/BufferedSink;"]
        instance "close" "()V" => okio_close;
        instance "flush" "()V" => okio_flush;
        instance "write" ["([B)Lokio/BufferedSink;", "([BII)Lokio/BufferedSink;"] => okio_sink_write_bytes;
        instance "writeUtf8" "(Ljava/lang/String;)Lokio/BufferedSink;" => |vm, args| {
            let value = jstr(vm, args[1])?;
            append_bytes_bounded(vm, args[0], value.as_bytes())?;
            Ok(args[0])
        };
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Context;

    #[test]
    fn file_sink_writes_and_enforces_permission() {
        let data = crate::test_fixture();
        let mut ctx = Context::new(&data).unwrap();
        let vm = ctx.vm();
        let root = vm.cache_root_path().to_owned();
        let path = format!("{root}/out.bin");
        let file = alloc(vm, "Ljava/io/File;", Native::File { path: path.clone() }).unwrap();
        assert!(matches!(okio_sink_file(vm, &[file]), Err(NatErr::Throw(_))));

        vm.perms
            .grant(Permission::Filesystem(FilesystemPermission::Path(
                root.clone(),
            )));
        std::fs::create_dir_all(&root).unwrap();
        let sink = okio_sink_file(vm, &[file]).unwrap();
        let bytes = vec![1_i8, 2, -1];
        let input = alloc_arr(vm, "B", bytes.len(), move || ArrayData::Byte(bytes)).unwrap();
        okio_sink_write_bytes(vm, &[sink, input]).unwrap();
        okio_flush(vm, &[sink]).unwrap();
        assert!(
            matches!(payload(vm, sink), Some(Native::OkioSink { bytes, .. }) if bytes.capacity() == 0)
        );
        okio_sink_write_bytes(vm, &[sink, input]).unwrap();
        okio_close(vm, &[sink]).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), vec![1, 2, 255, 1, 2, 255]);
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
}

#[cfg(test)]
mod shared_body_tests {
    use super::*;
    use std::rc::Rc;

    #[test]
    fn buffer_growth_can_use_exact_capacity_under_pressure() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let mut bytes = Vec::with_capacity(8);
        bytes.extend_from_slice(b"first ");
        let buffer = alloc(
            &mut vm,
            "Lokio/Buffer;",
            Native::OkioBuf {
                bytes: bytes.into(),
                pos: 0,
            },
        )
        .unwrap();
        vm.execution.memory_pressure = Some(Rc::new(|bytes| bytes > 0));
        vm.execution.exact_memory_pressure = Some(Rc::new(|bytes| bytes > 9));
        append_bytes_bounded(&mut vm, buffer, b"end").unwrap();
        assert_eq!(okio_bytes_of(&vm, buffer), Some(b"first end".as_slice()));
    }

    #[test]
    fn eight_response_bodies_share_storage_with_readers_and_detach_on_write() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let mut streams = Vec::new();
        for n in 0..8 {
            let body = Rc::new(vec![b'a' + n; 1024 * 1024]);
            let response = alloc(
                &mut vm,
                "Lokhttp3/ResponseBody;",
                Native::RespBody(crate::vm::object::ResponseContent::new(body.clone(), None)),
            )
            .unwrap();
            let source = okio_source_response_body(&mut vm, &[response]).unwrap();
            let peek = okio_get_buffer(&mut vm, &[source]).unwrap();
            let stream = okio_buffer_input_stream(&mut vm, &[source]).unwrap();
            streams.push((body, source, peek, stream));
        }

        for (body, source, peek, stream) in streams {
            for reader in [source, peek, stream] {
                match payload(&vm, reader) {
                    Some(Native::OkioBuf { bytes, pos })
                    | Some(Native::ByteArrayInputStream { bytes, pos }) => {
                        assert!(Rc::ptr_eq(bytes, &body));
                        assert_eq!(*pos, 0);
                    }
                    _ => panic!("missing buffer"),
                }
            }
            assert_eq!(
                okio_buffer_read_byte(&mut vm, &[peek]).unwrap(),
                JValue::Int(i32::from(body[0]))
            );
            append_bytes_bounded(&mut vm, peek, b"!").unwrap();
            match payload(&vm, peek) {
                Some(Native::OkioBuf { bytes, pos }) => {
                    assert!(!Rc::ptr_eq(bytes, &body));
                    assert_eq!(*pos, 1);
                    assert_eq!(bytes.last(), Some(&b'!'));
                }
                _ => panic!("missing buffer"),
            }
            assert_eq!(
                okio_buffer_size(&mut vm, &[source]).unwrap(),
                JValue::Long(1024 * 1024)
            );
            assert_eq!(body.len(), 1024 * 1024);
        }
    }
}

#[test]
fn guest_buffer_collects_and_consumes_request_body() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let buffer = alloc(&mut vm, "Lokio/Buffer;", Native::Opaque).unwrap();
    inv_virt(&mut vm, buffer, "<init>", "()V", &[]).unwrap();
    let body = alloc(
        &mut vm,
        "Lokhttp3/RequestBody;",
        Native::RequestBody {
            data: vec![0, 255, 1],
            content_type: None,
        },
    )
    .unwrap();
    inv_virt(
        &mut vm,
        body,
        "writeTo",
        "(Lokio/BufferedSink;)V",
        &[buffer],
    )
    .unwrap();
    for bytes in [vec![0, 255, 1], vec![]] {
        let value = inv_virt(&mut vm, buffer, "readByteArray", "()[B", &[]).unwrap();
        assert_eq!(bytes_of(&vm, value), Some(bytes));
    }
}

#[test]
fn response_body_snapshots_only_the_unread_buffer() {
    use std::rc::Rc;
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    for pos in [0, 1, 3] {
        let bytes = Rc::new(vec![1, 2, 3]);
        let source = alloc(
            &mut vm,
            "Lokio/Buffer;",
            Native::OkioBuf {
                bytes: bytes.clone(),
                pos,
            },
        )
        .unwrap();
        let body = super::okhttp::response_body_companion_create_source(
            &mut vm,
            &[JValue::Null, source, JValue::Null],
        )
        .unwrap();
        let snapshot = resp_body_bytes(&mut vm, body).unwrap();
        assert_eq!(Rc::ptr_eq(&bytes, &snapshot), pos == 0);
        append_bytes_bounded(&mut vm, source, &[4]).unwrap();
        assert_eq!(snapshot.as_slice(), &bytes[pos..]);
        assert_eq!(unread_bytes(&vm, source), Some(&[1, 2, 3, 4][pos..]));
    }
}
