use super::*;

// Sequence headers from synthetic 1920x1080 black frames, cropped from 1088.
const AVC: &[u8] = &[
    0, 0, 1, 0x67, 0x42, 0xc0, 0x28, 0xda, 1, 0xe0, 8, 0x9f, 0x97, 1, 0x10,
];
const HEVC: &[u8] = &[
    0, 0, 1, 0x42, 1, 1, 1, 0x60, 0, 0, 3, 0, 0x90, 0, 0, 3, 0, 0, 3, 0, 0x78, 0xa0, 3, 0xc0, 0x80,
    0x11, 7, 0xcb, 0x96,
];

fn segment(sps: &[u8]) -> Vec<u8> {
    let mut ts = vec![0xff; transport::SNIFF];
    for packet in ts.chunks_exact_mut(188) {
        packet[0] = 0x47;
    }
    // Adaptation field leaves just enough room for PES and the first five SPS bytes.
    ts[..5].copy_from_slice(&[0x47, 0x41, 0, 0x30, 169]);
    ts[5] = 0;
    ts[174..183].copy_from_slice(&[0, 0, 1, 0xe0, 0, 0, 0x80, 0, 0]);
    ts[183..188].copy_from_slice(&sps[..5]);
    ts[188..192].copy_from_slice(&[0x47, 1, 0, 0x11]);
    ts[192..192 + sps.len() - 5].copy_from_slice(&sps[5..]);
    ts
}

#[test]
fn split_headers_and_misaligned_transport() {
    for sps in [AVC, HEVC] {
        let ts = segment(sps);
        assert_eq!(
            transport::video(&[&[7, 8][..], &ts].concat()),
            Some((256, 1920, 1080))
        );
        for len in 0..5 {
            assert_eq!(sps::dimensions(&sps[..len]), None);
        }
        for (index, value) in [(177, 0xc0), (191, 0x13), (3, 0xb0), (4, 255), (376, 0)] {
            let mut bad = ts.clone();
            bad[index] = value;
            assert_eq!(transport::video(&bad), None);
        }
    }
}

#[test]
fn peek_is_reusable_and_only_one_format_is_emitted() {
    with_vm(|vm| {
        let output = opaque_object(vm, "Landroidx/media3/extractor/PositionHolder;").unwrap();
        let receiver = "Landroidx/media3/extractor/PositionHolder;";
        vm.register_platform_method(
            receiver,
            "track",
            "(II)Landroidx/media3/extractor/TrackOutput;",
            true,
            |_, a| {
                assert_eq!(a[1..], [Int(256), Int(2)]);
                Ok(a[0])
            },
        )
        .unwrap();
        vm.register_platform_method(receiver, "endTracks", "()V", true, return_void)
            .unwrap();
        vm.register_platform_method(
            receiver,
            "format",
            "(Landroidx/media3/common/Format;)V",
            true,
            |vm, a| {
                let id = field(vm, a[1], "id")?;
                assert_eq!(peek_str(vm, id), Some("256"));
                assert_eq!(field(vm, a[1], "width")?, Int(1920));
                assert_eq!(field(vm, a[1], "height")?, Int(1080));
                assert_eq!(field(vm, a[0], "position")?, Long(0));
                set(vm, a[0], "position", Long(1))
            },
        )
        .unwrap();
        let reader = byte_input(vm, segment(HEVC).into()).unwrap();
        let source =
            opaque_object(vm, "Landroidx/media3/extractor/DefaultExtractorInput;").unwrap();
        inv_virt(
            vm,
            source,
            "<init>",
            "(Landroidx/media3/common/DataReader;JJ)V",
            &[reader, Long(0), Long(-1)],
        )
        .unwrap();
        let extractor = opaque_object(vm, "Landroidx/media3/extractor/ts/TsExtractor;").unwrap();
        for _ in 0..2 {
            assert_eq!(
                inv_virt(
                    vm,
                    extractor,
                    "sniff",
                    "(Landroidx/media3/extractor/ExtractorInput;)Z",
                    &[source]
                )
                .unwrap(),
                Int(1)
            );
        }
        assert_eq!(field(vm, source, "position").unwrap(), Long(0));
        init(vm, &[extractor, output]).unwrap();
        let signature = "(Landroidx/media3/extractor/ExtractorInput;Landroidx/media3/extractor/PositionHolder;)I";
        for result in [0, -1] {
            assert_eq!(
                inv_virt(vm, extractor, "read", signature, &[source, Null]).unwrap(),
                Int(result)
            );
        }
        assert_eq!(field(vm, output, "position").unwrap(), Long(1));
        release(vm, &[extractor]).unwrap();
        assert_eq!(field(vm, extractor, "output").unwrap(), Null);
    });
}

