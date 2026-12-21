use super::*;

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
    let mut pc = 0usize;
    while pc < insns.len() {
        // Pseudo-instructions carry their own size, including for backward references.
        match insns[pc] {
            tag @ (0x0100 | 0x0200) => {
                let bad = || DexError::new(pc * 2, "truncated switch payload");
                let n = usize::from(*insns.get(pc + 1).ok_or_else(bad)?);
                let width = if tag == 0x0100 { 4 + 2 * n } else { 2 + 4 * n };
                if width > insns.len() - pc {
                    return Err(bad());
                }
                pc += width;
                continue;
            }
            0x0300 => {
                pc = decode::array_layout(insns, pc)?.2;
                continue;
            }
            _ => {}
        }
        let (insn, next) = instruction(insns, pc)?;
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
