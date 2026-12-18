use super::code::parse_code_item;
use super::*;

#[derive(Debug, Clone)]
pub struct EncodedField {
    pub field_idx: u32,
    pub access_flags: u32,
}

#[derive(Debug, Clone)]
pub struct EncodedMethod {
    pub method_idx: u32,
    pub access_flags: u32,
    pub code: Option<Arc<CodeItem>>,
}

#[derive(Debug, Clone, Default)]
pub struct ClassData {
    pub static_fields: Vec<EncodedField>,
    pub instance_fields: Vec<EncodedField>,
    pub direct_methods: Vec<EncodedMethod>,
    pub virtual_methods: Vec<EncodedMethod>,
}

#[derive(Debug, Clone)]
pub struct ClassDef {
    pub class_idx: u32,
    pub access_flags: u32,
    /// u32::MAX when the class has no superclass (java.lang.Object).
    pub superclass_idx: u32,
    pub(super) interfaces_off: u32,
    pub source_file_idx: u32,
    pub(super) class_data_offset: u32,
    pub(super) static_values_off: u32,
    pub annotations_off: usize,
}

impl DexFile {
    pub fn class_data(&self, class: &ClassDef) -> Result<Option<ClassData>, DexError> {
        if class.class_data_offset == 0 {
            return Ok(None);
        }
        parse_class_data(
            &self.data,
            class.class_data_offset as usize,
            &mut 0,
            &mut 0,
            Some(&self.data),
        )
        .map(Some)
    }

    pub fn loaded_class_data(&self, index: usize) -> Result<Option<Arc<ClassData>>, DexError> {
        let class = &self.classes[index];
        if class.class_data_offset == 0 {
            return Ok(None);
        }
        let slot = &self.loaded_classes[index];
        if let Some(data) = slot.get() {
            return Ok(Some(data.clone()));
        }
        let data = self.class_data(class)?;
        Ok(data.map(|data| slot.get_or_init(|| Arc::new(data)).clone()))
    }

    pub fn interfaces(&self, class: &ClassDef) -> Result<Vec<u32>, DexError> {
        Ok(type_list(&self.data, class.interfaces_off as usize)?.collect())
    }

    pub fn static_values(&self, class: &ClassDef) -> Result<Vec<EncodedValue>, DexError> {
        class_static_values(&self.data, class.static_values_off as usize)
    }
}

// Keep cold class metadata inside the validated DEX. Only a loaded class needs owned values.
pub(super) fn type_list(
    data: &[u8],
    offset: usize,
) -> Result<impl Iterator<Item = u32> + '_, DexError> {
    let mut c = Cursor::new(data);
    let list = if offset == 0 {
        &data[..0]
    } else {
        c.seek(offset)?;
        let count = c.u32()? as usize;
        c.check_count(count, 2)?;
        c.bytes(count * 2)?
    };
    Ok(list
        .chunks_exact(2)
        .map(|pair| u32::from(u16::from_le_bytes([pair[0], pair[1]]))))
}

pub(super) fn class_static_values(
    data: &[u8],
    offset: usize,
) -> Result<Vec<EncodedValue>, DexError> {
    if offset == 0 {
        return Ok(Vec::new());
    }
    let mut cursor = Cursor::new(data);
    cursor.seek(offset)?;
    let count = cursor.uleb128()? as usize;
    cursor.check_count(count, 1)?;
    (0..count)
        .map(|_| EncodedValue::decode(&mut cursor))
        .collect()
}

/// Parses the class annotations of the class whose `annotations_off`
/// (class_def field) points at an `annotations_directory_item` and returns
/// the runtime generic signature string from any
/// `Ldalvik/annotation/Signature;` class annotation (value = array of
/// strings).
pub(super) fn parse_class_data(
    data: &[u8],
    off: usize,
    code_units: &mut usize,
    members: &mut usize,
    source: Option<&DexBytes>,
) -> Result<ClassData, DexError> {
    let c = &mut Cursor::new(data);
    c.seek(off)?;
    let static_fields_size = c.uleb128()? as usize;
    let instance_fields_size = c.uleb128()? as usize;
    let direct_methods_size = c.uleb128()? as usize;
    let virtual_methods_size = c.uleb128()? as usize;

    *members = members.saturating_add(
        static_fields_size + instance_fields_size + direct_methods_size + virtual_methods_size,
    );
    if *members > 1_048_576 {
        return Err(DexError::new(off, "DEX cumulative member limit exceeded"));
    }
    c.check_count(static_fields_size, 2)?;
    let mut static_fields = Vec::with_capacity(source.map_or(0, |_| static_fields_size));
    let mut idx = 0u32;
    for _ in 0..static_fields_size {
        idx += c.uleb128()?;
        let access_flags = c.uleb128()?;
        if source.is_some() {
            static_fields.push(EncodedField {
                field_idx: idx,
                access_flags,
            });
        }
    }
    c.check_count(instance_fields_size, 2)?;
    let mut instance_fields = Vec::with_capacity(source.map_or(0, |_| instance_fields_size));
    let mut idx = 0u32;
    for _ in 0..instance_fields_size {
        idx += c.uleb128()?;
        let access_flags = c.uleb128()?;
        if source.is_some() {
            instance_fields.push(EncodedField {
                field_idx: idx,
                access_flags,
            });
        }
    }
    c.check_count(direct_methods_size, 3)?;
    let mut direct_methods = Vec::with_capacity(source.map_or(0, |_| direct_methods_size));
    let mut idx = 0u32;
    for _ in 0..direct_methods_size {
        idx += c.uleb128()?;
        let access_flags = c.uleb128()?;
        let code_off = c.uleb128()?;
        let code = if code_off == 0 {
            None
        } else {
            parse_code_item(data, code_off as usize, code_units, source)?.map(Arc::new)
        };
        if source.is_some() {
            direct_methods.push(EncodedMethod {
                method_idx: idx,
                access_flags,
                code,
            });
        }
    }
    c.check_count(virtual_methods_size, 3)?;
    let mut virtual_methods = Vec::with_capacity(source.map_or(0, |_| virtual_methods_size));
    let mut idx = 0u32;
    for _ in 0..virtual_methods_size {
        idx += c.uleb128()?;
        let access_flags = c.uleb128()?;
        let code_off = c.uleb128()?;
        let code = if code_off == 0 {
            None
        } else {
            parse_code_item(data, code_off as usize, code_units, source)?.map(Arc::new)
        };
        if source.is_some() {
            virtual_methods.push(EncodedMethod {
                method_idx: idx,
                access_flags,
                code,
            });
        }
    }
    Ok(ClassData {
        static_fields,
        instance_fields,
        direct_methods,
        virtual_methods,
    })
}
