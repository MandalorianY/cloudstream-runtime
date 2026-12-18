use super::*;

impl Vm {
    pub(super) fn object_field_value(
        &mut self,
        ty: u32,
        value: JValue,
    ) -> Result<JValue, JvmError> {
        if value.is_null_ref() {
            return Ok(JValue::Null);
        }
        use crate::vm::native::box_value;
        Ok(match (self.str_of(ty), value) {
            ("Ljava/lang/Integer;", JValue::Int(i)) => box_value(self, i)?,
            ("Ljava/lang/Long;", JValue::Long(l)) => box_value(self, l)?,
            ("Ljava/lang/Float;", JValue::Float(f)) => box_value(self, f)?,
            ("Ljava/lang/Double;", JValue::Float(f)) => box_value(self, f64::from(f))?,
            ("Ljava/lang/Boolean;", JValue::Int(i)) => box_value(self, i != 0)?,
            ("Ljava/lang/Character;", JValue::Int(i)) => box_value(self, i as u16)?,
            ("Ljava/lang/Byte;", JValue::Int(i)) => box_value(self, i as i8)?,
            ("Ljava/lang/Short;", JValue::Int(i)) => box_value(self, i as i16)?,
            _ => value,
        })
    }

    pub(super) fn fill_array(&mut self, obj: u32, data: &FillArray) -> Result<(), JvmError> {
        let values: Vec<JValue> = match data {
            FillArray::Byte(raw) => raw
                .iter()
                .map(|x| JValue::Int(i32::from(*x as i8)))
                .collect(),
            FillArray::Short(v) => v.iter().map(|x| JValue::Int(i32::from(*x))).collect(),
            FillArray::Char(v) => v.iter().map(|x| JValue::Int(i32::from(*x))).collect(),
            FillArray::Int(v) => v.iter().map(|x| JValue::Int(*x as i32)).collect(),
            FillArray::Wide(v) => v.iter().map(|x| JValue::Long(*x as i64)).collect(),
        };
        let len = match &self.arena.objects[obj as usize].native {
            Some(Native::Array(a)) => a.len(),
            _ => return Err(JvmError::Fatal("fill-array on non-array".into())),
        };
        if values.len() > len {
            return Err(JvmError::Fatal("fill-array too long".into()));
        }
        for (i, v) in values.iter().enumerate() {
            if let Some(Native::Array(a)) = self.arena.objects[obj as usize].native.as_mut() {
                a.set(i, *v);
            }
        }
        Ok(())
    }

    pub(super) fn array_slot(
        &mut self,
        f: &Frame,
        array: u8,
        index: u8,
    ) -> Result<(usize, usize), JValue> {
        let JValue::Obj(id) = f.regs[array as usize] else {
            return Err(JValue::Obj(self.err_npe()));
        };
        let idx = f.regs[index as usize].as_int();
        let Some(Native::Array(data)) = &self.arena.objects[id as usize].native else {
            return Err(JValue::Obj(self.err_npe()));
        };
        let len = data.len();
        if idx < 0 || idx as usize >= len {
            return Err(JValue::Obj(self.err_aioobe(idx, len as i32)));
        }
        Ok((id as usize, idx as usize))
    }

    pub(super) fn array_get(&mut self, f: &Frame, array: u8, index: u8) -> Result<JValue, JValue> {
        let (id, idx) = self.array_slot(f, array, index)?;
        match &self.arena.objects[id].native {
            Some(Native::Array(data)) => Ok(data.get(idx)),
            _ => Err(JValue::Obj(self.err_npe())),
        }
    }

    pub(super) fn array_put(
        &mut self,
        f: &Frame,
        src: u8,
        array: u8,
        index: u8,
    ) -> Result<(), JValue> {
        let (id, idx) = self.array_slot(f, array, index)?;
        let mut value = f.regs[src as usize];
        if let Some(Native::Array(data)) = self.arena.objects[id].native.as_mut() {
            if matches!(data, ArrayData::Obj(_)) && value.is_null_ref() {
                value = JValue::Null;
            }
            data.set(idx, value);
        }
        Ok(())
    }
}
