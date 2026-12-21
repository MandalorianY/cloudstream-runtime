//! Reads actual DEX metadata; no provider-specific field names.
use dexvm::dex::insn::Insn;
use dexvm::dex::read::{Cursor, DexError};
use dexvm::dex::{Annotation, ClassData, DexFile, EncodedValue};
use std::collections::HashMap;
#[derive(Default)]
pub struct Metadata {
    pub fields: HashMap<u32, Vec<Annotation>>,
    pub methods: HashMap<u32, Vec<Annotation>>,
    pub parameters: HashMap<u32, Vec<Vec<Annotation>>>,
}
fn set(data: &[u8], offset: u32) -> Result<Vec<Annotation>, DexError> {
    if offset == 0 {
        return Ok(Vec::new());
    }
    let mut c = Cursor::new(data);
    c.seek(offset as usize)?;
    let count = c.u32()? as usize;
    if count > 4096 {
        return Err(DexError::new(c.pos, "annotation limit"));
    }
    let mut result = Vec::new();
    for _ in 0..count {
        let offset = c.u32()?;
        let mut a = Cursor::new(data);
        a.seek(offset as usize)?;
        let _visibility = a.u8()?;
        let type_idx = a.uleb128()?;
        let count = a.uleb128()? as usize;
        if count > 4096 {
            return Err(DexError::new(a.pos, "annotation element limit"));
        }
        let mut elements = Vec::new();
        for _ in 0..count {
            elements.push((a.uleb128()?, EncodedValue::decode(&mut a)?));
        }
        result.push(Annotation { type_idx, elements });
    }
    Ok(result)
}
pub fn metadata(dex: &DexFile, index: usize) -> Result<Metadata, DexError> {
    let mut c = Cursor::new(&dex.data);
    let base = c.u32_at(100)? as usize;
    let offset = c.u32_at(base + index * 32 + 20)?;
    let mut result = Metadata::default();
    if offset == 0 {
        return Ok(result);
    }
    c.seek(offset as usize)?;
    let _class = c.u32()?;
    let fields = c.u32()?;
    let methods = c.u32()?;
    let params = c.u32()?;
    if fields + methods + params > 100_000 {
        return Err(DexError::new(c.pos, "metadata limit"));
    }
    for _ in 0..fields {
        let index = c.u32()?;
        let offset = c.u32()?;
        result.fields.insert(index, set(&dex.data, offset)?);
    }
    for _ in 0..methods {
        let index = c.u32()?;
        let offset = c.u32()?;
        result.methods.insert(index, set(&dex.data, offset)?);
    }
    for _ in 0..params {
        let index = c.u32()?;
        let offset = c.u32()?;
        let mut p = Cursor::new(&dex.data);
        p.seek(offset as usize)?;
        let count = p.u32()?;
        if count > 256 {
            return Err(DexError::new(p.pos, "parameter limit"));
        }
        let mut sets = Vec::new();
        for _ in 0..count {
            sets.push(set(&dex.data, p.u32()?)?);
        }
        result.parameters.insert(index, sets);
    }
    Ok(result)
}
pub fn property(dex: &DexFile, annotations: &[Annotation]) -> Option<String> {
    for a in annotations {
        let desc = dex.type_descriptor(a.type_idx);
        if desc == "Lcom/fasterxml/jackson/annotation/JsonProperty;"
            || desc == "Lcom/google/gson/annotations/SerializedName;"
        {
            for (key, value) in &a.elements {
                if &dex.strings[*key as usize] == "value" {
                    if let EncodedValue::String(s) = value {
                        return Some(dex.strings[*s as usize].to_string());
                    }
                }
            }
        }
    }
    None
}
pub fn input_aliases(dex: &DexFile, annotations: &[Annotation]) -> Vec<String> {
    let mut names = Vec::new();
    for a in annotations {
        if dex.type_descriptor(a.type_idx) != "Lcom/fasterxml/jackson/annotation/JsonAlias;" {
            continue;
        }
        for (key, value) in &a.elements {
            if &dex.strings[*key as usize] != "value" {
                continue;
            }
            if let EncodedValue::Array(items) = value {
                for item in items {
                    if let EncodedValue::String(index) = item {
                        names.push(dex.strings[*index as usize].to_string());
                    }
                }
            }
        }
    }
    names
}

/// Kotlin can place a JSON property name on the getter alone (`@get:JsonProperty`).
/// Bind only accessors that return a backing field directly.
pub fn getter_properties(
    data: &ClassData,
    metadata: &Metadata,
) -> Result<HashMap<u32, u32>, DexError> {
    let mut properties = HashMap::new();
    for getter in data.direct_methods.iter().chain(&data.virtual_methods) {
        if !metadata.methods.contains_key(&getter.method_idx) {
            continue;
        }
        let Some(code) = &getter.code else { continue };
        if code.ins_size != 1 || getter.access_flags & 0x0008 != 0 {
            continue;
        }
        let decoded = code.decoded()?;
        let [read, ret] = decoded.insns.as_ref() else {
            continue;
        };
        let &(Insn::IGet(value, receiver, field)
        | Insn::IGetWide(value, receiver, field)
        | Insn::IGetObj(value, receiver, field)) = read
        else {
            continue;
        };
        if Some(u16::from(receiver)) == code.registers_size.checked_sub(1)
            && matches!(ret, Insn::Return(reg) | Insn::ReturnWide(reg) if *reg == value)
        {
            properties.insert(field, getter.method_idx);
        }
    }
    Ok(properties)
}
pub fn signature(dex: &DexFile, annotations: &[Annotation]) -> Option<String> {
    for a in annotations {
        if dex.type_descriptor(a.type_idx) == "Ldalvik/annotation/Signature;" {
            for (_, value) in &a.elements {
                if let EncodedValue::Array(items) = value {
                    return Some(
                        items
                            .iter()
                            .filter_map(|v| {
                                if let EncodedValue::String(s) = v {
                                    Some(&dex.strings[*s as usize])
                                } else {
                                    None
                                }
                            })
                            .collect(),
                    );
                }
            }
        }
    }
    None
}
