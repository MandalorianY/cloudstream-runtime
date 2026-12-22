//! Inspect guest code without invoking it. Register facts are confined to basic blocks.
use super::{Reference, ReferenceId, Scan};
use dexvm::{
    dex::{
        insn::{decode_for_audit, Args, Insn, InvokeKind},
        CodeItem, DexFile,
    },
    vm::class::ACC_STATIC,
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Site {
    method: Arc<str>,
    dex: u32,
    offset: u32,
}

impl Site {
    pub(super) fn json(&self) -> Value {
        json!({"method": self.method.as_ref(), "dex_index": self.dex, "code_unit": self.offset})
    }
}

#[derive(Default)]
pub(super) struct Sites {
    pub(super) count: usize,
    pub(super) callers: HashSet<Arc<str>>,
    pub(super) examples: Vec<Site>,
}

impl Sites {
    fn add(&mut self, site: Site) {
        self.count += 1;
        self.callers.insert(site.method.clone());
        if self.examples.len() < 3 {
            self.examples.push(site);
        }
    }
}

#[derive(Default)]
pub(super) struct Bytecode {
    pub(super) references: HashMap<ReferenceId, Sites>,
    pub(super) receivers: BTreeMap<(u32, u32, u32), Sites>,
    pub(super) unknown_receivers: usize,
    pub(super) object_casts: BTreeMap<(String, String), Sites>,
    pub(super) listener_accepts: Sites,
    pub(super) package_methods: usize,
    pub(super) package_decode_errors: usize,
    pub(super) shared_decode_errors: usize,
    literals: BTreeMap<(&'static str, String), Sites>,
    dynamic_sites: BTreeMap<&'static str, Sites>,
}

impl Bytecode {
    pub(super) fn literal_requirements(&self) -> Vec<Value> {
        self.literals
            .iter()
            .map(|((selector, value), sites)| {
                json!({
                    "selector": selector, "value": value, "count": sites.count,
                    "sites": sites.examples.iter().map(Site::json).collect::<Vec<_>>(),
                })
            })
            .collect()
    }

    pub(super) fn dynamic_lookup_sites(&self) -> Vec<Value> {
        self.dynamic_sites
            .iter()
            .map(|(selector, sites)| {
                json!({
                    "selector": selector, "count": sites.count,
                    "sites": sites.examples.iter().map(Site::json).collect::<Vec<_>>(),
                })
            })
            .collect()
    }
}

impl Scan<'_> {
    pub(super) fn inspect_package_code(&mut self, dex_index: u32) -> Result<(), String> {
        let dex = Arc::clone(self.vm.dex_arc(dex_index));
        for index in 0..dex.classes.len() {
            let class = &dex.classes[index];
            if class.superclass_idx != u32::MAX {
                self.graph.parents.insert(
                    dex.type_descriptor(class.class_idx).into(),
                    dex.type_descriptor(class.superclass_idx).into(),
                );
            }
            let Some(data) = dex
                .loaded_class_data(index)
                .map_err(|error| error.to_string())?
            else {
                continue;
            };
            for entry in data.direct_methods.iter().chain(&data.virtual_methods) {
                let Some(code) = &entry.code else { continue };
                self.bytecode.package_methods += 1;
                let method = self
                    .vm
                    .method_ref(dex_index, entry.method_idx)
                    .map_err(|error| error.to_string())?;
                let name = format!(
                    "{}->{}{}",
                    self.vm.str_of(method.class_desc),
                    self.vm.str_of(method.name),
                    self.vm.str_of(method.sig)
                );
                let parameters = method
                    .args
                    .iter()
                    .map(|&arg| self.vm.str_of(arg).to_owned())
                    .collect();
                self.inspect_code(
                    dex_index,
                    name,
                    parameters,
                    entry.access_flags & ACC_STATIC != 0,
                    code,
                );
            }
        }
        Ok(())
    }

    pub(super) fn inspect_code(
        &mut self,
        dex_index: u32,
        name: String,
        parameters: Vec<String>,
        is_static: bool,
        code: &CodeItem,
    ) {
        let method: Arc<str> = name.into();
        self.graph.methods.insert(method.clone());
        let site_at = |offset| Site {
            method: method.clone(),
            dex: dex_index,
            offset,
        };
        let instructions: Vec<_> = code.instructions().collect();
        let (decoded, unsupported) = match decode_for_audit(&instructions) {
            Ok(code) => code,
            Err(error) => {
                if dex_index < self.package_dexes {
                    self.bytecode.package_decode_errors += 1;
                } else {
                    self.bytecode.shared_decode_errors += 1;
                }
                let offset = error.off / 2;
                self.site_gap("bytecode_decode", error.msg, site_at(offset as u32));
                return;
            }
        };
        let dex = Arc::clone(self.vm.dex_arc(dex_index));
        let mut block_targets = HashSet::new();
        for item in code.tries.iter().flat_map(|tries| tries.iter()) {
            for &(ty, offset) in &item.handlers {
                block_targets.insert(offset);
                self.reference_site(dex_index, Reference::Type(ty), site_at(offset));
            }
            block_targets.extend(item.catch_all);
        }
        for instruction in decoded.insns.iter() {
            match instruction {
                Insn::Goto(target) | Insn::If(_, _, _, target) | Insn::IfZ(_, _, target) => {
                    block_targets.insert(*target);
                }
                Insn::PackedSwitch(_, _, _, targets) => {
                    block_targets.extend(targets.iter().map(|&target| target as u32))
                }
                Insn::SparseSwitch(_, _, table) => {
                    block_targets.extend(table.targets.iter().map(|&target| target as u32))
                }
                _ => {}
            }
        }
        let mut facts = vec![None; code.registers_size as usize];
        let mut first = usize::from(code.registers_size.saturating_sub(code.ins_size))
            + usize::from(!is_static);
        for parameter in parameters {
            if parameter.starts_with('[') {
                if let (Some(slot), Some(index)) =
                    (facts.get_mut(first), dex.type_id_of(&parameter))
                {
                    *slot = Some(Fact::Array(index));
                }
            }
            first += if matches!(parameter.as_str(), "J" | "D") {
                2
            } else {
                1
            };
        }
        let mut result = None;
        let mut unsupported = unsupported.into_iter().peekable();
        for (&offset, instruction) in decoded.units.iter().zip(decoded.insns.iter()) {
            if let Some((_, opcode)) = unsupported.next_if(|&(unit, _)| unit == offset) {
                self.site_gap(
                    "opcode",
                    unsupported_opcode(opcode).unwrap_or("unsupported").into(),
                    site_at(offset),
                );
                facts.fill(None);
                result = None;
                continue;
            }
            if block_targets.contains(&offset) {
                facts.fill(None);
                result = None;
            }
            if let Some(reference) = bytecode_reference(instruction) {
                self.reference_site(dex_index, reference, site_at(offset));
            }
            if dex_index < self.package_dexes {
                if let Some(owner) = initialized_class(&dex, instruction) {
                    self.graph
                        .initializes
                        .entry(method.clone())
                        .or_default()
                        .insert(dex.type_descriptor(owner).into());
                }
            }
            let previous = result.take();
            match *instruction {
                Insn::Invoke(kind, index, args) => {
                    if dex_index < self.package_dexes
                        && args.count > 0
                        && matches!(kind, InvokeKind::Virtual | InvokeKind::Interface)
                    {
                        if let Some(Fact::New(ty)) = fact(&facts, args.reg_at(0)) {
                            self.bytecode
                                .receivers
                                .entry((dex_index, ty, index))
                                .or_default()
                                .add(site_at(offset));
                        } else {
                            self.bytecode.unknown_receivers += 1;
                        }
                    }
                    if args.count == 2
                        && dex
                            .method_key(index)
                            .and_then(|(_, _, n)| dex.strings.get(n as usize))
                            == Some("setOpenSettings")
                    {
                        if let Some(Fact::New(ty) | Fact::Declared(ty)) =
                            fact(&facts, args.reg_at(1))
                        {
                            self.graph.settings.insert(dex.type_descriptor(ty).into());
                        }
                    }
                    result = self.inspect_invoke(&dex, index, args, &facts, || site_at(offset));
                }
                Insn::CheckCast(register, target) | Insn::InstanceOf(_, register, target) => {
                    // A field's declared type can hide a compatible subtype. Only a
                    // known allocation followed by a mandatory cast is actionable.
                    if dex_index < self.package_dexes && matches!(instruction, Insn::CheckCast(..))
                    {
                        if let Some(Fact::New(source)) = fact(&facts, u16::from(register)) {
                            let pair = (
                                dex.type_descriptor(source).to_owned(),
                                dex.type_descriptor(target).to_owned(),
                            );
                            self.bytecode
                                .object_casts
                                .entry(pair)
                                .or_default()
                                .add(site_at(offset));
                        }
                    }
                    if let Some(Fact::Array(source)) = fact(&facts, u16::from(register)) {
                        self.check_array_cast(
                            dex.type_descriptor(source),
                            dex.type_descriptor(target),
                            || site_at(offset),
                        );
                    }
                    if let Insn::InstanceOf(dst, _, _) = *instruction {
                        clear(&mut facts, dst);
                    }
                }
                Insn::ConstString(dst, index) | Insn::ConstStringJumbo(dst, index) => {
                    set(&mut facts, dst, Some(Fact::String(index)));
                }
                Insn::Move(dst, src) => {
                    let value = fact(&facts, src);
                    set(&mut facts, dst, value);
                }
                Insn::MoveResult(dst) => set(&mut facts, dst, previous),
                Insn::NewInstance(dst, ty) => {
                    self.graph
                        .objects
                        .entry(method.clone())
                        .or_default()
                        .insert(dex.type_descriptor(ty).into());
                    set(&mut facts, dst, Some(Fact::New(ty)));
                }
                Insn::SGetObj(dst, index) => {
                    let ty = dex.fields.get(index as usize).map(|f| f.ty);
                    if let Some(ty) = ty {
                        self.graph
                            .objects
                            .entry(method.clone())
                            .or_default()
                            .insert(dex.type_descriptor(ty).into());
                    }
                    set(&mut facts, dst, ty.map(Fact::Declared));
                }
                Insn::NewArray(dst, _, index) => set(&mut facts, dst, Some(Fact::Array(index))),
                Insn::FilledNewArray(_, index) => result = Some(Fact::Array(index)),
                Insn::If(..) | Insn::IfZ(..) | Insn::PackedSwitch(..) | Insn::SparseSwitch(..) => {
                    // The fallthrough can be guarded by an instanceof test.
                    // Keep the declared type for reachability, not cast diagnostics.
                    for value in facts.iter_mut().flatten() {
                        if let Fact::New(ty) = *value {
                            *value = Fact::Declared(ty);
                        }
                    }
                }
                Insn::Goto(_)
                | Insn::Throw(_)
                | Insn::ReturnVoid
                | Insn::Return(_)
                | Insn::ReturnWide(_) => facts.fill(None),
                _ => clear_destinations(&mut facts, instruction),
            }
        }
    }

    fn reference_site(&mut self, dex: u32, reference: Reference, site: Site) {
        let sites = self
            .bytecode
            .references
            .entry((dex, reference))
            .or_default();
        if sites.count == 0 && dex >= self.package_dexes {
            self.pending.push_back((dex, reference));
        }
        sites.add(site);
    }

    fn site_gap(&mut self, kind: &'static str, symbol: String, site: Site) {
        let gap = self.gaps.entry((kind, symbol)).or_default();
        gap.package |= site.dex < self.package_dexes;
        gap.sites.add(site);
    }

    fn check_array_cast(&mut self, source: &str, target: &str, site: impl FnOnce() -> Site) {
        if !guaranteed_array_assignment(source, target) {
            return;
        }
        let compatible = self.vm.check_class_linkage(source).and_then(|source| {
            let target = self.vm.check_class_linkage(target)?;
            self.vm.is_assignable(source, target)
        });
        if matches!(compatible, Ok(false)) {
            self.site_gap(
                "array_assignability",
                format!("{source} -> {target}"),
                site(),
            );
        }
    }

    fn inspect_invoke(
        &mut self,
        dex: &DexFile,
        index: u32,
        args: Args,
        facts: &[Option<Fact>],
        site: impl FnOnce() -> Site,
    ) -> Option<Fact> {
        let (owner, prototype, name) = dex.method_key(index)?;
        let owner = dex.type_descriptor(owner);
        let name = dex.strings.get(name as usize)?;
        if owner == "Ljava/net/ServerSocket;" && name == "accept" {
            self.bytecode.listener_accepts.add(site());
        } else if let Some((selector, register)) = selector_for(owner, name) {
            let literal = if args.count > register {
                match fact(facts, args.reg_at(register)) {
                    Some(Fact::String(index)) => dex.strings.get(index as usize),
                    _ => None,
                }
            } else {
                None
            };
            let site = site();
            if let Some(value) = literal.filter(|value| safe_selector(selector, value)) {
                if selector == "cipher" && !dexvm::vm::Vm::supports_cipher_transformation(value) {
                    self.site_gap("cipher_transformation", value.to_string(), site.clone());
                }
                if selector == "reflective_class" {
                    let descriptor = format!("L{};", value.replace('.', "/"));
                    if let Err(dexvm::vm::error::JvmError::MissingClass(symbol)) =
                        self.vm.check_class_linkage(&descriptor)
                    {
                        self.site_gap("reflective_class", symbol, site.clone());
                    }
                }
                self.bytecode
                    .literals
                    .entry((selector, value.to_string()))
                    .or_default()
                    .add(site);
            } else {
                self.bytecode
                    .dynamic_sites
                    .entry(selector)
                    .or_default()
                    .add(site);
            }
        }
        let ret = dex.protos.get(prototype as usize)?.return_type;
        dex.type_descriptor(ret)
            .starts_with('[')
            .then_some(Fact::Array(ret))
    }
}

#[derive(Clone, Copy)]
enum Fact {
    New(u32),
    Declared(u32),
    Array(u32),
    String(u32),
}

fn fact(facts: &[Option<Fact>], register: u16) -> Option<Fact> {
    facts.get(register as usize).copied().flatten()
}

fn set(facts: &mut [Option<Fact>], register: impl Into<usize>, value: Option<Fact>) {
    if let Some(slot) = facts.get_mut(register.into()) {
        *slot = value;
    }
}

fn clear(facts: &mut [Option<Fact>], register: u8) {
    set(facts, register, None);
}

fn clear_wide(facts: &mut [Option<Fact>], dst: u16) {
    set(facts, dst, None);
    set(facts, usize::from(dst) + 1, None);
}

fn clear_destinations(facts: &mut [Option<Fact>], instruction: &Insn) {
    match *instruction {
        Insn::MoveWide(dst, _) => clear_wide(facts, dst),
        Insn::MoveResultWide(dst)
        | Insn::ConstWide16(dst, _)
        | Insn::ConstWide32(dst, _)
        | Insn::ConstWide(dst, _)
        | Insn::ConstWideHigh16(dst, _)
        | Insn::IGetWide(dst, ..)
        | Insn::SGetWide(dst, _) => clear_wide(facts, dst.into()),
        Insn::NewInstance(dst, _)
        | Insn::ConstClass(dst, _)
        | Insn::MoveException(dst)
        | Insn::Const4(dst, _)
        | Insn::Const16(dst, _)
        | Insn::Const(dst, _)
        | Insn::ConstHigh16(dst, _)
        | Insn::ArrayLength(dst, _)
        | Insn::IGet(dst, ..)
        | Insn::IGetObj(dst, ..)
        | Insn::SGet(dst, _)
        | Insn::SGetObj(dst, _)
        | Insn::Cmp(_, dst, ..)
        | Insn::BinopLit(_, dst, ..) => clear(facts, dst),
        // These opcodes include wide destinations. Clearing both slots keeps stale facts out of the report.
        Insn::AGet(_, dst, ..) | Insn::Unop(_, dst, _) | Insn::Binop(_, _, dst, ..) => {
            clear_wide(facts, dst.into())
        }
        _ => {}
    }
}

fn selector_for(owner: &str, method: &str) -> Option<(&'static str, u8)> {
    Some(match (owner, method) {
        ("Ljava/lang/Class;", "forName") => ("reflective_class", 0),
        ("Ljava/lang/ClassLoader;", "loadClass") => ("reflective_class", 1),
        ("Ljava/security/spec/ECGenParameterSpec;", "<init>") => ("ec_curve", 1),
        ("Ljava/security/KeyPairGenerator;", "getInstance") => ("key_pair_algorithm", 0),
        ("Ljava/security/KeyStore;", "getInstance") => ("key_store", 0),
        ("Ljava/security/Signature;", "getInstance") => ("signature_algorithm", 0),
        ("Ljavax/crypto/Cipher;", "getInstance") => ("cipher", 0),
        _ => return None,
    })
}

fn safe_selector(selector: &str, value: &str) -> bool {
    if selector == "reflective_class" {
        return value.len() <= 160
            && value.contains('.')
            && value.split('.').all(|segment| {
                !segment.is_empty()
                    && segment
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"_$".contains(&byte))
            });
    }
    value.len() <= 48
        && !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"/-_.".contains(&byte))
}

