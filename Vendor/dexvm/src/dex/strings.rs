//! Raw UTF-8 strings borrow from the validated DEX. Modified UTF-8 entries
//! that require UTF-16 conversion own just their decoded text.
use super::{
    read::{decode_mutf8, Cursor, DexError},
    DexBytes,
};
use std::{
    collections::HashMap,
    ops::{Index, Range},
};

#[derive(Debug, Clone)]
pub struct StringPool {
    data: DexBytes,
    ranges: Vec<Range<u32>>,
    decoded: HashMap<usize, Box<str>>,
}

impl StringPool {
    pub(super) fn read(data: &DexBytes, table: usize, count: usize) -> Result<Self, DexError> {
        let c = Cursor::new(data);
        let mut ranges = Vec::with_capacity(count);
        let mut decoded = HashMap::new();
        let mut total = 0usize;
        for index in 0..count {
            let offset = c.u32_at(table + index * 4)? as usize;
            let mut item = Cursor::new(data);
            item.seek(offset)?;
            item.uleb128()?;
            let start = item.pos;
            let len = data[start..]
                .iter()
                .position(|byte| *byte == 0)
                .ok_or_else(|| DexError::new(offset, "unterminated string"))?;
            total += len;
            if total > 32 * 1024 * 1024 {
                return Err(DexError::new(offset, "DEX decoded string limit exceeded"));
            }
            let end = start + len;
            let raw = &data[start..end];
            // A guest DEX encodes supplementary characters as UTF-16 surrogate pairs.
            if std::str::from_utf8(raw).is_err()
                || (!matches!(data, DexBytes::Static(_)) && raw.iter().any(|&byte| byte >= 0xf0))
            {
                decoded.insert(index, decode_mutf8(raw)?.into_boxed_str());
            }
            ranges.push(start as u32..end as u32);
        }
        Ok(Self {
            data: data.clone(),
            ranges,
            decoded,
        })
    }

    pub fn len(&self) -> usize {
        self.ranges.len()
    }
    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    pub fn get(&self, index: usize) -> Option<&str> {
        let range = self.ranges.get(index)?;
        if let Some(text) = self.decoded.get(&index) {
            return Some(text);
        }
        std::str::from_utf8(&self.data[range.start as usize..range.end as usize]).ok()
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &str> {
        (0..self.len()).map(|index| &self[index])
    }

    pub fn replace(&mut self, index: usize, text: Box<str>) {
        assert!(index < self.len());
        self.decoded.insert(index, text);
    }

    pub fn push(&mut self, text: Box<str>) {
        self.decoded.insert(self.len(), text);
        self.ranges.push(0..0);
    }
}

impl Index<usize> for StringPool {
    type Output = str;
    fn index(&self, index: usize) -> &str {
        self.get(index).expect("DEX string index")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn only_modified_utf8_needs_owned_text() {
        let bytes = b"\x08\0\0\0\x0c\0\0\0\x02hi\0\x01\xc0\x80\0";
        let data = DexBytes::Owned(Arc::new(bytes.to_vec()));
        let strings = StringPool::read(&data, 0, 2).unwrap();
        assert_eq!(&strings[0], "hi");
        assert_eq!(strings[0].as_ptr(), data[9..].as_ptr());
        assert_eq!(&strings[1], "\0");
        assert_eq!(strings.get(2), None);
        let invalid = DexBytes::Owned(Arc::new(b"\x04\0\0\0\x01\xf0\x9f\x8c\x90\0".to_vec()));
        assert!(StringPool::read(&invalid, 0, 1).is_err());
    }
}
