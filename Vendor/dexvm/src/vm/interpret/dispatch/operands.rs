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
        fn write<T: Copy, U>(
            dst: &mut [U],
            src: &[T],
            convert: impl Fn(T) -> U,
        ) -> Result<(), JvmError> {
            let out = dst
                .get_mut(..src.len())
                .ok_or_else(|| JvmError::Fatal("fill-array too long".into()))?;
            for (slot, &value) in out.iter_mut().zip(src) {
                *slot = convert(value);
            }
            Ok(())
        }

        let Some(Native::Array(array)) = &mut self.arena.objects[obj as usize].native else {
            return Err(JvmError::Fatal("fill-array on non-array".into()));
        };
        // Payloads encode widths, not types. Preserve the bits of floating-point elements.
        match (array, data) {
            (ArrayData::Byte(dst), FillArray::Byte(src)) => write(dst, src, |v| v as i8),
            (ArrayData::Bool(dst), FillArray::Byte(src)) => write(dst, src, |v| v != 0),
            (ArrayData::Short(dst), FillArray::Short(src) | FillArray::Char(src)) => {
                write(dst, src, |v| v as i16)
            }
            (ArrayData::Char(dst), FillArray::Short(src) | FillArray::Char(src)) => {
                write(dst, src, |v| v)
            }
            (ArrayData::Int(dst), FillArray::Int(src)) => write(dst, src, |v| v as i32),
            (ArrayData::Float(dst), FillArray::Int(src)) => write(dst, src, f32::from_bits),
            (ArrayData::Long(dst), FillArray::Wide(src)) => write(dst, src, |v| v as i64),
            (ArrayData::Double(dst), FillArray::Wide(src)) => write(dst, src, f64::from_bits),
            _ => Err(JvmError::Fatal("fill-array element width mismatch".into())),
        }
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

#[test]
fn array_payload_preserves_float_bits_and_checks_size_before_writing() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let id = vm
        .arena
        .alloc(0, vec![], Some(Native::Array(ArrayData::Float(vec![0.0]))));
    vm.fill_array(id, &FillArray::Int(vec![1.5_f32.to_bits()]))
        .unwrap();
    assert!(vm.fill_array(id, &FillArray::Int(vec![0, 0])).is_err());
    let Some(Native::Array(data)) = &vm.arena.objects[id as usize].native else {
        panic!()
    };
    assert_eq!(data.get(0), JValue::Float(1.5));
}
