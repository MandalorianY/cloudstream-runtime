use super::*;

impl Vm {
    /// Render interned method identities only when a diagnostic needs them.
    pub fn recent_methods(&self) -> Vec<String> {
        self.trace_ring
            .iter()
            .map(|&(descriptor, name, sig)| {
                format!(
                    "{}.{}{}",
                    crate::vm::value::dotted_name(self.str_of(descriptor)),
                    self.str_of(name),
                    self.str_of(sig)
                )
            })
            .collect()
    }

    /// Dotted class name for a class id, e.g. `a.b.Main`.
    pub fn class_desc_str(&self, class: u32) -> String {
        crate::vm::value::dotted_name(self.str_of(self.classes[class as usize].descriptor))
    }

    /// `Class.methodName(args)ret` for a class id + method slot.
    pub fn method_desc_str(&self, class: u32, slot: u32) -> String {
        let cls = &self.classes[class as usize];
        let m = &cls.methods[slot as usize];
        format!(
            "{}.{}{}",
            crate::vm::value::dotted_name(self.str_of(cls.descriptor)),
            self.str_of(m.name),
            self.str_of(m.sig)
        )
    }

    /// Runtime generic signature of a loaded class (from its dex
    /// `Ldalvik/annotation/Signature;` annotation), if any.
    pub fn generic_signature(&self, class: u32) -> Option<String> {
        let desc = self.str_of(self.classes[class as usize].descriptor);
        let (dex_idx, def_idx) = self.class_location(desc)?;
        let dex = self.dex_at(dex_idx);
        dex.generic_signature(&dex.classes[def_idx]).ok().flatten()
    }
}
