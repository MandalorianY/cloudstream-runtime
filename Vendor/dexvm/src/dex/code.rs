use super::*;

#[derive(Debug, Clone)]
pub struct TryItem {
    pub start_addr: u32,
    pub insn_count: u16,
    /// Handler list: (type_idx, handler addr in code units). `catch_all` address if present.
    pub handlers: Vec<(u32, u32)>,
    pub catch_all: Option<u32>,
}

#[derive(Clone)]
pub struct CodeItem {
    pub registers_size: u16,
    pub ins_size: u16,
    pub outs_size: u16,
    pub(super) source: DexBytes,
    pub(super) insns_offset: u32,
    pub(super) insns_count: u32,
    pub tries: Option<Arc<[TryItem]>>,
}

impl std::fmt::Debug for CodeItem {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CodeItem")
            .field("registers_size", &self.registers_size)
            .field("ins_size", &self.ins_size)
            .field("outs_size", &self.outs_size)
            .field("insns_offset", &self.insns_offset)
            .field("insns_count", &self.insns_count)
            .field("tries", &self.tries)
            .finish()
    }
}

// Decode debug positions only when a guest asks for a stack frame's line.
// Malformed or absent debug data must not prevent executing the method.
fn debug_line(data: &[u8], pc: u32) -> Option<i32> {
    let mut cursor = Cursor::new(data);
    let mut line = i32::try_from(cursor.uleb128().ok()?).ok()?;
    let count = cursor.uleb128().ok()?;
    if count > 65535 {
        return None;
    }
    for _ in 0..count {
        cursor.uleb128().ok()?;
    }
    let mut position = None;
    let mut address = 0u32;
    for _ in 0..65536 {
        match cursor.u8().ok()? {
            0 => return position,
            1 => address = address.checked_add(cursor.uleb128().ok()?)?,
            2 => line = line.checked_add(cursor.sleb128().ok()?)?,
            op @ (3 | 4) => {
                for _ in 0..op {
                    cursor.uleb128().ok()?;
                }
            }
            5 | 6 | 9 => {
                cursor.uleb128().ok()?;
            }
            7 | 8 => {}
            op => {
                let delta = op - 10;
                address = address.checked_add(u32::from(delta / 15))?;
                line = line.checked_add(i32::from(delta % 15) - 4)?;
                if address <= pc {
                    position = Some(line);
                }
            }
        }
        if address > pc {
            return position;
        }
    }
    None
}

#[test]
fn debug_positions_skip_locals_and_handle_signed_deltas() {
    let data = [42, 1, 0, 14, 3, 0, 0, 0, 1, 2, 2, 0x7d, 14, 30, 0];
    assert_eq!(debug_line(&data, 1), Some(42));
    assert_eq!(debug_line(&data, 2), Some(39));
    assert_eq!(debug_line(&data, 3), Some(40));
    assert_eq!(debug_line(&data[..9], 3), None);
}

impl CodeItem {
    pub(crate) fn source_line(&self, pc: u32) -> Option<i32> {
        let start = (self.insns_offset as usize).checked_sub(8)?;
        let offset =
            u32::from_le_bytes(self.source.get(start..start + 4)?.try_into().ok()?) as usize;
        if offset == 0 {
            return None;
        }
        debug_line(self.source.get(offset..)?, pc)
    }

    fn instruction_bytes(&self) -> &[u8] {
        let start = self.insns_offset as usize;
        &self.source[start..start + self.instruction_count() * 2]
    }

    pub fn instruction_count(&self) -> usize {
        self.insns_count as usize
    }

    pub fn instructions(&self) -> impl ExactSizeIterator<Item = u16> + '_ {
        self.instruction_bytes()
            .chunks_exact(2)
            .map(|unit| u16::from_le_bytes([unit[0], unit[1]]))
    }

    pub fn decoded(&self) -> Result<Arc<insn::Decoded>, DexError> {
        if cfg!(target_endian = "little") {
            // Every pair of initialized bytes is a valid u16. Use the borrowed
            // words only when the validated range is aligned in host memory.
            let (prefix, words, suffix) = unsafe { self.instruction_bytes().align_to::<u16>() };
            if prefix.is_empty() && suffix.is_empty() {
                return insn::decode_all(words).map(Arc::new);
            }
        }
        let words: Vec<_> = self.instructions().collect();
        insn::decode_all(&words).map(Arc::new)
    }

    /// Byte offset of code-unit `pc` inside the original dex (for payload refs).
    pub fn is_wide_pair(&self, pc: usize) -> bool {
        pc + 1 < self.instruction_count()
    }
}

pub(super) fn parse_code_item(
    data: &[u8],
    off: usize,
    code_units: &mut usize,
    source: Option<&DexBytes>,
) -> Result<Option<CodeItem>, DexError> {
    let c = &mut Cursor::new(data);
    c.seek(off)?;
    let registers_size = c.u16()?;
    let ins_size = c.u16()?;
    let outs_size = c.u16()?;
    if ins_size > registers_size {
        return Err(DexError::new(off, "method input registers exceed frame"));
    }
    let tries_size = c.u16()?;
    let _debug_info_off = c.u32()?;
    let insns_size = c.u32()? as usize;
    *code_units = code_units.saturating_add(insns_size);
    if insns_size > 65_536 || *code_units > 2_097_152 {
        return Err(DexError::new(
            off,
            "DEX instruction allocation limit exceeded",
        ));
    }
    let insns_offset = u32::try_from(c.pos)
        .map_err(|_| DexError::new(off, "DEX instruction offset exceeds u32"))?;
    c.bytes(insns_size * 2)?;
    // align to 4 bytes for the try list
    if (tries_size > 0) && (insns_size % 2 == 1) {
        c.u16()?; // padding
    }
    let mut tries = Vec::new();
    // handler_off values are relative to the start of the
    // encoded_catch_handler_list, which begins right after the tries array
    // (each try item is 8 bytes: start_addr u32, insn_count u16, handler_off u16).
    let tries_start = c.pos;
    for _ in 0..tries_size {
        let start_addr = c.u32()?;
        let insn_count = c.u16()?;
        let handler_off = c.u16()? as usize;
        // handler list starts at handler_off relative to the encoded_catch_handler_list
        let list_pos = tries_start + tries_size as usize * 8 + handler_off;
        let saved = c.pos;
        c.seek(list_pos)?;
        let n = c.sleb128()?;
        let mut handlers = Vec::new();
        let mut catch_all = None;
        if n > 0 {
            for _ in 0..n {
                let type_idx = c.uleb128()?;
                let addr = c.uleb128()?;
                if source.is_some() {
                    handlers.push((type_idx, addr));
                }
            }
        } else {
            for _ in 0..-n {
                let type_idx = c.uleb128()?;
                let addr = c.uleb128()?;
                if source.is_some() {
                    handlers.push((type_idx, addr));
                }
            }
            catch_all = Some(c.uleb128()?);
        }
        c.seek(saved)?;
        if source.is_some() {
            tries.push(TryItem {
                start_addr,
                insn_count,
                handlers,
                catch_all,
            });
        }
    }
    Ok(source.map(|source| CodeItem {
        registers_size,
        ins_size,
        outs_size,
        source: source.clone(),
        insns_offset,
        insns_count: insns_size as u32,
        tries: (!tries.is_empty()).then(|| tries.into()),
    }))
}
