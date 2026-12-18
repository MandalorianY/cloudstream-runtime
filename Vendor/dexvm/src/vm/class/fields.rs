use crate::vm::*;

impl Vm {
    // ---- field resolution ----

    pub fn field_ref(&mut self, dex_idx: u32, field_idx: u32) -> Result<FieldRef, JvmError> {
        if let Some(fr) = self.field_refs.get(&(dex_idx, field_idx)) {
            return Ok(*fr);
        }
        let f = self
            .dex_at(dex_idx)
            .fields
            .get(field_idx as usize)
            .ok_or_else(|| JvmError::Resolution(format!("bad field idx {field_idx}")))?;
        let f_name = self.dex_at(dex_idx).strings[f.name as usize].to_owned();
        let name = self.intern(&f_name);
        let ty_desc = self.dex_at(dex_idx).type_descriptor(f.ty).to_owned();
        let ty = self.intern(&ty_desc);
        let class_desc_s = self.dex_at(dex_idx).type_descriptor(f.class).to_owned();
        let class_desc = self.intern(&class_desc_s);
        let fr = FieldRef {
            name,
            ty,
            class_desc,
        };
        self.field_refs.insert((dex_idx, field_idx), fr);
        Ok(fr)
    }

    /// Instance field offset for `(name, ty)` on `class_id` or any superclass.
    pub fn field_offset(&self, class_id: u32, name: u32, ty: u32) -> Option<u32> {
        let mut c = Some(class_id);
        while let Some(cc) = c {
            if let Some(&off) = self.classes[cc as usize].field_offsets.get(&(name, ty)) {
                return Some(off);
            }
            c = self.classes[cc as usize].superclass;
        }
        None
    }

    /// Static field read (triggers `<clinit>`, materializes lazy shim fields).
    pub fn static_field_get(&mut self, fr: FieldRef) -> Result<JValue, JvmError> {
        let start = self.ensure_class_by_desc_id(fr.class_desc)?;
        let (owner, off) = self.static_field_owner(start, fr)?;
        self.ensure_class_initialized(owner)?;
        if let Some(lazy) = self.classes[owner as usize].statics_lazy[off as usize] {
            let v = lazy(self);
            self.classes[owner as usize].statics[off as usize] = v;
            self.classes[owner as usize].statics_lazy[off as usize] = None;
        }
        Ok(self.classes[owner as usize].statics[off as usize])
    }

    pub fn static_field_put(&mut self, fr: FieldRef, v: JValue) -> Result<(), JvmError> {
        let start = self.ensure_class_by_desc_id(fr.class_desc)?;
        let (owner, off) = self.static_field_owner(start, fr)?;
        self.ensure_class_initialized(owner)?;
        if self.classes[owner as usize].statics_lazy[off as usize].is_some() {
            self.classes[owner as usize].statics_lazy[off as usize] = None;
        }
        self.classes[owner as usize].statics[off as usize] = v;
        Ok(())
    }

    pub(in crate::vm) fn static_field_owner(
        &mut self,
        start: u32,
        fr: FieldRef,
    ) -> Result<(u32, u32), JvmError> {
        if let Some(&(owner, off)) = self.classes[start as usize]
            .static_fields
            .get(&(fr.name, fr.ty))
        {
            if owner == start {
                return Ok((owner, off));
            }
        }
        let mut pending = vec![start];
        let mut visited = std::collections::HashSet::new();
        while let Some(cc) = pending.pop() {
            if !visited.insert(cc) {
                continue;
            }
            let class = &self.classes[cc as usize];
            if let Some(&(owner, off)) = class.static_fields.get(&(fr.name, fr.ty)) {
                if owner == cc {
                    return Ok((owner, off));
                }
            }
            if let Some(parent) = class.superclass {
                pending.push(parent);
            }
            pending.extend(class.interfaces.iter().rev().copied());
        }
        Err(JvmError::Resolution(format!(
            "no static field {} {} in {}",
            self.str_of(fr.name),
            self.str_of(fr.ty),
            self.str_of(self.classes[start as usize].descriptor)
        )))
    }

    pub fn ensure_class_initialized(&mut self, class_id: u32) -> Result<(), JvmError> {
        let state = self.classes[class_id as usize].clinit_state;
        if state != 0 {
            return Ok(());
        }
        let clinit = self.classes[class_id as usize].clinit_slot(self.hot.clinit);
        match clinit {
            Some(slot) => {
                self.classes[class_id as usize].clinit_state = 1;
                match interpret::run(self, class_id, slot, Vec::new()) {
                    Ok(_) => {
                        self.classes[class_id as usize].clinit_state = 2;
                        Ok(())
                    }
                    Err(e) => {
                        self.classes[class_id as usize].clinit_state = 0;
                        Err(e)
                    }
                }
            }
            None => {
                self.classes[class_id as usize].clinit_state = 2;
                Ok(())
            }
        }
    }
}
