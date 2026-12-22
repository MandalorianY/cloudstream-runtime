//! Metadata-only Media3 bridge. No sample delivery, seeking or decoding.
use super::*;
use JValue::{Int, Long, Null, Obj};

mod data;
mod samples;
mod sps;
mod tracks;
mod transport;

pub(crate) const MEDIA3_TABLE: &[NativeEntry] = binding_table! {
    ["Lcom/google/common/collect/ImmutableList;"]
        static "copyOf" ["(Ljava/util/Collection;)Lcom/google/common/collect/ImmutableList;","(Ljava/lang/Iterable;)Lcom/google/common/collect/ImmutableList;"] => rooted_native!(tracks::copy);
        static "of" ["()Lcom/google/common/collect/ImmutableList;", "(Ljava/lang/Object;)Lcom/google/common/collect/ImmutableList;"] => tracks::immutable;
        instance "size" "()I" => LIST_SIZE;
        instance "isEmpty" "()Z" => LIST_IS_EMPTY;
        instance "get" "(I)Ljava/lang/Object;" => list_get;
        instance "iterator" "()Ljava/util/Iterator;" => list_iterator;
        instance "contains" "(Ljava/lang/Object;)Z" => list_contains;
        instance "indexOf" "(Ljava/lang/Object;)I" => list_index_of;
        instance "toArray" "()[Ljava/lang/Object;" => list_to_array;
        instance "set" "(ILjava/lang/Object;)Ljava/lang/Object;" => tracks::readonly;
        instance "add" ["(Ljava/lang/Object;)Z","(ILjava/lang/Object;)V"] => tracks::readonly;
        instance "remove" ["(Ljava/lang/Object;)Z","(I)Ljava/lang/Object;"] => tracks::readonly;
        instance "clear" "()V" => tracks::readonly;
    ["Landroidx/media3/common/Tracks;"]
        instance "<init>" "(Ljava/util/List;)V" => tracks::tracks;
        instance "getGroups" "()Lcom/google/common/collect/ImmutableList;" => |vm,a| field(vm,a[0],"groups");
    ["Landroidx/media3/common/TrackGroup;"]
        instance "<init>" ["([Landroidx/media3/common/Format;)V","(Ljava/lang/String;[Landroidx/media3/common/Format;)V"] => tracks::formats;
        instance "getFormat" "(I)Landroidx/media3/common/Format;" => tracks::format;
    ["Landroidx/media3/common/Tracks$Group;"]
        instance "<init>" "(Landroidx/media3/common/TrackGroup;Z[I[Z)V" => tracks::group;
        instance "getTrackFormat" "(I)Landroidx/media3/common/Format;" => tracks::track_format;
        instance "isTrackSelected" "(I)Z" => tracks::selected;
        instance "isSelected" "()Z" => tracks::selected;
        instance "getType" "()I" => tracks::kind;
        instance "getTrackSupport" "(I)I" => tracks::support;
        instance "isAdaptiveSupported" "()Z" => |vm,a| field(vm,a[0],"adaptive");
    ["Landroidx/media3/common/PlaybackException;"]
        instance "<init>" "(Ljava/lang/String;Ljava/lang/Throwable;I)V" => tracks::error;
        instance "getErrorCodeName" "()Ljava/lang/String;" => tracks::error_name;
        static "getErrorCodeName" "(I)Ljava/lang/String;" => tracks::error_name;
    ["Landroidx/media3/common/MediaItem$Builder;"]
        instance "<init>" "()V" => data::builder;
        instance "setUri" "(Ljava/lang/String;)Landroidx/media3/common/MediaItem$Builder;" => data::uri;
        instance "setMimeType" "(Ljava/lang/String;)Landroidx/media3/common/MediaItem$Builder;" => data::mime;
        instance "build" "()Landroidx/media3/common/MediaItem;" => data::build;
    ["Landroidx/media3/common/VideoSize;"]
        instance "<init>" "(II)V" => data::size;
    ["Landroidx/media3/datasource/DataSpec;"]
        instance "<init>" ["(Landroid/net/Uri;)V","(Landroid/net/Uri;JJ)V"] => data::spec;
    ["Landroidx/media3/datasource/HttpDataSource$RequestProperties;"]
        instance "<init>" "()V" => data::properties;
        instance "set" "(Ljava/lang/String;Ljava/lang/String;)V" => data::put;
        instance "remove" "(Ljava/lang/String;)V" => data::remove;
        instance "clear" "()V" => map_clear;
        instance "clearAndSet" "(Ljava/util/Map;)V" => data::replace;
        instance "getSnapshot" "()Ljava/util/Map;" => data::snapshot;
    ["Lorg/dexvm/media3/HeaderSnapshot;"]
        instance "get" "(Ljava/lang/Object;)Ljava/lang/Object;" => map_get;
        instance "containsKey" "(Ljava/lang/Object;)Z" => map_contains_key;
        instance "containsValue" "(Ljava/lang/Object;)Z" => map_contains_value;
        instance "size" "()I" => map_size;
        instance "isEmpty" "()Z" => map_is_empty;
        instance "entrySet" "()Ljava/util/Set;" => map_entries;
        instance "keySet" "()Ljava/util/Set;" => map_keys;
        instance "values" "()Ljava/util/Collection;" => map_values;
        instance "put" "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;" => data::readonly;
        instance "putAll" "(Ljava/util/Map;)V" => data::readonly;
        instance "remove" "(Ljava/lang/Object;)Ljava/lang/Object;" => data::readonly;
        instance "clear" "()V" => data::readonly;
    ["Landroidx/media3/datasource/BaseDataSource;"]
        instance "<init>" "(Z)V" => data::base;
        instance "addTransferListener" "(Landroidx/media3/datasource/TransferListener;)V" => data::listen;
        instance "transferInitializing" "(Landroidx/media3/datasource/DataSpec;)V" => rooted_native!(data::transfer::<0>);
        instance "transferStarted" "(Landroidx/media3/datasource/DataSpec;)V" => rooted_native!(data::transfer::<1>);
        instance "bytesTransferred" "(I)V" => rooted_native!(data::transfer::<2>);
        instance "transferEnded" "()V" => rooted_native!(data::transfer::<3>);
    ["Landroidx/media3/datasource/HttpDataSource$HttpDataSourceException;"]
        instance "<init>" "(Ljava/io/IOException;Landroidx/media3/datasource/DataSpec;II)V" => data::exception;
        static "createForIOException" "(Ljava/io/IOException;Landroidx/media3/datasource/DataSpec;I)Landroidx/media3/datasource/HttpDataSource$HttpDataSourceException;" => data::io_error;
    ["Landroidx/media3/extractor/DefaultExtractorInput;"]
        instance "<init>" "(Landroidx/media3/common/DataReader;JJ)V" => input;
        instance "read" "([BII)I" => rooted_native!(samples::read_input);
        instance "getLength" "()J" => |vm,a| field(vm,a[0],"length");
        instance "getPosition" "()J" => |vm,a| field(vm,a[0],"position");
    ["Landroidx/media3/common/util/TimestampAdjuster;"]
        instance "<init>" "(J)V" => return_void;
    ["Landroidx/media3/extractor/ts/DefaultTsPayloadReaderFactory;"]
        instance "<init>" "()V" => return_void;
    ["Landroidx/media3/common/util/ParsableByteArray;"]
        instance "<init>" ["()V", "(I)V", "([B)V", "([BI)V"] => samples::reset;
        instance "reset" ["(I)V", "([B)V", "([BI)V"] => samples::reset;
        instance "getData" "()[B" => |vm,a| field(vm,a[0],"data");
        instance "getPosition" "()I" => |vm,a| field(vm,a[0],"position");
        instance "limit" "()I" => |vm,a| field(vm,a[0],"limit");
        instance "bytesLeft" "()I" => samples::bytes_left;
        instance "setPosition" "(I)V" => samples::position;
        instance "skipBytes" "(I)V" => samples::skip;
    ["Landroidx/media3/extractor/DiscardingTrackOutput;"]
        instance "<init>" "()V" => samples::discard_init;
        instance "sampleData" "(Landroidx/media3/common/DataReader;IZI)I" => rooted_native!(samples::discard_reader);
        instance "sampleData" "(Landroidx/media3/common/util/ParsableByteArray;II)V" => rooted_native!(samples::discard_bytes);
        // DiscardingTrackOutput intentionally ignores format and sample metadata.
        instance "format" "(Landroidx/media3/common/Format;)V" => return_void;
        instance "sampleMetadata" "(JIIILandroidx/media3/extractor/TrackOutput$CryptoData;)V" => return_void;
    ["Landroidx/media3/extractor/TrackOutput;"]
        instance "durationUs" "(J)V" => return_void;
        instance "sampleData" "(Landroidx/media3/common/DataReader;IZ)I" => rooted_native!(samples::default_reader);
        instance "sampleData" "(Landroidx/media3/common/util/ParsableByteArray;I)V" => rooted_native!(samples::default_bytes);
    ["Landroidx/media3/extractor/TrackOutput$-CC;"]
        static "$default$durationUs" "(Landroidx/media3/extractor/TrackOutput;J)V" => return_void;
        static "$default$sampleData" "(Landroidx/media3/extractor/TrackOutput;Landroidx/media3/common/DataReader;IZ)I" => rooted_native!(samples::default_reader);
        static "$default$sampleData" "(Landroidx/media3/extractor/TrackOutput;Landroidx/media3/common/util/ParsableByteArray;I)V" => rooted_native!(samples::default_bytes);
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
        let n = (end - bytes.len()).min(4096) as i32;
        let count = samples::read_once(vm, reader, buf, 0, n)?;
        if count == -1 {
            break;
        }
        require_payload!(vm, buf => Native::Array(ArrayData::Byte(data)));
        bytes.extend(data[..count as usize].iter().map(|&b| b as u8));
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
    let id = vm.alloc_string(&pid.to_string());
    set(vm, format, "id", id)?;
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
