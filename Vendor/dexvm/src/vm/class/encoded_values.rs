use crate::vm::*;

impl Vm {
    // ---- encoded values ----

    pub(in crate::vm) fn enc_to_value(
        &mut self,
        ev: &EncodedValue,
        dex_idx: u32,
        _ty: u32,
    ) -> Result<JValue, JvmError> {
        Ok(match ev {
            EncodedValue::Byte(v) => JValue::Int(i32::from(*v)),
            EncodedValue::Short(v) => JValue::Int(i32::from(*v)),
            EncodedValue::Char(v) => JValue::Int(i32::from(*v)),
            EncodedValue::Int(v) => JValue::Int(*v),
            EncodedValue::Long(v) => JValue::Long(*v),
            EncodedValue::Float(v) => JValue::Float(*v),
            EncodedValue::Double(v) => JValue::Double(*v),
            EncodedValue::Bool(v) => JValue::Int(i32::from(*v)),
            EncodedValue::Null => JValue::Null,
            EncodedValue::String(s) => self.dex_string(dex_idx, *s)?,
            EncodedValue::Type(t) => {
                let c = self.ensure_class_by_type(dex_idx, *t)?;
                self.class_obj(c)?
            }
            _ => JValue::Null,
        })
    }
}
