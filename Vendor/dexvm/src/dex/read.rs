//! Low-level readers for the DEX binary format.

use std::fmt;

#[derive(Debug, Clone)]
pub struct DexError {
    pub msg: String,
    pub off: usize,
}

impl DexError {
    pub fn new(off: usize, msg: impl Into<String>) -> Self {
        DexError {
            msg: msg.into(),
            off,
        }
    }
}

impl fmt::Display for DexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "dex error at 0x{:x}: {}", self.off, self.msg)
    }
}

impl std::error::Error for DexError {}

/// Bounds-checked cursor over the raw DEX bytes.
pub struct Cursor<'a> {
    pub data: &'a [u8],
    pub pos: usize,
}

impl<'a> Cursor<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Cursor { data, pos: 0 }
    }

    pub fn at(&self, pos: usize) -> DexError {
        DexError::new(pos, "out of bounds read")
    }

    pub fn seek(&mut self, pos: usize) -> Result<(), DexError> {
        if pos > self.data.len() {
            return Err(self.at(pos));
        }
        self.pos = pos;
        Ok(())
    }

    pub fn u8(&mut self) -> Result<u8, DexError> {
        if self.pos >= self.data.len() {
            return Err(self.at(self.pos));
        }
        let v = self.data[self.pos];
        self.pos += 1;
        Ok(v)
    }

    pub fn u16(&mut self) -> Result<u16, DexError> {
        if self.pos + 2 > self.data.len() {
            return Err(self.at(self.pos));
        }
        let v = u16::from_le_bytes([self.data[self.pos], self.data[self.pos + 1]]);
        self.pos += 2;
        Ok(v)
    }

    pub fn u32(&mut self) -> Result<u32, DexError> {
        if self.pos + 4 > self.data.len() {
            return Err(self.at(self.pos));
        }
        let v = u32::from_le_bytes([
            self.data[self.pos],
            self.data[self.pos + 1],
            self.data[self.pos + 2],
            self.data[self.pos + 3],
        ]);
        self.pos += 4;
        Ok(v)
    }

    pub fn i32(&mut self) -> Result<i32, DexError> {
        Ok(self.u32()? as i32)
    }

    pub fn bytes(&mut self, n: usize) -> Result<&'a [u8], DexError> {
        if self.pos + n > self.data.len() {
            return Err(self.at(self.pos));
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    pub fn byte_at(&self, pos: usize) -> Result<u8, DexError> {
        self.data
            .get(pos)
            .copied()
            .ok_or_else(|| DexError::new(pos, "out of bounds read"))
    }

    pub fn u16_at(&self, pos: usize) -> Result<u16, DexError> {
        let d = self
            .data
            .get(pos..pos + 2)
            .ok_or_else(|| DexError::new(pos, "out of bounds read"))?;
        Ok(u16::from_le_bytes([d[0], d[1]]))
    }

    pub fn u32_at(&self, pos: usize) -> Result<u32, DexError> {
        let d = self
            .data
            .get(pos..pos + 4)
            .ok_or_else(|| DexError::new(pos, "out of bounds read"))?;
        Ok(u32::from_le_bytes([d[0], d[1], d[2], d[3]]))
    }

    pub fn slice_at(&self, pos: usize, n: usize) -> Result<&'a [u8], DexError> {
        self.data
            .get(pos..pos + n)
            .ok_or_else(|| DexError::new(pos, "out of bounds read"))
    }

    pub fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    /// Reject allocation counts before reserving any memory.
    pub fn check_count(&self, count: usize, minimum_width: usize) -> Result<(), DexError> {
        if count > 1_048_576
            || count
                .checked_mul(minimum_width)
                .is_none_or(|bytes| bytes > self.remaining())
        {
            return Err(DexError::new(
                self.pos,
                "DEX collection count exceeds input or allocation limit",
            ));
        }
        Ok(())
    }

    /// Unsigned LEB128.
    pub fn uleb128(&mut self) -> Result<u32, DexError> {
        let mut result: u32 = 0;
        let mut shift = 0;
        loop {
            let b = self.u8()?;
            result |= u32::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                break;
            }
            shift += 7;
            if shift >= 35 {
                return Err(DexError::new(self.pos - 1, "uleb128 overflow"));
            }
        }
        Ok(result)
    }

    /// Signed LEB128.
    pub fn sleb128(&mut self) -> Result<i32, DexError> {
        let mut result: i32 = 0;
        let mut shift = 0;
        loop {
            let b = self.u8()?;
            result |= i32::from(b & 0x7f) << shift;
            shift += 7;
            if b & 0x80 == 0 {
                if shift < 32 && b & 0x40 != 0 {
                    result |= -1i32 << shift;
                }
                break;
            }
            if shift >= 35 {
                return Err(DexError::new(self.pos - 1, "sleb128 overflow"));
            }
        }
        Ok(result)
    }
}

/// Decode DEX modified UTF-8, including NUL and UTF-16 surrogate pairs.
pub fn decode_mutf8(bytes: &[u8]) -> Result<String, DexError> {
    let mut units = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() && bytes[i] != 0 {
        let first = bytes[i];
        let count = match first {
            0x01..=0x7f => 1,
            0xc0..=0xdf => 2,
            0xe0..=0xef => 3,
            _ => return Err(DexError::new(i, "invalid modified UTF-8")),
        };
        if i + count > bytes.len() {
            return Err(DexError::new(i, "truncated modified UTF-8"));
        }
        let mut unit = u16::from(first & [0, 0x7f, 0x1f, 0x0f][count]);
        for byte in &bytes[i + 1..i + count] {
            if byte & 0xc0 != 0x80 {
                return Err(DexError::new(i, "invalid modified UTF-8 continuation"));
            }
            unit = (unit << 6) | u16::from(byte & 0x3f);
        }
        if (count == 2 && unit < 0x80 && unit != 0) || (count == 3 && unit < 0x800) {
            return Err(DexError::new(i, "overlong modified UTF-8"));
        }
        units.push(unit);
        i += count;
    }
    Ok(String::from_utf16_lossy(&units))
}

#[cfg(test)]
mod string_tests {
    use super::*;
    #[test]
    fn dex_surrogate_pairs_and_null_are_decoded() {
        assert_eq!(
            decode_mutf8(b"a\xc0\x80\xed\xa0\xbc\xed\xbc\x90b\0").unwrap(),
            "a\0🌐b"
        );
        assert_eq!(decode_mutf8(b"\xed\xa0\x80x").unwrap(), "�x");
        assert!(decode_mutf8(b"\xed\xa0").is_err());
        assert!(decode_mutf8(b"\xe1xx").is_err());
    }
}