#[test]
fn unknown_length_is_bounded_and_invalid_peeks_are_rejected() {
    with_vm(|vm| {
        let reader = byte_input(vm, vec![0; LIMIT + 1].into()).unwrap();
        let source =
            opaque_object(vm, "Landroidx/media3/extractor/DefaultExtractorInput;").unwrap();
        input(vm, &[source, reader, Long(0), Long(-1)]).unwrap();
        let mut bytes = Vec::new();
        fill(vm, source, &mut bytes, LIMIT).unwrap();
        assert_eq!(bytes.len(), LIMIT);
        let invalid = byte_array(vm, vec![0; transport::SNIFF + 1]).unwrap();
        set(vm, source, "peek", invalid).unwrap();
        assert!(matches!(sniff(vm, &[Null, source]), Err(NatErr::Throw(_))));
    });
}

const DISCARD: &str = "Landroidx/media3/extractor/DiscardingTrackOutput;";
const DATA: &str = "Landroidx/media3/common/util/ParsableByteArray;";
const DEFAULTS: &str = "Landroidx/media3/extractor/TrackOutput$-CC;";

#[test]
fn discard_tracks_shared_buffer_and_bounds_positions() {
    with_vm(|vm| {
        let data = opaque_object(vm, DATA).unwrap();
        let buffer = byte_array(vm, vec![1, 2, 3, 4]).unwrap();
        inv_virt(vm, data, "<init>", "([BI)V", &[buffer, Int(3)]).unwrap();
        let output = opaque_object(vm, DISCARD).unwrap();
        inv_virt(vm, output, "<init>", "()V", &[]).unwrap();
        vm.gc(&[output.as_obj(), data.as_obj()]);
        assert_eq!(inv_virt(vm, data, "getData", "()[B", &[]).unwrap(), buffer);
        let write = |vm: &mut Vm, n| {
            let signature = "(Landroidx/media3/extractor/TrackOutput;Landroidx/media3/common/util/ParsableByteArray;I)V";
            vm.invoke_static(
                DEFAULTS,
                "$default$sampleData",
                signature,
                vec![output, data, Int(n)],
            )
        };
        write(vm, 2).unwrap();
        assert_eq!(
            inv_virt(vm, data, "getPosition", "()I", &[]).unwrap(),
            Int(2)
        );
        assert!(write(vm, 2).is_err());
        assert_eq!(inv_virt(vm, data, "bytesLeft", "()I", &[]).unwrap(), Int(1));
        write(vm, 1).unwrap();
        assert_eq!(
            inv_virt(vm, data, "getPosition", "()I", &[]).unwrap(),
            Int(3)
        );
        inv_virt(
            vm,
            output,
            "sampleMetadata",
            "(JIIILandroidx/media3/extractor/TrackOutput$CryptoData;)V",
            &[Long(5), Int(0), Int(3), Int(0), Null],
        )
        .unwrap();
    });
}

#[test]
fn discard_reads_one_bounded_chunk_and_distinguishes_eof() {
    with_vm(|vm| {
        let reader = byte_input(vm, vec![0; 4100].into()).unwrap();
        let output = opaque_object(vm, DISCARD).unwrap();
        inv_virt(vm, output, "<init>", "()V", &[]).unwrap();
        let consume = |vm: &mut Vm, allow| {
            inv_virt(
                vm,
                output,
                "sampleData",
                "(Landroidx/media3/common/DataReader;IZI)I",
                &[reader, Int(i32::MAX), Int(allow), Int(0)],
            )
        };
        assert_eq!(consume(vm, 0).unwrap(), Int(4096));
        assert_eq!(consume(vm, 0).unwrap(), Int(4));
        assert_eq!(consume(vm, 1).unwrap(), Int(-1));
        let Err(NatErr::Throw(id)) = consume(vm, 0) else {
            panic!("expected EOF")
        };
        assert_eq!(vm.class_desc_str(obj_class(vm, id)), "java.io.EOFException");
    });
}

