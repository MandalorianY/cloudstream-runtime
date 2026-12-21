//! Metadata-only Media3 bridge. No sample delivery, seeking or decoding.
use super::*;
use JValue::{Int, Long, Null, Obj};

mod sps;
mod transport;

pub(crate) const MEDIA3_TABLE: &[NativeEntry] = binding_table! {
    ["Landroidx/media3/extractor/DefaultExtractorInput;"]
        instance "<init>" "(Landroidx/media3/common/DataReader;JJ)V" => input;
        instance "getLength" "()J" => |vm,a| field(vm,a[0],"length");
        instance "getPosition" "()J" => |vm,a| field(vm,a[0],"position");
    ["Landroidx/media3/common/util/TimestampAdjuster;"]
        instance "<init>" "(J)V" => return_void;
    ["Landroidx/media3/extractor/ts/DefaultTsPayloadReaderFactory;"]
        instance "<init>" "()V" => return_void;
    ["Landroidx/media3/extractor/DiscardingTrackOutput;"]
        instance "<init>" "()V" => return_void;
        instance "format" "(Landroidx/media3/common/Format;)V" => return_void;
    ["Landroidx/media3/extractor/PositionHolder;"]
        instance "<init>" "()V" => return_void;
    ["Landroidx/media3/extractor/ts/TsExtractor;"]
        instance "<init>" "()V" => return_void;
        instance "<init>" "(IILandroidx/media3/extractor/text/SubtitleParser$Factory;Landroidx/media3/common/util/TimestampAdjuster;Landroidx/media3/extractor/ts/TsPayloadReader$Factory;I)V" => return_void;
        instance "sniff" "(Landroidx/media3/extractor/ExtractorInput;)Z" => rooted_native!(sniff);
        instance "init" "(Landroidx/media3/extractor/ExtractorOutput;)V" => init;
        instance "read" "(Landroidx/media3/extractor/ExtractorInput;Landroidx/media3/extractor/PositionHolder;)I" => rooted_native!(read);
        instance "release" "()V" => release;
};

fn field(vm: &mut Vm, obj: JValue, name: &str) -> R {
    let Obj(id) = obj else { return Err(npe(vm)) };
    vm.instance_field(id, name)
        .ok_or_else(|| iae(vm, "Unexpected Media3 object"))
}

fn set(vm: &mut Vm, obj: JValue, name: &str, value: JValue) -> R {
    let Obj(id) = obj else { return Err(npe(vm)) };
    if !vm.instance_field_set(id, name, value) {
        return Err(iae(vm, "Unexpected Media3 object"));
    }
    Ok(Null)
}

fn input(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].is_null_ref() {
        return Err(npe(vm));
    }
    let position = long_of(vm, a[2]);
    let length = long_of(vm, a[3]);
    set(vm, a[0], "position", Long(position))?;
    set(vm, a[0], "length", Long(length))?;
    set(vm, a[0], "reader", a[1])
}

fn init(vm: &mut Vm, a: &[JValue]) -> R {
    set(vm, a[0], "done", Int(0))?;
    set(vm, a[0], "output", a[1])
}

fn release(vm: &mut Vm, a: &[JValue]) -> R {
    set(vm, a[0], "done", Int(1))?;
    set(vm, a[0], "output", Null)
}

// Bound both memory and the number of short guest reads, including unknown lengths.
const LIMIT: usize = 64 * 1024;
fn fill(vm: &mut Vm, input: JValue, bytes: &mut Vec<u8>, limit: usize) -> Result<(), NatErr> {
    let reader = field(vm, input, "reader")?;
    let Long(length) = field(vm, input, "length")? else {
        return Err(npe(vm));
    };
    let Long(pos) = field(vm, input, "position")? else {
        return Err(npe(vm));
    };
    let end = if length < 0 {
        limit
    } else {
        limit.min(length.saturating_sub(pos).max(0) as usize)
    };
    let buf = byte_array(vm, vec![0; end.saturating_sub(bytes.len()).min(4096)])?;
    while bytes.len() < end {
        vm.check_coroutine_deadlines()?;
        let n = (end - bytes.len()).min(4096) as i32;
        let got = inv_virt(vm, reader, "read", "([BII)I", &[buf, Int(0), Int(n)])?;
        match got {
            Int(-1) => break,
            Int(count) if (1..=n).contains(&count) => {
                require_payload!(vm, buf => Native::Array(ArrayData::Byte(data)));
                bytes.extend(data[..count as usize].iter().map(|&b| b as u8));
            }
            _ => return Err(ioe(vm, "Invalid Media3 DataReader count")),
        }
    }
    Ok(())
}

// Guest fields are not trusted, even if a normal constructor never exposes them.
fn peek_bytes(vm: &mut Vm, input: JValue) -> Result<Option<Vec<u8>>, NatErr> {
    let peek = field(vm, input, "peek")?;
    if peek.is_null_ref() {
        return Ok(None);
    }
    require_payload!(vm, peek => Native::Array(ArrayData::Byte(data)));
    if data.len() > transport::SNIFF {
        return Err(ioe(vm, "Invalid Media3 peek buffer"));
    }
    Ok(bytes_of(vm, peek))
}

fn sniff(vm: &mut Vm, a: &[JValue]) -> R {
    let input = a[1];
    let bytes = if let Some(bytes) = peek_bytes(vm, input)? {
        bytes
    } else {
        let mut bytes = Vec::new();
        fill(vm, input, &mut bytes, transport::SNIFF)?;
        let peek = byte_array(vm, bytes.clone())?;
        set(vm, input, "peek", peek)?;
        bytes
    };
    Ok(Int(i32::from(transport::sync(&bytes).is_some())))
}

fn read(vm: &mut Vm, a: &[JValue]) -> R {
    let (extractor, input) = (a[0], a[1]);
    if field(vm, extractor, "done")? == Int(1) {
        return Ok(Int(-1));
    }
    let output = field(vm, extractor, "output")?;
    if output.is_null_ref() {
        return Err(npe(vm));
    }
    set(vm, extractor, "done", Int(1))?;
    let mut bytes = peek_bytes(vm, input)?.unwrap_or_default();
    set(vm, input, "peek", Null)?;
    fill(vm, input, &mut bytes, LIMIT)?;
    let Long(pos) = field(vm, input, "position")? else {
        return Err(npe(vm));
    };
    set(
        vm,
        input,
        "position",
        Long(pos.saturating_add(bytes.len() as i64)),
    )?;
    let Some((pid, width, height)) = transport::video(&bytes) else {
        return Ok(Int(-1));
    };
    let track = inv_virt(
        vm,
        output,
        "track",
        "(II)Landroidx/media3/extractor/TrackOutput;",
        &[Int(pid), Int(2)],
    )?;
    inv_virt(vm, output, "endTracks", "()V", &[])?;
    let format = opaque_object(vm, "Landroidx/media3/common/Format;")?;
    set(vm, format, "width", Int(width))?;
    set(vm, format, "height", Int(height))?;
    inv_virt(
        vm,
        track,
        "format",
        "(Landroidx/media3/common/Format;)V",
        &[format],
    )?;
    Ok(Int(0))
}

#[cfg(test)]
mod tests;
