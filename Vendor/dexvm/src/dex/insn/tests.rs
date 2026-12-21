use super::*;

#[test]
fn static_audit_can_inspect_past_multiple_unsupported_instructions() {
    let insns = [0x00fc, 0, 0, 0x1012, 0x00ff, 0, 0x000e];
    let (decoded, unsupported) = decode_for_audit(&insns).unwrap();
    assert_eq!(unsupported, [(0, 0xfc), (4, 0xff)]);
    assert_eq!(&*decoded.units, &[0, 3, 4, 6]);
    assert_eq!(decoded.insns[1], Insn::Const4(0, 1));
    assert!(decode_all(&insns).is_err());
}

#[test]
fn arithmetic_encodings_share_operations_but_not_register_layouts() {
    for offset in 0..32 {
        let (wide, next) = decode(&[0x0390 + offset, 0x0503], 0).unwrap();
        assert_eq!(next, 2);
        assert_eq!(decode(&[0x53b0 + offset], 0).unwrap(), (wide, 1));
        assert!(decode(&[0x90 + offset], 0).is_err());
    }
    for offset in 0..8 {
        assert_eq!(
            dec(&[0x53d0 + offset, 0xfffe], 0),
            dec(&[0x03d8 + offset, 0xfe05], 0)
        );
    }
    assert_eq!(
        dec(&[0x03d9, 0xfe05], 0),
        Insn::BinopLit(LitOp::Rsub, 3, 5, -2)
    );
    assert_eq!(
        dec(&[0x03e2, 0xfe05], 0),
        Insn::BinopLit(LitOp::Bin(Binop::Ushr), 3, 5, -2)
    );
}

fn dec(insns: &[u16], pc: usize) -> Insn {
    decode(insns, pc).expect("decode").0
}

#[test]
fn const_forms() {
    assert_eq!(dec(&[0x12 | (0xf << 12)], 0), Insn::Const4(0, -1));
    assert_eq!(dec(&[0x12 | (2 << 8) | (3 << 12)], 0), Insn::Const4(2, 3));
    assert_eq!(dec(&[0x13 | (3 << 8), 0x1234], 0), Insn::Const16(3, 0x1234));
    assert_eq!(
        dec(&[0x14 | (1 << 8), 0x5678, 0x1234], 0),
        Insn::Const(1, 0x12345678)
    );
    assert_eq!(
        dec(&[0x15 | (4 << 8), 0x1234], 0),
        Insn::ConstHigh16(4, 0x12340000)
    );
    assert_eq!(
        dec(&[0x18, 0xdef0, 0x9abc, 0x5678, 0x1234], 0),
        Insn::ConstWide(0, 0x123456789abcdef0)
    );
    // const-wide/16 v9, -2
    assert_eq!(dec(&[0x16 | (9 << 8), 0xfffe], 0), Insn::ConstWide16(9, -2));
}

#[test]
fn branches() {
    assert_eq!(dec(&[0x28 | (3 << 8)], 0), Insn::Goto(3));
    assert_eq!(dec(&[0x28 | (0xfd << 8)], 0), Insn::Goto((-3i32) as u32));
    assert_eq!(
        dec(&[0, 0, 0x29, 0xfff6], 2),
        Insn::Goto(2 + (-10i32) as u32)
    );
    assert_eq!(
        dec(&[0, 0, 0, 0, 0x38 | (1 << 8), 0x7f], 4),
        Insn::IfZ(IfOp::Ez, 1, 4 + 0x7f)
    );
    assert_eq!(
        dec(&[0, 0, 0, 0, 0, 0, 0, 0, 0x33 | (1 << 12), 0xfffc], 8),
        Insn::If(IfOp::Ne, 0, 1, 8u32.wrapping_add((-4i32) as u32))
    );
}