#[test]
fn extractor_input_reads_peeked_bytes_before_underlying_reader() {
    with_vm(|vm| {
        let reader = byte_input(vm, vec![3, 4].into()).unwrap();
        let source =
            opaque_object(vm, "Landroidx/media3/extractor/DefaultExtractorInput;").unwrap();
        input(vm, &[source, reader, Long(0), Long(4)]).unwrap();
        let peek = byte_array(vm, vec![1, 2]).unwrap();
        set(vm, source, "peek", peek).unwrap();
        let out = byte_array(vm, vec![0; 4]).unwrap();
        let read = |vm: &mut Vm, off, len| {
            inv_virt(vm, source, "read", "([BII)I", &[out, Int(off), Int(len)])
        };
        assert!(read(vm, 3, 2).is_err());
        assert!(read(vm, i32::MAX, 1).is_err());
        assert_eq!(read(vm, 4, 0).unwrap(), Int(0));
        assert_eq!(read(vm, 0, 1).unwrap(), Int(1));
        assert_eq!(read(vm, 1, 3).unwrap(), Int(1));
        assert_eq!(read(vm, 2, 2).unwrap(), Int(2));
        assert_eq!(field(vm, source, "position").unwrap(), Long(4));
        assert_eq!(bytes_of(vm, out).unwrap(), [1, 2, 3, 4]);
    });
}

#[test]
fn default_reader_calls_guest_track_with_main_sample_part() {
    with_vm(|vm| {
        let receiver = "Landroidx/media3/extractor/PositionHolder;";
        let track = opaque_object(vm, receiver).unwrap();
        vm.register_platform_method(
            receiver,
            "sampleData",
            "(Landroidx/media3/common/DataReader;IZI)I",
            true,
            |_, a| {
                assert_eq!(a[2..], [Int(11), Int(1), Int(0)]);
                Ok(Int(7))
            },
        )
        .unwrap();
        let reader = byte_input(vm, vec![0; 11].into()).unwrap();
        let signature =
            "(Landroidx/media3/extractor/TrackOutput;Landroidx/media3/common/DataReader;IZ)I";
        let result = vm
            .invoke_static(
                DEFAULTS,
                "$default$sampleData",
                signature,
                vec![track, reader, Int(11), Int(1)],
            )
            .unwrap();
        assert_eq!(result, Int(7));
    });
}

#[test]
fn media_item_builder_and_headers_snapshot_when_reused() {
    with_vm(|vm| {
        let b = opaque_object(vm, "Landroidx/media3/common/MediaItem$Builder;").unwrap();
        inv_virt(vm, b, "<init>", "()V", &[]).unwrap();
        let uri = vm.alloc_string("https://media.example/video?sig=a%2Bb");
        let mime = vm.alloc_string("video/mp4");
        for (name, value) in [("setUri", uri), ("setMimeType", mime)] {
            assert_eq!(
                inv_virt(
                    vm,
                    b,
                    name,
                    "(Ljava/lang/String;)Landroidx/media3/common/MediaItem$Builder;",
                    &[value]
                )
                .unwrap(),
                b
            );
        }
        let item = inv_virt(vm, b, "build", "()Landroidx/media3/common/MediaItem;", &[]).unwrap();
        data::uri(vm, &[b, Null]).unwrap();
        let local = field(vm, item, "localConfiguration").unwrap();
        let address = field(vm, local, "uri").unwrap();
        assert_eq!(field(vm, local, "mimeType").unwrap(), mime);
        assert!(
            matches!(payload(vm,address),Some(Native::URI(value)) if value=="https://media.example/video?sig=a%2Bb")
        );
        let empty = data::build(vm, &[b]).unwrap();
        assert!(field(vm, empty, "localConfiguration")
            .unwrap()
            .is_null_ref());
        let properties = opaque_object(
            vm,
            "Landroidx/media3/datasource/HttpDataSource$RequestProperties;",
        )
        .unwrap();
        inv_virt(vm, properties, "<init>", "()V", &[]).unwrap();
        let name = vm.alloc_string("Content-Type");
        inv_virt(
            vm,
            properties,
            "set",
            "(Ljava/lang/String;Ljava/lang/String;)V",
            &[name, mime],
        )
        .unwrap();
        let snapshot = inv_virt(vm, properties, "getSnapshot", "()Ljava/util/Map;", &[]).unwrap();
        inv_virt(vm, properties, "clear", "()V", &[]).unwrap();
        assert!(inv_virt(vm, snapshot, "clear", "()V", &[]).is_err());
        assert_eq!(
            inv_virt(
                vm,
                snapshot,
                "get",
                "(Ljava/lang/Object;)Ljava/lang/Object;",
                &[name]
            )
            .unwrap(),
            mime
        );
        data::replace(vm, &[properties, snapshot]).unwrap();
        data::remove(vm, &[properties, name]).unwrap();
        assert_eq!(map_size(vm, &[properties]).unwrap(), Int(0));
        assert_eq!(map_size(vm, &[snapshot]).unwrap(), Int(1));
    });
}

