//! Bind simple field-based guest constructors so their delegates are initialized.
use super::*;
use dexvm::dex::insn::InvokeKind;
use dexvm::dex::{CodeItem, DexFile};

pub(super) fn delegated_constructor(vm: &Vm, class: u32) -> Option<(String, Vec<String>)> {
    let definition = &vm.classes[class as usize];
    if !definition.instance_fields.iter().any(|&(name, ty, _)| {
        vm.str_of(ty) == "Lkotlin/Lazy;" && vm.str_of(name).ends_with("$delegate")
    }) {
        return None;
    }
    let (dex_index, index) = vm.class_location(vm.str_of(definition.descriptor))?;
    let dex = vm.dex_at(dex_index);
    let data = dex.loaded_class_data(index).ok()??;
    let mut candidates = data.direct_methods.iter().filter_map(|method| {
        let id = dex.methods.at(method.method_idx as usize);
        if method.access_flags & 0x1000 != 0 || &dex.strings[id.name as usize] != "<init>" {
            return None;
        }
        let proto = dex.protos.at(id.proto as usize);
        let parameters: Vec<_> = proto
            .params
            .iter()
            .map(|&ty| dex.type_descriptor(ty))
            .collect();
        let fields = parameter_fields(dex, id.class, method.code.as_deref()?, &parameters)?;
        Some((format!("({})V", parameters.concat()), fields))
    });
    let candidate = candidates.next()?;
    candidates.next().is_none().then_some(candidate)
}

pub(super) fn parameter_fields(
    dex: &DexFile,
    class: u32,
    code: &CodeItem,
    parameters: &[&str],
) -> Option<Vec<String>> {
    if parameters.is_empty() || parameters.len() > 32 {
        return None;
    }
    let receiver = code.registers_size.checked_sub(code.ins_size)?;
    let width: u16 = parameters
        .iter()
        .map(|&descriptor| {
            if matches!(descriptor, "J" | "D") {
                2
            } else {
                1
            }
        })
        .sum();
    if code.ins_size != width + 1 {
        return None;
    }
    let mut register = receiver + 1;
    let registers: Vec<_> = parameters
        .iter()
        .map(|&descriptor| {
            let parameter = register;
            register += if matches!(descriptor, "J" | "D") {
                2
            } else {
                1
            };
            parameter
        })
        .collect();
    let decoded = code.decoded().ok()?;
    let (first, stores) = decoded.insns.split_first()?;
    let Insn::Invoke(InvokeKind::Direct, method, args) = first else {
        return None;
    };
    let parent = dex.methods.at(*method as usize);
    if args.count != 1
        || args.reg_at(0) != receiver
        || parent.class == class
        || &dex.strings[parent.name as usize] != "<init>"
    {
        return None;
    }
    let mut fields: Vec<Option<String>> = vec![None; parameters.len()];
    for insn in stores.iter().take(parameters.len()) {
        let &(Insn::IPut(source, target, field)
        | Insn::IPutObj(source, target, field)
        | Insn::IPutWide(source, target, field)) = insn
        else {
            return None;
        };
        let parameter = registers.iter().position(|&reg| reg == u16::from(source))?;
        let field = dex.fields.at(field as usize);
        if u16::from(target) != receiver
            || field.class != class
            || dex.type_descriptor(field.ty) != parameters[parameter]
            || fields[parameter].is_some()
        {
            return None;
        }
        let name: &str = &dex.strings[field.name as usize];
        if fields
            .iter()
            .flatten()
            .any(|existing| existing.as_str() == name)
        {
            return None;
        }
        fields[parameter] = Some(name.to_string());
    }
    fields.into_iter().collect()
}