#[test]
fn invoke_forms() {
    // invoke-static {v1, v2}, method#0x1234
    // word0: A=2 (count), G=0; word1: BBBB=0x1234; word2: C=1, D=2, E=0, F=0
    let insns = [0x71 | (2 << 12), 0x1234, 1 | (2 << 4)];
    assert_eq!(
        dec(&insns, 0),
        Insn::Invoke(
            InvokeKind::Static,
            0x1234,
            Args {
                count: 2,
                regs: [1, 2, 0, 0, 0],
                range: false,
                base: 0
            }
        )
    );
    // invoke-virtual/range {v5..v8}, method#1
    assert_eq!(
        dec(&[0x74 | (4 << 8), 1, 5], 0),
        Insn::Invoke(
            InvokeKind::Virtual,
            1,
            Args {
                count: 4,
                regs: [0; 5],
                range: true,
                base: 5
            }
        )
    );
    // invoke-interface with 5 args: regs C=1,D=2,E=3,F=4,G=5
    // word0: A=5, G=5; word1: BBBB=0; word2: F=4,E=3,D=2,C=1
    let insns = [
        0x72 | (5 << 12) | (5 << 8),
        0,
        (4 << 12) | (3 << 8) | (2 << 4) | 1,
    ];
    assert_eq!(
        dec(&insns, 0),
        Insn::Invoke(
            InvokeKind::Interface,
            0,
            Args {
                count: 5,
                regs: [1, 2, 3, 4, 5],
                range: false,
                base: 0
            }
        )
    );
    // real akuma bytes: invoke-direct {v1, v0}, Lk;-><init>(I)V (method#138)
    let insns = [0x70 | (2 << 12), 0x8a, 1];
    assert_eq!(
        dec(&insns, 0),
        Insn::Invoke(
            InvokeKind::Direct,
            138,
            Args {
                count: 2,
                regs: [1, 0, 0, 0, 0],
                range: false,
                base: 0
            }
        )
    );
}

#[test]
fn field_ops() {
    assert_eq!(dec(&[0x52 | (1 << 12), 0x2a], 0), Insn::IGet(0, 1, 0x2a));
    assert_eq!(dec(&[0x62 | (2 << 8), 0x100], 0), Insn::SGetObj(2, 0x100));
    assert_eq!(dec(&[0x5a | (1 << 12), 7], 0), Insn::IPutWide(0, 1, 7));
    assert_eq!(dec(&[0x61 | (3 << 8), 0x4], 0), Insn::SGetWide(3, 4));
}

#[test]
fn instance_of_preserves_full_type_index() {
    assert_eq!(
        dec(&[0x20 | (2 << 8) | (3 << 12), 0x1234], 0),
        Insn::InstanceOf(2, 3, 0x1234)
    );
}

#[test]
fn arrays() {
    assert_eq!(dec(&[0x23 | (1 << 12), 0x4], 0), Insn::NewArray(0, 1, 4));
    assert_eq!(
        dec(&[0x44, (1 & 0xff) | (2 << 8)], 0),
        Insn::AGet(ArrayElem::Int, 0, 1, 2)
    );
    assert_eq!(
        dec(&[0x4d, (1 & 0xff) | (2 << 8)], 0),
        Insn::APut(ArrayElem::Obj, 0, 1, 2)
    );
}

#[test]
fn arithmetic() {
    // add-int v0, v1, v2 (23x, int)
    assert_eq!(
        dec(&[0x90, (1 & 0xff) | (2 << 8)], 0),
        Insn::Binop(Binop::Add, NumericType::Int, 0, 1, 2)
    );
    // sub-double/2addr v3, v4
    assert_eq!(
        dec(&[0xcc | (3 << 8) | (4 << 12)], 0),
        Insn::Binop(Binop::Sub, NumericType::Double, 3, 3, 4)
    );
    // add-int/lit16 v0, v1, -1
    assert_eq!(
        dec(&[0xd0 | (1 << 12), 0xffff], 0),
        Insn::BinopLit(LitOp::Bin(Binop::Add), 0, 1, -1)
    );
    assert_eq!(
        dec(&[0xd1 | (1 << 12), 5], 0),
        Insn::BinopLit(LitOp::Rsub, 0, 1, 5)
    );
    // shl-int/lit8 v0, v1, 2 (22b: dest bits 8-15, src low byte, lit high byte)
    assert_eq!(
        dec(&[0xe0, (1 & 0xff) | (2 << 8)], 0),
        Insn::BinopLit(LitOp::Bin(Binop::Shl), 0, 1, 2)
    );
    // neg-int (12x unop)
    assert_eq!(dec(&[0x7b | (1 << 12)], 0), Insn::Unop(Unop::NegInt, 0, 1));
    // int-to-long
    assert_eq!(
        dec(&[0x81 | (1 << 12)], 0),
        Insn::Unop(Unop::IntToLong, 0, 1)
    );
    // quick opcodes (odex-only) are not supported
    let r = decode(&[0xe3, 0x12], 0);
    assert!(r.is_err());
}

