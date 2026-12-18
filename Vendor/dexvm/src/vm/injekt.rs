use super::*;

impl Vm {
    /// Concrete type of an injekt `FullTypeReference` subclass, derived from
    /// bytecode: the subclass is `new`-ed, passed through `getType()` into
    /// `InjektFactory.getInstance(...)`, whose result is `check-cast` to the
    /// concrete type. Used when the dex carries no generic `Signature`
    /// annotation (obfuscated/minified APKs).
    pub fn injekt_type_of(&mut self, subclass_desc: u32) -> Option<u32> {
        if self.injekt_scanned_classes != self.classes.len() {
            self.scan_injekt_types();
        }
        self.injekt_type_by_subclass.get(&subclass_desc).copied()
    }

    fn scan_injekt_types(&mut self) {
        self.injekt_scanned_classes = self.classes.len();
        use crate::dex::insn::Insn;
        // Phase 1 (immutable): collect (subclass desc, type desc) pairs.
        let mut pairs: Vec<(String, String)> = Vec::new();
        let get_type_cls = "Luy/kohesive/injekt/api/FullTypeReference;";
        let factory_cls = "Luy/kohesive/injekt/api/InjektFactory;";
        for class in 0..self.classes.len() as u32 {
            for m in &self.classes[class as usize].methods {
                let Some(code) = &m.code else {
                    continue;
                };
                let Ok(decoded) = code.decoded() else {
                    continue;
                };
                let dex = self.dex_at(m.dex_idx);
                // register -> dex type id of the last `new-instance`.
                let mut last_new: Vec<Option<u32>> = vec![None; code.registers_size as usize];
                // register -> subclass descriptor of the last getType result.
                let mut type_reg: Vec<Option<String>> = vec![None; code.registers_size as usize];
                // set by getType; the next move-result carries its value.
                let mut pending_get_type: Option<String> = None;
                // set by getInstance; the next move-result carries its value.
                let mut want_result: Option<String> = None;
                // (result reg, subclass) awaiting the immediate check-cast.
                let mut pending_inst: Option<(u8, String)> = None;
                for insn in decoded.insns.iter() {
                    match insn {
                        Insn::NewInstance(reg, type_idx) => {
                            if let Some(slot) = last_new.get_mut(*reg as usize) {
                                *slot = Some(*type_idx);
                            }
                        }
                        Insn::MoveResult(reg) | Insn::MoveResultWide(reg) => {
                            if let Some(sub) = pending_get_type.take() {
                                if let Some(slot) = type_reg.get_mut(*reg as usize) {
                                    *slot = Some(sub);
                                }
                            }
                            if let Some(sub) = want_result.take() {
                                pending_inst = Some((*reg, sub));
                            }
                            if let Some(slot) = last_new.get_mut(*reg as usize) {
                                *slot = None;
                            }
                        }
                        Insn::Invoke(_, method_idx, args) => {
                            let Some(mref) = dex.methods.get(*method_idx as usize) else {
                                continue;
                            };
                            let name = dex
                                .strings
                                .get(mref.name as usize)
                                .map(|s| s.as_ref())
                                .unwrap_or("");
                            let owner = dex
                                .strings
                                .get(dex.types.get(mref.class as usize).copied().unwrap_or(0)
                                    as usize)
                                .map(|s| s.as_ref())
                                .unwrap_or("");
                            match name {
                                "getType" if owner == get_type_cls => {
                                    let recv = args.reg_at(0) as usize;
                                    if let Some(Some(sid)) = last_new.get(recv) {
                                        pending_get_type =
                                            Some(dex.type_descriptor(*sid).to_string());
                                    }
                                }
                                "getInstance" if owner == factory_cls => {
                                    let targ = args.reg_at(1) as usize;
                                    if let Some(Some(sub)) = type_reg.get(targ) {
                                        want_result = Some(sub.clone());
                                    }
                                }
                                _ => {}
                            }
                        }
                        Insn::CheckCast(reg, type_idx) => {
                            if let Some((r, sub)) = pending_inst.take() {
                                if r == *reg {
                                    let t = dex.type_descriptor(*type_idx);
                                    pairs.push((sub, t.to_string()));
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        // Phase 2 (mutable): intern and record.
        for (sub, t) in pairs {
            let sub_id = self.intern(&sub);
            let t_id = self.intern(&t);
            self.injekt_type_by_subclass.insert(sub_id, t_id);
        }
    }
}
