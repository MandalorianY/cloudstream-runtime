use super::*;

pub fn decode(insns: &[u16], pc: usize) -> Result<(Insn, usize), DexError> {
    let word = *insns
        .get(pc)
        .ok_or_else(|| DexError::new(pc * 2, "instruction past end of code"))?;
    let op = (word & 0xff) as u8;
    // 4-bit A for formats 12x/11n/22s/22b/22c/22t/35c/10t
    let a4 = ((word >> 8) & 0x0f) as u8;
    let b4 = ((word >> 12) & 0x0f) as u8;
    // 8-bit A for AA formats
    let a8 = ((word >> 8) & 0xff) as u8;
    // target helper: offset is relative to the instruction address, in code units
    let tgt = |off: i32| (pc as i64 + i64::from(off)) as u32;
    let w1 = || -> Result<u16, DexError> {
        insns
            .get(pc + 1)
            .copied()
            .ok_or_else(|| DexError::new((pc + 1) * 2, "short instruction"))
    };
    let w2 = || -> Result<u16, DexError> {
        insns
            .get(pc + 2)
            .copied()
            .ok_or_else(|| DexError::new((pc + 2) * 2, "short instruction"))
    };

    match op {
        0x00 => Ok((Insn::Nop, pc + 1)),
        0x01 => Ok((Insn::Move(a4, u16::from(b4)), pc + 1)),
        0x02 => Ok((Insn::Move(a8, w1()?), pc + 2)),
        0x03 => Ok((Insn::Move(w2()? as u8, w1()?), pc + 3)), // 32x: dst=AAAA, src=BBBB
        0x04 => Ok((Insn::MoveWide(a4, u16::from(b4)), pc + 1)),
        0x05 => Ok((Insn::MoveWide(a8, w1()?), pc + 2)),
        0x06 => Ok((Insn::MoveWide(w2()? as u8, w1()?), pc + 3)),
        0x07 => Ok((Insn::Move(a4, u16::from(b4)), pc + 1)),
        0x08 => Ok((Insn::Move(a8, w1()?), pc + 2)),
        0x09 => Ok((Insn::Move(w2()? as u8, w1()?), pc + 3)),
        0x0a => Ok((Insn::MoveResult(a8), pc + 1)),
        0x0b => Ok((Insn::MoveResultWide(a8), pc + 1)),
        0x0c => Ok((Insn::MoveResult(a8), pc + 1)),
        0x0d => Ok((Insn::MoveException(a8), pc + 1)),
        0x0e => Ok((Insn::ReturnVoid, pc + 1)),
        0x0f => Ok((Insn::Return(a8), pc + 1)),
        0x10 => Ok((Insn::ReturnWide(a8), pc + 1)),
        0x11 => Ok((Insn::Return(a8), pc + 1)),
        // const forms
        0x12 => Ok((Insn::Const4(a4, ((b4 << 4) as i8) >> 4), pc + 1)), // sign-extend 4 bits
        0x13 => Ok((Insn::Const16(a8, w1()? as i16), pc + 2)),
        0x14 => Ok((
            Insn::Const(a8, i32::from(w1()?) | (i32::from(w2()?) << 16)),
            pc + 3,
        )),
        0x15 => Ok((Insn::ConstHigh16(a8, i32::from(w1()? as i16) << 16), pc + 2)),
        0x16 => Ok((Insn::ConstWide16(a8, i64::from(w1()? as i16)), pc + 2)),
        0x17 => Ok((
            Insn::ConstWide32(a8, i64::from(w1()?) | (i64::from(w2()?) << 16)),
            pc + 3,
        )),
        0x18 => {
            let v = i64::from(w1()?)
                | (i64::from(w2()?) << 16)
                | (i64::from(w3(insns, pc)?) << 32)
                | (i64::from(w4(insns, pc)?) << 48);
            Ok((Insn::ConstWide(a8, v), pc + 5))
        }
        0x19 => Ok((
            Insn::ConstWideHigh16(a8, i64::from(w1()? as i16) << 48),
            pc + 2,
        )),
        0x1a => Ok((Insn::ConstString(a8, u32::from(w1()?)), pc + 2)),
        0x1b => Ok((
            Insn::ConstStringJumbo(a8, u32::from(w1()?) | (u32::from(w2()?) << 16)),
            pc + 3,
        )),
        0x1c => Ok((Insn::ConstClass(a8, u32::from(w1()?)), pc + 2)),
        0x1d => Ok((Insn::MonitorEnter(a8), pc + 1)),
        0x1e => Ok((Insn::MonitorExit(a8), pc + 1)),
        0x1f => Ok((Insn::CheckCast(a8, u32::from(w1()?)), pc + 2)),
        0x20 => Ok((Insn::InstanceOf(a4, b4, u32::from(w1()?)), pc + 2)),
        0x21 => Ok((Insn::ArrayLength(a4, b4), pc + 1)),
        0x22 => Ok((Insn::NewInstance(a8, u32::from(w1()?)), pc + 2)),
        0x23 => Ok((Insn::NewArray(a4, b4, u32::from(w1()?)), pc + 2)),
        0x24 => {
            let (args, type_idx) = args_35c(word, w1()?, w2()?)?;
            Ok((Insn::FilledNewArray(args, type_idx), pc + 3))
        }
        0x25 => {
            let args = Args {
                count: a8,
                regs: [0; 5],
                range: true,
                base: w2()?,
            };
            Ok((Insn::FilledNewArray(args, u32::from(w1()?)), pc + 3))
        }
        0x26 => {
            let off = i32::from(w1()?) | (i32::from(w2()?) << 16);
            let payload = tgt(off) as usize;
            let data = decode_fill_array_data(insns, payload)?;
            Ok((
                Insn::FillArrayData(a8, payload as u32, Box::new(data)),
                pc + 3,
            ))
        }
        0x27 => Ok((Insn::Throw(a8), pc + 1)),
        0x28 => Ok((Insn::Goto(tgt(((word >> 8) as u8) as i8 as i32)), pc + 1)),
        0x29 => Ok((Insn::Goto(tgt(i32::from(w1()? as i16))), pc + 2)),
        0x2a => {
            let off = i32::from(w1()?) | (i32::from(w2()?) << 16);
            Ok((Insn::Goto(tgt(off)), pc + 3))
        }
        0x2b => {
            let off = i32::from(w1()?) | (i32::from(w2()?) << 16);
            let payload = tgt(off) as usize;
            if insns.get(payload).copied() != Some(0x0100) {
                return Err(DexError::new(payload * 2, "bad packed-switch payload"));
            }
            let size = *insns
                .get(payload + 1)
                .ok_or_else(|| DexError::new(payload * 2, "switch oob"))?
                as usize;
            let first_key = i32::from(
                *insns
                    .get(payload + 2)
                    .ok_or_else(|| DexError::new(payload * 2, "switch oob"))?,
            ) | (i32::from(
                *insns
                    .get(payload + 3)
                    .ok_or_else(|| DexError::new(payload * 2, "switch oob"))?,
            ) << 16);
            let mut targets = Vec::with_capacity(size);
            for i in 0..size {
                let t = i32::from(
                    *insns
                        .get(payload + 4 + i * 2)
                        .ok_or_else(|| DexError::new(payload * 2, "switch oob"))?,
                ) | (i32::from(
                    *insns
                        .get(payload + 5 + i * 2)
                        .ok_or_else(|| DexError::new(payload * 2, "switch oob"))?,
                ) << 16);
                targets.push(tgt(t) as i32);
            }
            Ok((
                Insn::PackedSwitch(a8, payload as u32, first_key, targets.into_boxed_slice()),
                pc + 3,
            ))
        }
        0x2c => {
            let off = i32::from(w1()?) | (i32::from(w2()?) << 16);
            let payload = tgt(off) as usize;
            if insns.get(payload).copied() != Some(0x0200) {
                return Err(DexError::new(payload * 2, "bad sparse-switch payload"));
            }
            let size = *insns
                .get(payload + 1)
                .ok_or_else(|| DexError::new(payload * 2, "switch oob"))?
                as usize;
            let mut keys = Vec::with_capacity(size);
            let mut targets = Vec::with_capacity(size);
            for i in 0..size {
                let k = i32::from(
                    *insns
                        .get(payload + 2 + i * 2)
                        .ok_or_else(|| DexError::new(payload * 2, "switch oob"))?,
                ) | (i32::from(
                    *insns
                        .get(payload + 3 + i * 2)
                        .ok_or_else(|| DexError::new(payload * 2, "switch oob"))?,
                ) << 16);
                keys.push(k);
                let t = i32::from(
                    *insns
                        .get(payload + 2 + (size + i) * 2)
                        .ok_or_else(|| DexError::new(payload * 2, "switch oob"))?,
                ) | (i32::from(
                    *insns
                        .get(payload + 3 + (size + i) * 2)
                        .ok_or_else(|| DexError::new(payload * 2, "switch oob"))?,
                ) << 16);
                targets.push(tgt(t) as i32);
            }
            Ok((
                Insn::SparseSwitch(
                    a8,
                    payload as u32,
                    Box::new(SparseSwitchTable {
                        keys: keys.into(),
                        targets: targets.into(),
                    }),
                ),
                pc + 3,
            ))
        }
        0x2d..=0x31 => {
            let cmp = match op {
                0x2d => CmpOp::CmplFloat,
                0x2e => CmpOp::CmpgFloat,
                0x2f => CmpOp::CmplDouble,
                0x30 => CmpOp::CmpgDouble,
                _ => CmpOp::CmpLong,
            };
            Ok((
                Insn::Cmp(cmp, a8, (w1()? & 0xff) as u8, (w1()? >> 8) as u8),
                pc + 2,
            ))
        }
        0x32..=0x37 => {
            let ifop = match op {
                0x32 => IfOp::Eq,
                0x33 => IfOp::Ne,
                0x34 => IfOp::Lt,
                0x35 => IfOp::Ge,
                0x36 => IfOp::Gt,
                _ => IfOp::Le,
            };
            Ok((Insn::If(ifop, a4, b4, tgt(i32::from(w1()? as i16))), pc + 2))
        }
        0x38..=0x3d => {
            let ifop = match op {
                0x38 => IfOp::Ez,
                0x39 => IfOp::Nz,
                0x3a => IfOp::Ltz,
                0x3b => IfOp::Gez,
                0x3c => IfOp::Gtz,
                _ => IfOp::Lez,
            };
            Ok((Insn::IfZ(ifop, a8, tgt(i32::from(w1()? as i16))), pc + 2))
        }
        // aget/aput (23x: AA|op CC|BB)
        0x44 => Ok((
            Insn::AGet(ArrayElem::Int, a8, (w1()? & 0xff) as u8, (w1()? >> 8) as u8),
            pc + 2,
        )),
        0x45 => Ok((
            Insn::AGet(
                ArrayElem::Wide,
                a8,
                (w1()? & 0xff) as u8,
                (w1()? >> 8) as u8,
            ),
            pc + 2,
        )),
        0x46 => Ok((
            Insn::AGet(ArrayElem::Obj, a8, (w1()? & 0xff) as u8, (w1()? >> 8) as u8),
            pc + 2,
        )),
        0x47 => Ok((
            Insn::AGet(
                ArrayElem::Bool,
                a8,
                (w1()? & 0xff) as u8,
                (w1()? >> 8) as u8,
            ),
            pc + 2,
        )),
        0x48 => Ok((
            Insn::AGet(
                ArrayElem::Byte,
                a8,
                (w1()? & 0xff) as u8,
                (w1()? >> 8) as u8,
            ),
            pc + 2,
        )),
        0x49 => Ok((
            Insn::AGet(
                ArrayElem::Char,
                a8,
                (w1()? & 0xff) as u8,
                (w1()? >> 8) as u8,
            ),
            pc + 2,
        )),
        0x4a => Ok((
            Insn::AGet(
                ArrayElem::Short,
                a8,
                (w1()? & 0xff) as u8,
                (w1()? >> 8) as u8,
            ),
            pc + 2,
        )),
        0x4b => Ok((
            Insn::APut(ArrayElem::Int, a8, (w1()? & 0xff) as u8, (w1()? >> 8) as u8),
            pc + 2,
        )),
        0x4c => Ok((
            Insn::APut(
                ArrayElem::Wide,
                a8,
                (w1()? & 0xff) as u8,
                (w1()? >> 8) as u8,
            ),
            pc + 2,
        )),
        0x4d => Ok((
            Insn::APut(ArrayElem::Obj, a8, (w1()? & 0xff) as u8, (w1()? >> 8) as u8),
            pc + 2,
        )),
        0x4e => Ok((
            Insn::APut(
                ArrayElem::Bool,
                a8,
                (w1()? & 0xff) as u8,
                (w1()? >> 8) as u8,
            ),
            pc + 2,
        )),
        0x4f => Ok((
            Insn::APut(
                ArrayElem::Byte,
                a8,
                (w1()? & 0xff) as u8,
                (w1()? >> 8) as u8,
            ),
            pc + 2,
        )),
        0x50 => Ok((
            Insn::APut(
                ArrayElem::Char,
                a8,
                (w1()? & 0xff) as u8,
                (w1()? >> 8) as u8,
            ),
            pc + 2,
        )),
        0x51 => Ok((
            Insn::APut(
                ArrayElem::Short,
                a8,
                (w1()? & 0xff) as u8,
                (w1()? >> 8) as u8,
            ),
            pc + 2,
        )),
        // iget/iput (22c: A|B 4-bit each)
        0x52 => Ok((Insn::IGet(a4, b4, u32::from(w1()?)), pc + 2)),
        0x53 => Ok((Insn::IGetWide(a4, b4, u32::from(w1()?)), pc + 2)),
        0x54 => Ok((Insn::IGetObj(a4, b4, u32::from(w1()?)), pc + 2)),
        0x55..=0x58 => Ok((Insn::IGet(a4, b4, u32::from(w1()?)), pc + 2)),
        0x59 => Ok((Insn::IPut(a4, b4, u32::from(w1()?)), pc + 2)),
        0x5a => Ok((Insn::IPutWide(a4, b4, u32::from(w1()?)), pc + 2)),
        0x5b => Ok((Insn::IPutObj(a4, b4, u32::from(w1()?)), pc + 2)),
        0x5c..=0x5f => Ok((Insn::IPut(a4, b4, u32::from(w1()?)), pc + 2)),
        // sget/sput (21c: AA 8-bit)
        0x60 => Ok((Insn::SGet(a8, u32::from(w1()?)), pc + 2)),
        0x61 => Ok((Insn::SGetWide(a8, u32::from(w1()?)), pc + 2)),
        0x62 => Ok((Insn::SGetObj(a8, u32::from(w1()?)), pc + 2)),
        0x63..=0x66 => Ok((Insn::SGet(a8, u32::from(w1()?)), pc + 2)),
        0x67 => Ok((Insn::SPut(a8, u32::from(w1()?)), pc + 2)),
        0x68 => Ok((Insn::SPutWide(a8, u32::from(w1()?)), pc + 2)),
        0x69 => Ok((Insn::SPutObj(a8, u32::from(w1()?)), pc + 2)),
        0x6a..=0x6d => Ok((Insn::SPut(a8, u32::from(w1()?)), pc + 2)),
        // invoke (35c / 3rc)
        0x6e..=0x72 => {
            let (method_idx, args) = args_35c(word, w1()?, w2()?)?;
            let kind = match op {
                0x6e => InvokeKind::Virtual,
                0x6f => InvokeKind::Super,
                0x70 => InvokeKind::Direct,
                0x71 => InvokeKind::Static,
                _ => InvokeKind::Interface,
            };
            Ok((Insn::Invoke(kind, args, method_idx), pc + 3))
        }
        0x74..=0x78 => {
            let args = Args {
                count: a8,
                regs: [0; 5],
                range: true,
                base: w2()?,
            };
            let kind = match op {
                0x74 => InvokeKind::Virtual,
                0x75 => InvokeKind::Super,
                0x76 => InvokeKind::Direct,
                0x77 => InvokeKind::Static,
                _ => InvokeKind::Interface,
            };
            Ok((Insn::Invoke(kind, u32::from(w1()?), args), pc + 3))
        }
        // unops (12x)
        0x7b..=0x8f => Ok((Insn::Unop(unary_opcode(op), a4, b4), pc + 1)),
        // 23x and 12x share the same 32 operations, in the same order.
        0x90..=0xcf => {
            let code = (op - 0x90) % 32;
            let (ty, index) = match code {
                0..=10 => (NumericType::Int, code),
                11..=21 => (NumericType::Long, code - 11),
                22..=26 => (NumericType::Float, code - 22),
                _ => (NumericType::Double, code - 27),
            };
            let operation = ARITHMETIC[index as usize];
            if op < 0xb0 {
                let [left, right] = w1()?.to_le_bytes();
                Ok((Insn::Binop(operation, ty, a8, left, right), pc + 2))
            } else {
                Ok((Insn::Binop(operation, ty, a4, a4, b4), pc + 1))
            }
        }
        // Literal forms use reverse subtraction in place of subtraction.
        0xd0..=0xe2 => {
            let word = w1()?;
            let (index, dst, src, literal) = if op < 0xd8 {
                (op - 0xd0, a4, b4, i32::from(word as i16))
            } else {
                let [src, byte] = word.to_le_bytes();
                (op - 0xd8, a8, src, i32::from(byte as i8))
            };
            let operation = match ARITHMETIC[index as usize] {
                Binop::Sub => LitOp::Rsub,
                other => LitOp::Bin(other),
            };
            Ok((Insn::BinopLit(operation, dst, src, literal), pc + 2))
        }
        0xfb | 0xfc => Err(DexError::new(pc * 2, "invoke-polymorphic not supported")),
        0xfd | 0xfe => Err(DexError::new(pc * 2, "invoke-custom not supported")),
        0xff => Ok((Insn::ConstMethodHandle(a8, u32::from(w1()?)), pc + 2)),
        other => Err(DexError::new(
            pc * 2,
            format!("unknown opcode {other:#04x}"),
        )),
    }
}