#[test]
fn signed_wide_literals_preserve_both_boundaries() {
    for value in [i32::MIN, -65537, -1, 0, 65535, i32::MAX] {
        let words = [0x0317, value as u16, (value >> 16) as u16];
        assert_eq!(
            decode(&words, 0).unwrap(),
            (Insn::ConstWide32(3, i64::from(value)), 3)
        );
    }
}

#[test]
fn move_32x_preserves_both_registers_in_order() {
    for op in [0x03, 0x06, 0x09] {
        let (insn, next) = decode(&[op, 300, 513], 0).unwrap();
        assert_eq!(next, 3);
        let (dst, src) = match insn {
            Insn::Move(d, s) if op != 0x06 => (d, s),
            Insn::MoveWide(d, s) if op == 0x06 => (d, s),
            other => panic!("unexpected move: {other:?}"),
        };
        assert_eq!((usize::from(dst), src), (300, 513));
    }
}

#[test]
fn modern_opcodes_match_dex_formats() {
    for (op, family) in [
        (0xfa, "invoke-polymorphic"),
        (0xfb, "invoke-polymorphic"),
        (0xfc, "invoke-custom"),
        (0xfd, "invoke-custom"),
    ] {
        assert!(decode(&[op, 0, 0, 0], 0).unwrap_err().msg.contains(family));
    }
    assert_eq!(dec(&[0x03fe, 7], 0), Insn::ConstMethodHandle(3, 7));
    assert_eq!(dec(&[0x03ff, 7], 0), Insn::ConstMethodType(3, 7));
}

#[test]
fn backward_payloads_are_data_in_both_decoders() {
    for (op, payload) in [
        (0x26, vec![0x0300, 1, 3, 0, 0xfffa, 0x00ff]),
        (0x2b, vec![0x0100, 1, 0x00fa, 0, 3, 0]),
        (0x2c, vec![0x0200, 1, 0x00fa, 0, 3, 0]),
    ] {
        let mut words = vec![0x0029, 8];
        words.extend(payload);
        words.extend([op, 0xfffa, 0xffff, 0x0e]);
        assert_eq!(&*decode_all(&words).unwrap().units, &[0, 8, 11]);
        let (audit, unsupported) = decode_for_audit(&words).unwrap();
        assert_eq!(&*audit.units, &[0, 8, 11]);
        assert!(unsupported.is_empty());
    }
}

#[test]
fn array_payload_widths_preserve_little_endian_bits() {
    for (width, count, expected) in [
        (1, 3, FillArray::Byte(vec![1, 2, 3])),
        (2, 2, FillArray::Short(vec![0x0201, 0x0403])),
        (4, 1, FillArray::Int(vec![0x04030201])),
        (8, 1, FillArray::Wide(vec![0x0807060504030201])),
    ] {
        let words = [
            0x26, 4, 0, 0x0e, 0x0300, width, count, 0, 0x0201, 0x0403, 0x0605, 0x0807,
        ];
        assert_eq!(
            dec(&words, 0),
            Insn::FillArrayData(0, 4, Box::new(expected))
        );
    }
    for short in [&[0x0100, 1][..], &[0x0200, 1], &[0x0300, 8, 1, 0]] {
        assert!(decode_all(short).is_err());
    }
}