#[test]
fn data_spec_range_transfers_and_http_failure_retain_identity() {
    with_vm(|vm| {
        let uri = alloc(
            vm,
            "Landroid/net/Uri;",
            Native::URI("https://media.example/".into()),
        )
        .unwrap();
        let spec = opaque_object(vm, "Landroidx/media3/datasource/DataSpec;").unwrap();
        assert!(data::spec(vm, &[spec, uri, Long(-1), Long(1)]).is_err());
        data::spec(vm, &[spec, uri, Long(12), Long(4)]).unwrap();
        assert_eq!(field(vm, spec, "position").unwrap(), Long(12));
        let source = opaque_object(vm, "Landroidx/media3/datasource/BaseDataSource;").unwrap();
        data::base(vm, &[source, Int(1)]).unwrap();
        assert!(data::transfer::<2>(vm, &[source, Int(2)]).is_err());
        data::transfer::<1>(vm, &[source, spec]).unwrap();
        data::transfer::<2>(vm, &[source, Int(2)]).unwrap();
        data::transfer::<3>(vm, &[source]).unwrap();
        assert!(data::transfer::<3>(vm, &[source]).is_err());
        let cause = Obj(vm.throwable_of("Ljava/net/SocketTimeoutException;", "timeout"));
        let error = data::io_error(vm, &[cause, spec, Int(1)]).unwrap();
        assert_eq!(field(vm, error, "reason").unwrap(), Int(2002));
        assert_eq!(field(vm, error, "dataSpec").unwrap(), spec);
        assert_eq!(
            inv_virt(vm, error, "getCause", "()Ljava/lang/Throwable;", &[]).unwrap(),
            cause
        );
    });
}

#[test]
fn track_metadata_snapshots_groups_formats_and_flags() {
    with_vm(|vm| {
        let format = opaque_object(vm, "Landroidx/media3/common/Format;").unwrap();
        let mime = vm.alloc_string("audio/aac");
        set(vm, format, "sampleMimeType", mime).unwrap();
        let values = object_array(vm, "Landroidx/media3/common/Format;", vec![format]).unwrap();
        let tracks = opaque_object(vm, "Landroidx/media3/common/TrackGroup;").unwrap();
        tracks::formats(vm, &[tracks, values]).unwrap();
        let selected = alloc_arr(vm, "Z", 1, || ArrayData::Bool(vec![true])).unwrap();
        let support = alloc_arr(vm, "I", 1, || ArrayData::Int(vec![4])).unwrap();
        let group = opaque_object(vm, "Landroidx/media3/common/Tracks$Group;").unwrap();
        tracks::group(vm, &[group, tracks, Int(1), support, selected]).unwrap();
        if let Some(Native::Array(ArrayData::Bool(flags))) = payload_mut(vm, selected) {
            flags[0] = false;
        }
        assert_eq!(vm.invoke_virtual(group, "getType", "()I").unwrap(), Int(1));
        assert_eq!(
            vm.invoke_virtual(group, "isSelected", "()Z").unwrap(),
            Int(1)
        );
        assert_eq!(
            inv_virt(
                vm,
                group,
                "getTrackFormat",
                "(I)Landroidx/media3/common/Format;",
                &[Int(0)]
            )
            .unwrap(),
            format
        );
        let source = alloc(vm, "Ljava/util/ArrayList;", Native::List(vec![group])).unwrap();
        let all = opaque_object(vm, "Landroidx/media3/common/Tracks;").unwrap();
        tracks::tracks(vm, &[all, source]).unwrap();
        list_clear(vm, &[source]).unwrap();
        let groups = vm
            .invoke_virtual(
                all,
                "getGroups",
                "()Lcom/google/common/collect/ImmutableList;",
            )
            .unwrap();
        assert_eq!(vm.invoke_virtual(groups, "size", "()I").unwrap(), Int(1));
        assert_eq!(
            inv_virt(vm, groups, "get", "(I)Ljava/lang/Object;", &[Int(0)]).unwrap(),
            group
        );
        assert!(vm.invoke_virtual(groups, "clear", "()V").is_err());
        let name = tracks::error_name(vm, &[Int(2004)]).unwrap();
        assert_eq!(peek_str(vm, name), Some("ERROR_CODE_IO_BAD_HTTP_STATUS"));
    })
}