// DEX numeric families share this prefix; floats stop after remainder.
const ARITHMETIC: [Binop; 11] = [
    Binop::Add,
    Binop::Sub,
    Binop::Mul,
    Binop::Div,
    Binop::Rem,
    Binop::And,
    Binop::Or,
    Binop::Xor,
    Binop::Shl,
    Binop::Shr,
    Binop::Ushr,
];

fn w3(insns: &[u16], pc: usize) -> Result<u16, DexError> {
    insns
        .get(pc + 3)
        .copied()
        .ok_or_else(|| DexError::new((pc + 3) * 2, "short instruction"))
}
fn w4(insns: &[u16], pc: usize) -> Result<u16, DexError> {
    insns
        .get(pc + 4)
        .copied()
        .ok_or_else(|| DexError::new((pc + 4) * 2, "short instruction"))
}

/// Decode format 35c (used by invoke-* and filled-new-array).
/// word0: A|G|op -> A=count (bits 15-12), G=5th reg (bits 11-8)
/// word1: BBBB = full 16-bit reference index
/// word2: F|E|D|C -> C=1st reg (bits 0-3), D=2nd (4-7), E=3rd (8-11), F=4th (12-15)
fn args_35c(word: u16, w1: u16, w2: u16) -> Result<(Args, u32), DexError> {
    let count = ((word >> 12) & 0x0f) as u8;
    let regs = [
        (w2 & 0x0f) as u8,          // C: arg 0
        ((w2 >> 4) & 0x0f) as u8,   // D: arg 1
        ((w2 >> 8) & 0x0f) as u8,   // E: arg 2
        ((w2 >> 12) & 0x0f) as u8,  // F: arg 3
        ((word >> 8) & 0x0f) as u8, // G: arg 4
    ];
    Ok((
        Args {
            count,
            regs,
            range: false,
            base: 0,
        },
        u32::from(w1),
    ))
}

