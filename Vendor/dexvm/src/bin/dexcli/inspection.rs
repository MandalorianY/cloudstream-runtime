use super::*;

use std::collections::{BTreeMap, BTreeSet};

pub(super) fn proto_sig(dex: &DexFile, proto_id: u32) -> String {
    let p = dex.protos.at(proto_id as usize);
    let mut s = String::from("(");
    for &t in &p.params {
        s.push_str(dex.type_descriptor(t));
    }
    s.push(')');
    s.push_str(dex.type_descriptor(p.return_type));
    s
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ApiSupport {
    Native,
    Bytecode,
    MissingClass,
    MissingMethod,
    DynamicInterface,
    StaticMismatch,
    UnsupportedJni,
}

fn find_method(
    vm: &Vm,
    class: u32,
    key: (u32, u32),
    seen: &mut BTreeSet<u32>,
) -> Option<(u32, u32)> {
    if !seen.insert(class) {
        return None;
    }
    let class_def = vm.classes.get(class as usize)?;
    if let Some(&slot) = class_def.dispatch.get(&key) {
        return Some((class, slot));
    }
    if let Some(superclass) = class_def.superclass {
        if let Some(found) = find_method(vm, superclass, key, seen) {
            return Some(found);
        }
    }
    for &interface in &class_def.interfaces {
        if let Some(found) = find_method(vm, interface, key, seen) {
            return Some(found);
        }
    }
    None
}

fn api_support(vm: &mut Vm, class: &str, name: &str, sig: &str, static_call: bool) -> ApiSupport {
    let class_id = match vm.ensure_class_by_desc(class) {
        Ok(class_id) => class_id,
        Err(_) => return ApiSupport::MissingClass,
    };
    let key = (vm.intern(name), vm.intern(sig));
    let Some((owner, slot)) = find_method(vm, class_id, key, &mut BTreeSet::new()) else {
        if vm.classes[class_id as usize].is_interface && !static_call {
            return ApiSupport::DynamicInterface;
        }
        return ApiSupport::MissingMethod;
    };
    let method = &vm.classes[owner as usize].methods[slot as usize];
    if method.static_method != static_call && name != "<init>" {
        return ApiSupport::StaticMismatch;
    }
    if method.native_decl {
        ApiSupport::UnsupportedJni
    } else if method.is_native() {
        ApiSupport::Native
    } else {
        ApiSupport::Bytecode
    }
}

pub(super) fn audit_api_coverage(vm: &mut Vm) {
    use dexvm::dex::insn::{Insn, InvokeKind};

    let defined: BTreeSet<String> = vm
        .dexes
        .iter()
        .flat_map(|dex| {
            dex.classes
                .iter()
                .map(|class| dex.type_descriptor(class.class_idx).to_owned())
        })
        .collect();
    let mut calls: BTreeMap<(String, String, String, bool), usize> = BTreeMap::new();
    for dex in &vm.dexes {
        for class in &dex.classes {
            let Ok(Some(data)) = dex.class_data(class) else {
                continue;
            };
            for encoded in data.direct_methods.iter().chain(&data.virtual_methods) {
                let Some(code) = &encoded.code else {
                    continue;
                };
                let Ok(decoded) = code.decoded() else {
                    continue;
                };
                for insn in decoded.insns.iter() {
                    let Insn::Invoke(kind, method_idx, _) = insn else {
                        continue;
                    };
                    let method = dex.methods.at(*method_idx as usize);
                    let owner = dex.type_descriptor(method.class).to_owned();
                    if defined.contains(&owner) {
                        continue;
                    }
                    let name = dex.strings[method.name as usize].to_string();
                    let sig = proto_sig(dex, method.proto);
                    let static_call = matches!(kind, InvokeKind::Static);
                    *calls.entry((owner, name, sig, static_call)).or_default() += 1;
                }
            }
        }
    }

    let mut counts: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut missing = Vec::new();
    for ((class, name, sig, static_call), uses) in calls {
        let support = api_support(vm, &class, &name, &sig, static_call);
        let label = match support {
            ApiSupport::Native => "native",
            ApiSupport::Bytecode => "bytecode",
            ApiSupport::MissingClass => "missing-class",
            ApiSupport::MissingMethod => "missing-method",
            ApiSupport::DynamicInterface => "dynamic-interface",
            ApiSupport::StaticMismatch => "static-mismatch",
            ApiSupport::UnsupportedJni => "unsupported-jni",
        };
        *counts.entry(label).or_default() += 1;
        if !matches!(
            support,
            ApiSupport::Native | ApiSupport::Bytecode | ApiSupport::DynamicInterface
        ) {
            missing.push((label, uses, class, name, sig));
        }
    }

    println!("-- external API coverage (distinct invoked signatures):");
    for (label, count) in counts {
        println!("  {label}: {count}");
    }
    for (label, uses, class, name, sig) in missing {
        println!("  [{label}, x{uses}] {class}->{name}{sig}");
    }
}

pub(super) fn disassemble(dex: &DexFile, class: &str, method: &str) {
    use dexvm::dex::insn::Insn;
    let def_idx = dex
        .class_by_descriptor(class)
        .unwrap_or_else(|| panic!("class not found: {class}"));
    let c = &dex.classes[def_idx];
    let mut matches: Vec<(String, &dexvm::dex::EncodedMethod)> = Vec::new();
    let data = dex.class_data(c).expect("class data");
    if let Some(cd) = &data {
        for (owner, list) in [
            ("direct", &cd.direct_methods),
            ("virtual", &cd.virtual_methods),
        ] {
            for m in list {
                if &dex.strings[dex.methods.at(m.method_idx as usize).name as usize] == method {
                    matches.push((owner.to_string(), m));
                }
            }
        }
    }
    if matches.is_empty() {
        panic!("no method {method} in {class}");
    }
    for (owner, em) in matches {
        let _owner = &owner;
        let mid = dex.methods.at(em.method_idx as usize);
        println!("-- {owner} {}{} :", proto_sig(dex, mid.proto), method);
        let code = em.code.as_ref().expect("no code");
        let dec = code.decoded().expect("decode");
        for (i, pc) in dec.units.iter().enumerate() {
            let insn = &dec.insns[i];
            let mut line = format!("  {pc:04x}: ");
            for w in code.instructions().skip(*pc as usize).take(5) {
                line.push_str(&format!("{w:04x} "));
            }
            line.push_str("| ");
            eprintln!("{line}");
            match insn {
                Insn::Invoke(kind, idx, args) => {
                    let m = dex.methods.at(*idx as usize);
                    let klass = dex.type_descriptor(m.class).to_string();
                    let name = dex.strings[m.name as usize].to_string();
                    let sig = proto_sig(dex, m.proto);
                    let regs: Vec<String> = (0..args.count)
                        .map(|a| format!("v{}", args.reg_at(a)))
                        .collect();
                    line.push_str(&format!(
                        "invoke-{kind:?}/{{{}}} {klass}->{name}{sig}",
                        regs.join(", ")
                    ));
                }
                Insn::ConstString(r, s) => {
                    line.push_str(&format!(
                        "const-string v{r}, \"{}\"",
                        &dex.strings[*s as usize]
                    ));
                }
                Insn::ConstStringJumbo(r, s) => {
                    line.push_str(&format!(
                        "const-string/jumbo v{r}, \"{}\"",
                        &dex.strings[*s as usize]
                    ));
                }
                Insn::ConstClass(r, t) => {
                    line.push_str(&format!("const-class v{r}, {}", dex.type_descriptor(*t)));
                }
                Insn::NewInstance(r, t) => {
                    line.push_str(&format!("new-instance v{r}, {}", dex.type_descriptor(*t)));
                }
                Insn::NewArray(a, b, t) => {
                    line.push_str(&format!(
                        "new-array v{a}, v{b}, {}",
                        dex.type_descriptor(*t)
                    ));
                }
                Insn::FilledNewArray(args, t) => {
                    let regs: Vec<String> = (0..args.count)
                        .map(|a| format!("v{}", args.reg_at(a)))
                        .collect();
                    line.push_str(&format!(
                        "filled-new-array {{{}}}, {}",
                        regs.join(", "),
                        dex.type_descriptor(*t)
                    ));
                }
                Insn::CheckCast(r, t) => {
                    line.push_str(&format!("check-cast v{r}, {}", dex.type_descriptor(*t)));
                }
                Insn::InstanceOf(a, b, t) => {
                    line.push_str(&format!(
                        "instance-of v{a}, v{b}, {}",
                        dex.type_descriptor(*t)
                    ));
                }
                Insn::IGet(a, b, f) | Insn::IGetWide(a, b, f) | Insn::IGetObj(a, b, f) => {
                    let fd = dex.fields.at(*f as usize);
                    let op = match insn {
                        Insn::IGet(..) => "iget",
                        Insn::IGetWide(..) => "iget-wide",
                        _ => "iget-object",
                    };
                    line.push_str(&format!(
                        "{op} v{a}, v{b}, {}->{}.{}",
                        dex.type_descriptor(fd.class),
                        dex.type_descriptor(fd.ty),
                        &dex.strings[fd.name as usize]
                    ));
                }
                Insn::IPut(a, b, f) | Insn::IPutWide(a, b, f) | Insn::IPutObj(a, b, f) => {
                    let fd = dex.fields.at(*f as usize);
                    let op = match insn {
                        Insn::IPut(..) => "iput",
                        Insn::IPutWide(..) => "iput-wide",
                        _ => "iput-object",
                    };
                    line.push_str(&format!(
                        "{op} v{a}, v{b}, {}->{}.{}",
                        dex.type_descriptor(fd.class),
                        dex.type_descriptor(fd.ty),
                        &dex.strings[fd.name as usize]
                    ));
                }
                Insn::SGet(r, f) | Insn::SGetWide(r, f) | Insn::SGetObj(r, f) => {
                    let fd = dex.fields.at(*f as usize);
                    let op = match insn {
                        Insn::SGet(..) => "sget",
                        Insn::SGetWide(..) => "sget-wide",
                        _ => "sget-object",
                    };
                    line.push_str(&format!(
                        "{op} v{r}, {}->{}.{}",
                        dex.type_descriptor(fd.class),
                        dex.type_descriptor(fd.ty),
                        &dex.strings[fd.name as usize]
                    ));
                }
                Insn::SPut(r, f) | Insn::SPutWide(r, f) | Insn::SPutObj(r, f) => {
                    let fd = dex.fields.at(*f as usize);
                    let op = match insn {
                        Insn::SPut(..) => "sput",
                        Insn::SPutWide(..) => "sput-wide",
                        _ => "sput-object",
                    };
                    line.push_str(&format!(
                        "{op} v{r}, {}->{}.{}",
                        dex.type_descriptor(fd.class),
                        dex.type_descriptor(fd.ty),
                        &dex.strings[fd.name as usize]
                    ));
                }
                Insn::Goto(t) => line.push_str(&format!("goto ->{t:04x}")),
                Insn::If(op, a, b, t) => line.push_str(&format!("if-{op:?} v{a}, v{b} ->{t:04x}")),
                Insn::IfZ(op, r, t) => line.push_str(&format!("if-{op:?}z v{r} ->{t:04x}")),
                Insn::PackedSwitch(r, _, base, targets) => {
                    line.push_str(&format!(
                        "packed-switch v{r} ({}..{}): {}",
                        base,
                        base + targets.len() as i32 - 1,
                        targets
                            .iter()
                            .map(|t| format!("{t:04x}"))
                            .collect::<Vec<_>>()
                            .join(",")
                    ));
                }
                Insn::SparseSwitch(r, _, table) => {
                    line.push_str(&format!(
                        "sparse-switch v{r}: {:?}",
                        table
                            .targets
                            .iter()
                            .map(|t| format!("{t:04x}"))
                            .collect::<Vec<_>>()
                    ));
                }
                other => line.push_str(&format!("{other:?}")),
            }
            println!("{line}");
        }
    }
}

pub(super) fn list_classes(dex: &DexFile) {
    for (def_idx, c) in dex.classes.iter().enumerate() {
        let mut flags: Vec<&str> = Vec::new();
        if c.access_flags & 0x1 != 0 {
            flags.push("public");
        }
        if c.access_flags & 0x200 != 0 {
            flags.push("interface");
        }
        if c.access_flags & 0x400 != 0 {
            flags.push("abstract");
        }
        if c.access_flags & 0x1000 != 0 {
            flags.push("synthetic");
        }
        let kind = if c.access_flags & 0x200 != 0 {
            "interface"
        } else {
            "class"
        };
        let cls = dex.type_descriptor(c.class_idx);
        let mut line = format!("{def_idx:>3}: {kind} {cls}");
        if !flags.is_empty() {
            line.push_str(&format!(" ({})", flags.join(" ")));
        }
        if c.superclass_idx != u32::MAX {
            line.push_str(&format!(
                " extends {}",
                dex.type_descriptor(c.superclass_idx)
            ));
        }
        println!("{line}");
        if let Ok(Some(cd)) = dex.class_data(c) {
            let print_m = |label: &str, list: &Vec<dexvm::dex::EncodedMethod>| {
                for em in list {
                    let m = dex.methods.at(em.method_idx as usize);
                    println!(
                        "      {label} {}{}{}",
                        proto_sig(dex, m.proto),
                        &dex.strings[m.name as usize],
                        if em.code.is_some() { "" } else { "  // native" }
                    );
                }
            };
            print_m("direct ", &cd.direct_methods);
            print_m("virtual", &cd.virtual_methods);
        }
    }
}

pub(super) fn refs_of(dex: &DexFile, desc: &str) {
    use dexvm::dex::insn::Insn;
    use std::collections::BTreeMap;
    let target = desc.to_string();
    let mut methods: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut fields: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut creates: usize = 0;
    let mut casts: usize = 0;
    for c in &dex.classes {
        if let Ok(Some(cd)) = dex.class_data(c) {
            for em in cd.direct_methods.iter().chain(&cd.virtual_methods) {
                let Some(code) = &em.code else { continue };
                let Ok(dec) = code.decoded() else {
                    continue;
                };
                for (i, _pc) in dec.units.iter().enumerate() {
                    let insn = &dec.insns[i];
                    match insn {
                        Insn::Invoke(_, idx, _) => {
                            let m = dex.methods.at(*idx as usize);
                            if dex.type_descriptor(m.class) == target {
                                let name = dex.strings[m.name as usize].to_string();
                                let sig = proto_sig(dex, m.proto);
                                *methods.entry((name, sig)).or_default() += 1;
                            }
                        }
                        Insn::IGet(_, _, f)
                        | Insn::IGetWide(_, _, f)
                        | Insn::IGetObj(_, _, f)
                        | Insn::IPut(_, _, f)
                        | Insn::IPutWide(_, _, f)
                        | Insn::IPutObj(_, _, f)
                        | Insn::SGet(_, f)
                        | Insn::SGetWide(_, f)
                        | Insn::SGetObj(_, f)
                        | Insn::SPut(_, f)
                        | Insn::SPutWide(_, f)
                        | Insn::SPutObj(_, f) => {
                            let fd = dex.fields.at(*f as usize);
                            if dex.type_descriptor(fd.class) == target {
                                let name = dex.strings[fd.name as usize].to_string();
                                let ty = dex.type_descriptor(fd.ty).to_string();
                                *fields.entry((name, ty)).or_default() += 1;
                            }
                        }
                        Insn::NewInstance(_, t) => {
                            if dex.type_descriptor(*t) == target {
                                creates += 1;
                            }
                        }
                        Insn::CheckCast(_, t) if dex.type_descriptor(*t) == target => {
                            casts += 1;
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    println!("== refs on {target} ==");
    if creates > 0 {
        println!("  new-instance x{creates}");
    }
    if casts > 0 {
        println!("  check-cast x{casts}");
    }
    println!("-- methods:");
    for ((name, sig), n) in &methods {
        println!("  x{n:>3} {name}{sig}");
    }
    println!("-- fields:");
    for ((name, ty), n) in &fields {
        println!("  x{n:>3} {name} {ty}");
    }
}