fn guaranteed_array_assignment(from: &str, to: &str) -> bool {
    from == to
        || match (from.strip_prefix('['), to.strip_prefix('[')) {
            (Some(from), Some(to)) if from.len() > 1 && to.len() > 1 => {
                guaranteed_array_assignment(from, to)
            }
            (Some(_), None) => matches!(
                to,
                "Ljava/lang/Object;" | "Ljava/lang/Cloneable;" | "Ljava/io/Serializable;"
            ),
            (None, None) => from.starts_with('L') && to == "Ljava/lang/Object;",
            _ => false,
        }
}

fn unsupported_opcode(opcode: u8) -> Option<&'static str> {
    Some(match opcode {
        0xfa => "invoke-polymorphic",
        0xfb => "invoke-polymorphic/range",
        0xfc => "invoke-custom",
        0xfd => "invoke-custom/range",
        0xfe => "const-method-handle",
        0xff => "const-method-type",
        _ => return None,
    })
}

fn initialized_class(dex: &DexFile, instruction: &Insn) -> Option<u32> {
    match *instruction {
        Insn::NewInstance(_, ty) => Some(ty),
        Insn::Invoke(InvokeKind::Static, index, _) => dex.method_key(index).map(|key| key.0),
        Insn::SGet(_, index)
        | Insn::SGetWide(_, index)
        | Insn::SGetObj(_, index)
        | Insn::SPut(_, index)
        | Insn::SPutWide(_, index)
        | Insn::SPutObj(_, index) => dex.fields.get(index as usize).map(|field| field.class),
        _ => None,
    }
}

