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
