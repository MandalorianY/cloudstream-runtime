//! The fixed-width DEX indexes can be addressed directly in the immutable file.
//! Class loading materializes only the entries it uses.
use super::{DexBytes, FieldId, MethodId, ProtoId};

#[derive(Debug, Clone)]
pub struct IdTable<T> {
    data: DexBytes,
    offset: usize,
    count: usize,
    width: usize,
    decode: fn(&[u8], usize) -> T,
}

impl<T> IdTable<T> {
    fn new(
        data: &DexBytes,
        offset: usize,
        count: usize,
        width: usize,
        decode: fn(&[u8], usize) -> T,
    ) -> Self {
        Self {
            data: data.clone(),
            offset,
            count,
            width,
            decode,
        }
    }

    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn get(&self, index: usize) -> Option<T> {
        (index < self.count).then(|| (self.decode)(&self.data, self.offset + index * self.width))
    }

    pub fn at(&self, index: usize) -> T {
        self.get(index).expect("DEX table index")
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = T> + '_ {
        (0..self.count).map(|index| self.at(index))
    }
}

fn word(bytes: &[u8], pos: usize) -> u32 {
    u16::from_le_bytes([bytes[pos], bytes[pos + 1]]).into()
}

fn dword(bytes: &[u8], pos: usize) -> u32 {
    u32::from_le_bytes(bytes[pos..pos + 4].try_into().expect("validated DEX word"))
}

pub(super) fn fields(data: &DexBytes, offset: usize, count: usize) -> IdTable<FieldId> {
    IdTable::new(data, offset, count, 8, |b, p| FieldId {
        class: word(b, p),
        ty: word(b, p + 2),
        name: dword(b, p + 4),
    })
}

pub(super) fn methods(data: &DexBytes, offset: usize, count: usize) -> IdTable<MethodId> {
    IdTable::new(data, offset, count, 8, |b, p| MethodId {
        class: word(b, p),
        proto: word(b, p + 2),
        name: dword(b, p + 4),
    })
}

pub(super) fn protos(data: &DexBytes, offset: usize, count: usize) -> IdTable<ProtoId> {
    IdTable::new(data, offset, count, 12, |b, p| {
        let parameters = dword(b, p + 8) as usize;
        let params = super::type_list(b, parameters)
            .expect("validated DEX parameter list")
            .collect();
        ProtoId {
            shorty: dword(b, p),
            return_type: dword(b, p + 4),
            params,
        }
    })
}
