use super::*;

/// Code-unit span of an inline data payload (switch table or array data),
/// if this instruction owns one. The payload may sit anywhere in the code
/// stream, so decode_all must skip over it when the linear scan reaches it.
fn payload_span(insn: &Insn) -> Option<(u32, u32)> {
    match insn {
        Insn::PackedSwitch(_, payload, _, targets) => {
            Some((*payload, *payload + 4 + 2 * targets.len() as u32))
        }
        Insn::SparseSwitch(_, payload, table) => {
            Some((*payload, *payload + 2 + 4 * table.keys.len() as u32))
        }
        Insn::FillArrayData(_, payload, data) => {
            let words = match data.as_ref() {
                FillArray::Byte(v) => (v.len() as u32).div_ceil(2),
                FillArray::Short(v) | FillArray::Char(v) => v.len() as u32,
                FillArray::Int(v) => 2 * v.len() as u32,
                FillArray::Wide(v) => 4 * v.len() as u32,
            };
            Some((*payload, *payload + 4 + words))
        }
        _ => None,
    }
}

/// Fully decoded code: instructions plus their code-unit offsets (needed to
/// map try/catch ranges, which address code units, onto instruction indices).
#[derive(Debug, Clone)]
pub struct Decoded {
    pub insns: Arc<[Insn]>,
    pub units: Arc<[u32]>,
    /// Length in code units of each instruction (same order as `insns`).
    pub sizes: Arc<[u32]>,
    /// Total number of code units.
    pub words: u32,
}

/// Decode an entire code item into `Insn`s, recording code-unit offsets.
pub fn decode_all(insns: &[u16]) -> Result<Decoded, DexError> {
    decode_stream(insns, decode)
}

/// Inspect the complete layout even when the VM cannot execute a known opcode.
/// The returned placeholders are for static inspection only.
pub fn decode_for_audit(insns: &[u16]) -> Result<(Decoded, Vec<(u32, u8)>), DexError> {
    let mut unsupported = Vec::new();
    let decoded = decode_stream(insns, |insns, pc| {
        let opcode = insns[pc] as u8;
        let width = match opcode {
            0xfa | 0xfb => 4,
            0xfc | 0xfd => 3,
            0xfe | 0xff => 2,
            _ => return decode(insns, pc),
        };
        if pc + width > insns.len() {
            return Err(DexError::new(pc * 2, "short unsupported instruction"));
        }
        unsupported.push((pc as u32, opcode));
        Ok((Insn::Nop, pc + width))
    })?;
    Ok((decoded, unsupported))
}

fn decode_stream(
    insns: &[u16],
    mut instruction: impl FnMut(&[u16], usize) -> Result<(Insn, usize), DexError>,
) -> Result<Decoded, DexError> {
    let mut v = Vec::new();
    let mut u = Vec::new();
    let mut s = Vec::new();
    let mut skips: Vec<(u32, u32)> = Vec::new();
    let mut pc = 0usize;
    while pc < insns.len() {
        if let Some(&(_, end)) = skips.iter().find(|(start, _)| *start as usize == pc) {
            pc = end as usize;
            continue;
        }
        let (insn, next) = instruction(insns, pc)?;
        if let Some(span) = payload_span(&insn) {
            skips.push(span);
        }
        u.push(pc as u32);
        s.push((next - pc) as u32);
        pc = next;
        v.push(insn);
    }
    Ok(Decoded {
        insns: Arc::from(v),
        units: Arc::from(u),
        sizes: Arc::from(s),
        words: insns.len() as u32,
    })
}