fn bytecode_reference(instruction: &Insn) -> Option<Reference> {
    Some(match *instruction {
        Insn::Invoke(_, index, _) => Reference::Method(index),
        Insn::ConstClass(_, index)
        | Insn::CheckCast(_, index)
        | Insn::InstanceOf(_, _, index)
        | Insn::NewInstance(_, index)
        | Insn::NewArray(_, _, index)
        | Insn::FilledNewArray(_, index) => Reference::Type(index),
        Insn::IGet(_, _, index)
        | Insn::IGetWide(_, _, index)
        | Insn::IGetObj(_, _, index)
        | Insn::IPut(_, _, index)
        | Insn::IPutWide(_, _, index)
        | Insn::IPutObj(_, _, index)
        | Insn::SGet(_, index)
        | Insn::SGetWide(_, index)
        | Insn::SGetObj(_, index)
        | Insn::SPut(_, index)
        | Insn::SPutWide(_, index)
        | Insn::SPutObj(_, index) => Reference::Field(index),
        _ => return None,
    })
}

#[cfg(test)]
#[test]
fn array_expectations_distinguish_primitive_elements_from_array_objects() {
    assert!(guaranteed_array_assignment("[[B", "[Ljava/lang/Object;"));
    assert!(guaranteed_array_assignment("[B", "Ljava/lang/Object;"));
    assert!(!guaranteed_array_assignment("[B", "[Ljava/lang/Object;"));
    assert!(!guaranteed_array_assignment("[[B", "[[I"));
}
