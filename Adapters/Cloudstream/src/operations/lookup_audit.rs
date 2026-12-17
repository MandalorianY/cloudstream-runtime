//! Desktop probe only. Capture symbolic DEX lookups, never guest arguments or results.
use super::{Value, Vm, SDK_HASHES};
use serde_json::json;
use std::collections::BTreeSet;

const MAX_SYMBOLS: usize = 4096;
const MAX_DESCRIPTOR: usize = 2048;

pub(super) fn begin(vm: &mut Vm) {
    // These are lazily decoded IDs, not class state. Include a reference even
    // when the same method/field was already used during registration.
    vm.method_refs.clear();
    vm.field_refs.clear();
    if let Some(errors) = vm.caught_failures.as_mut() {
        errors.clear();
    }
    if let Some(errors) = vm.child_failures.as_mut() {
        errors.clear();
    }
}

pub(super) fn report(vm: &Vm) -> Value {
    let count = vm.dexes.len().saturating_sub(SDK_HASHES.len());
    let package = &vm.dexes[..count];
    let mut lookups = BTreeSet::new();
    let mut truncated = false;
    let mut add = |owner: &str, member: String| {
        if owner.len() + member.len() > MAX_DESCRIPTOR || lookups.len() >= MAX_SYMBOLS {
            truncated = true;
        } else {
            lookups.insert(format!("{owner}->{member}"));
        }
    };
    for (&(dex, _), method) in &vm.method_refs {
        if dex as usize >= count {
            continue;
        }
        let owner = vm.str_of(method.class_desc);
        if package
            .iter()
            .any(|d| d.class_by_descriptor(owner).is_some())
        {
            // Keep inherited methods and unresolved guest JNI declarations.
            if let Some(resolved) = vm
                .class_by_desc
                .get(&method.class_desc)
                .and_then(|id| vm.inspect_method_linkage(*id, method))
            {
                if (resolved.dex_idx as usize) < count
                    && !resolved.native_decl
                    && !resolved.is_native()
                {
                    continue;
                }
            }
        }
        add(
            owner,
            format!("{}{}", vm.str_of(method.name), vm.str_of(method.sig)),
        );
    }
    for (&(dex, _), field) in &vm.field_refs {
        if dex as usize >= count {
            continue;
        }
        let owner = vm.str_of(field.class_desc);
        if !package
            .iter()
            .any(|d| d.class_by_descriptor(owner).is_some())
        {
            add(
                owner,
                format!("{}:{}", vm.str_of(field.name), vm.str_of(field.ty)),
            );
        }
    }
    json!({"symbols": lookups, "truncated": truncated})
}
