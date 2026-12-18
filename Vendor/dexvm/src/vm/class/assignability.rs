use crate::vm::*;

impl Vm {
    // ---- assignability ----

    pub fn is_assignable(&mut self, obj_class: u32, target: u32) -> Result<bool, JvmError> {
        self.is_assignable_inner(obj_class, target, 0)
    }

    fn is_assignable_inner(
        &mut self,
        obj_class: u32,
        target: u32,
        depth: usize,
    ) -> Result<bool, JvmError> {
        if obj_class == target {
            return Ok(true);
        }
        if depth > 64 {
            return Err(JvmError::Resolution(format!(
                "type graph cycle or too deep in assignability check (class {obj_class} -> {target})"
            )));
        }
        let source = self.str_of(self.classes[obj_class as usize].descriptor);
        let destination = self.str_of(self.classes[target as usize].descriptor);
        // A reference interface has no superclass, but is assignable to Object.
        // Array covariance reaches the same check for reference component types.
        if destination == "Ljava/lang/Object;"
            && (source.starts_with('L') || source.starts_with('['))
        {
            return Ok(true);
        }
        if let Some(target_component) = destination.strip_prefix('[') {
            let Some(source_component) = source.strip_prefix('[') else {
                return Ok(false);
            };
            if source_component.len() == 1 || target_component.len() == 1 {
                return Ok(source_component == target_component);
            }
            let source_component = source_component.to_owned();
            let target_component = target_component.to_owned();
            let source_class = self.ensure_class_by_desc(&source_component)?;
            let target_class = self.ensure_class_by_desc(&target_component)?;
            return self.is_assignable_inner(source_class, target_class, depth + 1);
        }

        let mut c = Some(obj_class);
        let mut level = 0usize;
        while let Some(cc) = c {
            if cc == target {
                return Ok(true);
            }
            if level > 64 {
                return Err(JvmError::Resolution("class hierarchy too deep".into()));
            }
            level += 1;
            let cl = &self.classes[cc as usize];
            let interfaces = cl.interfaces.clone();
            let superclass = cl.superclass;
            let mut match_interface = false;
            for &i in &interfaces {
                if i == target {
                    match_interface = true;
                    break;
                }
                if self.is_assignable_inner(i, target, depth + 1)? {
                    match_interface = true;
                    break;
                }
            }
            if match_interface {
                return Ok(true);
            }
            c = superclass;
        }
        Ok(false)
    }
}