fn decode_fill_array_data(insns: &[u16], payload: usize) -> Result<FillArray, DexError> {
    if insns.get(payload).copied() != Some(0x0300) {
        return Err(DexError::new(payload * 2, "bad fill-array-data payload"));
    }
    let width = *insns
        .get(payload + 1)
        .ok_or_else(|| DexError::new(payload * 2, "fill-array oob"))? as usize;
    let size = (u32::from(
        *insns
            .get(payload + 2)
            .ok_or_else(|| DexError::new(payload * 2, "fill-array oob"))?,
    ) | (u32::from(
        *insns
            .get(payload + 3)
            .ok_or_else(|| DexError::new(payload * 2, "fill-array oob"))?,
    ) << 16)) as usize;
    let bytes = size * width;
    let start = payload + 4;
    let mut raw = Vec::with_capacity(bytes);
    for i in 0..bytes {
        let w = insns
            .get(start + i / 2)
            .ok_or_else(|| DexError::new((start + i / 2) * 2, "fill-array oob"))?;
        let b = if i % 2 == 0 {
            (w & 0xff) as u8
        } else {
            (w >> 8) as u8
        };
        raw.push(b);
    }
    Ok(match width {
        1 => FillArray::Byte(raw),
        2 => {
            let mut v = Vec::with_capacity(size);
            for i in 0..size {
                v.push(u16::from_le_bytes([raw[i * 2], raw[i * 2 + 1]]));
            }
            FillArray::Short(v)
        }
        4 => {
            let mut v = Vec::with_capacity(size);
            for i in 0..size {
                v.push(u32::from_le_bytes([
                    raw[i * 4],
                    raw[i * 4 + 1],
                    raw[i * 4 + 2],
                    raw[i * 4 + 3],
                ]));
            }
            FillArray::Int(v)
        }
        8 => {
            let mut v = Vec::with_capacity(size);
            for i in 0..size {
                v.push(u64::from_le_bytes([
                    raw[i * 8],
                    raw[i * 8 + 1],
                    raw[i * 8 + 2],
                    raw[i * 8 + 3],
                    raw[i * 8 + 4],
                    raw[i * 8 + 5],
                    raw[i * 8 + 6],
                    raw[i * 8 + 7],
                ]));
            }
            FillArray::Wide(v)
        }
        other => {
            return Err(DexError::new(
                payload * 2,
                format!("bad fill-array-data width {other}"),
            ))
        }
    })
}
