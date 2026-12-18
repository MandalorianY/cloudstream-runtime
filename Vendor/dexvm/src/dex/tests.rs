use super::code::parse_code_item;
use super::*;

// Minimal hand-assembled dex: header + one string "hi" + empty tables.
fn minimal_dex() -> Vec<u8> {
    let mut d = Vec::new();
    d.extend_from_slice(b"dex\n035\0");
    d.extend_from_slice(&[0u8; 4]); // checksum
    d.extend_from_slice(&[0u8; 20]); // signature
    let file_size = 0x88; // header(0x70) + string_id(4) + string data(4) + map(16)
    d.extend_from_slice(&(file_size as u32).to_le_bytes());
    d.extend_from_slice(&0x70u32.to_le_bytes()); // header_size
    d.extend_from_slice(&0x1234_5678u32.to_le_bytes()); // endian
    d.extend_from_slice(&0u32.to_le_bytes()); // link_size
    d.extend_from_slice(&0u32.to_le_bytes()); // link_off
    d.extend_from_slice(&0x78u32.to_le_bytes()); // map_off
    d.extend_from_slice(&1u32.to_le_bytes()); // string_ids_size
    d.extend_from_slice(&0x70u32.to_le_bytes()); // string_ids_off
    d.extend_from_slice(&0u32.to_le_bytes()); // type_ids_size
    d.extend_from_slice(&0u32.to_le_bytes()); // type_ids_off
    d.extend_from_slice(&0u32.to_le_bytes()); // proto_ids_size
    d.extend_from_slice(&0u32.to_le_bytes()); // proto_ids_off
    d.extend_from_slice(&0u32.to_le_bytes()); // field_ids_size
    d.extend_from_slice(&0u32.to_le_bytes()); // field_ids_off
    d.extend_from_slice(&0u32.to_le_bytes()); // method_ids_size
    d.extend_from_slice(&0u32.to_le_bytes()); // method_ids_off
    d.extend_from_slice(&0u32.to_le_bytes()); // class_defs_size
    d.extend_from_slice(&0u32.to_le_bytes()); // class_defs_off
    d.extend_from_slice(&0u32.to_le_bytes()); // data_size
    d.extend_from_slice(&0u32.to_le_bytes()); // data_off
                                              // string_ids[0] = offset of string_data at 0x74
    d.extend_from_slice(&0x74u32.to_le_bytes());
    // string_data "hi": uleb utf16_len=2, bytes 'h','i', NUL
    d.push(2);
    d.extend_from_slice(b"hi\0");
    // map_list: one entry: type 0x0000 (header), size 1, off 0
    d.extend_from_slice(&1u32.to_le_bytes());
    d.extend_from_slice(&0x0000u32.to_le_bytes());
    d.extend_from_slice(&1u32.to_le_bytes());
    d.extend_from_slice(&0u32.to_le_bytes());
    d
}

#[test]
fn class_index_verifies_descriptor_and_keeps_first_definition() {
    let mut dex = DexFile::parse(&minimal_dex()).unwrap();
    dex.types.push(0);
    let class = ClassDef {
        class_idx: 0,
        access_flags: 0,
        superclass_idx: u32::MAX,
        interfaces_off: 0,
        source_file_idx: u32::MAX,
        class_data_offset: 0,
        static_values_off: 0,
        annotations_off: 0,
    };
    dex.classes.extend([class.clone(), class]);
    assert_eq!(dex.class_by_descriptor("hi"), Some(0));
    // Simulate a key collision: the hash alone never grants a match.
    assert_eq!(
        dex.lookup_class("other", DexFile::descriptor_key("hi")),
        None
    );
}

#[test]
fn code_decodes_from_shared_dex_bytes_with_either_alignment() {
    for offset in [0, 1] {
        let mut raw = vec![0; offset + 16];
        raw[offset + 12..offset + 16].copy_from_slice(&1u32.to_le_bytes());
        raw.extend_from_slice(&0x000eu16.to_le_bytes());
        let source = DexBytes::Owned(Arc::new(raw));
        let code = parse_code_item(&source, offset, &mut 0, Some(&source))
            .unwrap()
            .unwrap();
        drop(source);

        assert_eq!(code.instructions().collect::<Vec<_>>(), vec![0x000e]);
        assert!(matches!(
            code.decoded().unwrap().insns[0],
            insn::Insn::ReturnVoid
        ));
        assert!(code.tries.is_none());
    }
}

#[test]
fn parses_minimal_dex() {
    let dex = DexFile::parse(&minimal_dex()).expect("parse");
    assert_eq!(dex.strings.len(), 1);
    assert_eq!(&dex.strings[0], "hi");
    assert!(dex.types.is_empty());
}

#[test]
fn parser_reuses_owned_bytecode_buffer() {
    let bytes = minimal_dex();
    let address = bytes.as_ptr();
    let dex = DexFile::parse_owned(bytes).expect("parse");
    assert_eq!(dex.data.as_ptr(), address);
}

#[test]
fn rejects_bad_magic() {
    assert!(DexFile::parse(b"notadex........").is_err());
}

#[test]
fn rejects_reversed_endian() {
    let mut d = minimal_dex();
    d[40..44].copy_from_slice(&0x7856_3412u32.to_le_bytes());
    assert!(DexFile::parse(&d).is_err());
}

#[test]
fn decode_mutf8_with_nul() {
    assert_eq!(read::decode_mutf8(b"a\xc0\x80b\0").unwrap(), "a\u{0}b");
    assert_eq!(read::decode_mutf8(b"h\xc3\xa9llo\0").unwrap(), "héllo");
}

#[test]
fn sleb128_roundtrip() {
    let mut c = Cursor::new(&[0xc0, 0xbb, 0x78]); // -123456 (encoded)
    assert_eq!(c.sleb128().unwrap(), -123456);
}

#[test]
fn decodes_encoded_value_header_and_fixed_width_indices() {
    let mut byte = Cursor::new(&[0x00, 0xfe]);
    assert_eq!(
        EncodedValue::decode(&mut byte).unwrap(),
        EncodedValue::Byte(-2)
    );

    let mut int = Cursor::new(&[0x24, 0x34, 0x12]);
    assert_eq!(
        EncodedValue::decode(&mut int).unwrap(),
        EncodedValue::Int(0x1234)
    );

    let mut string = Cursor::new(&[0x37, 0x34, 0x12]);
    assert_eq!(
        EncodedValue::decode(&mut string).unwrap(),
        EncodedValue::String(0x1234)
    );

    let mut false_value = Cursor::new(&[0x1f]);
    assert_eq!(
        EncodedValue::decode(&mut false_value).unwrap(),
        EncodedValue::Bool(false)
    );
    let mut true_value = Cursor::new(&[0x3f]);
    assert_eq!(
        EncodedValue::decode(&mut true_value).unwrap(),
        EncodedValue::Bool(true)
    );
}
