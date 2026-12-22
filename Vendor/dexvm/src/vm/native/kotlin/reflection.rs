//! Preserve generic type arguments in the same descriptor form used by reflective calls.
use crate::vm::native::*;

fn descriptor(vm: &mut Vm, v: JValue) -> Result<String, NatErr> {
    match payload(vm, v) {
        Some(Native::Type { desc }) => Ok(desc.clone()),
        Some(Native::ClassObj(ClassOrPrim::Class(id))) => {
            Ok(vm.str_of(vm.classes[*id as usize].descriptor).to_owned())
        }
        Some(Native::ClassObj(ClassOrPrim::Primitive(code))) => Ok((*code as char).to_string()),
        _ if v.is_null_ref() => Err(npe(vm)),
        _ => Err(iae(vm, "invalid Kotlin type")),
    }
}

pub(super) fn type_of<const NULLABLE: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    let mut desc = descriptor(vm, args[0])?;
    let projections = match args.get(1).and_then(|v| payload(vm, *v)) {
        Some(Native::Array(ArrayData::Obj(values))) if values.len() > 32 => {
            return Err(iae(vm, "too many type arguments"));
        }
        Some(Native::Array(ArrayData::Obj(values))) => values.clone(),
        _ => args[1..].to_vec(),
    };
    if !projections.is_empty() {
        if !desc.ends_with(';') {
            return Err(iae(vm, "invalid generic classifier"));
        }
        desc.pop();
        desc.push('<');
        for projection in projections {
            let item = descriptor(vm, projection)?;
            // Bound repeated nesting before concatenating guest-provided descriptors.
            if desc.len().saturating_add(item.len()) > u16::MAX as usize - 3
                || item.matches('<').count() >= 32
            {
                return Err(iae(vm, "Kotlin type descriptor too large or deeply nested"));
            }
            desc.push_str(&item);
        }
        desc.push_str(">;");
    }
    if NULLABLE {
        desc.push('?');
    }
    alloc(vm, "Lkotlin/reflect/KType;", Native::Type { desc })
}

pub(super) fn invariant(vm: &mut Vm, args: &[JValue]) -> R {
    let desc = descriptor(vm, args[1])?;
    alloc(
        vm,
        "Lkotlin/reflect/KTypeProjection;",
        Native::Type { desc },
    )
}

pub(super) fn mutable_collection(vm: &mut Vm, args: &[JValue]) -> R {
    // Mutability changes the Kotlin classifier, not its erased JVM descriptor.
    let desc = descriptor(vm, args[0])?;
    alloc(
        vm,
        "Lkotlin/jvm/internal/MutableCollectionType;",
        Native::Type { desc },
    )
}
