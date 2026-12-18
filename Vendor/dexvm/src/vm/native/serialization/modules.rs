//! Serializer registries and polymorphic resolution.

use super::*;

/// `BinaryFormat.getSerializersModule()` — the module is opaque.
pub(super) fn serializers_module_alloc(_vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(
        _vm,
        "Lkotlinx/serialization/modules/SerializersModule;",
        Native::Opaque,
    )
}

/// `Json.getSerializersModule()` — returns the module carried by Json, if any.
pub(super) fn json_get_serializers_module(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::JsonWithModule { module, .. }) if !module.is_null_ref() => Ok(*module),
        _ => opaque_object(vm, "Lkotlinx/serialization/modules/SerializersModule;"),
    }
}

/// `SerializersModuleBuilder.<init>()` — starts an empty registry.
pub(super) fn serializers_module_builder_init(vm: &mut Vm, args: &[JValue]) -> R {
    initialize_receiver!(vm, args, Native::SerializersModule { polys: Vec::new() })
}

/// `PolymorphicModuleBuilder.<init>(base, serializer)` — opens one
/// polymorphic base registration.
pub(super) fn polymorphic_module_builder_init(vm: &mut Vm, args: &[JValue]) -> R {
    initialize_receiver!(
        vm,
        args,
        Native::SerializersModule {
            polys: vec![(args[1], Vec::new(), None)],
        }
    )
}

/// `PolymorphicModuleBuilder.subclass(kclass, serializer)` — registers a
/// subtype on the currently open base.
pub(super) fn polymorphic_module_builder_subclass(vm: &mut Vm, args: &[JValue]) -> R {
    let this = receiver_id(vm, args)?;
    require_payload!(mut vm, JValue::Obj(this) => Native::SerializersModule { polys });
    let Some((_, subs, _)) = polys.last_mut() else {
        return Err(npe(vm));
    };
    subs.push((args[1], args[2]));
    Ok(JValue::Null)
}

/// `PolymorphicModuleBuilder.defaultDeserializer(lambda)` — fallback for
/// unknown discriminator values.
pub(super) fn polymorphic_module_builder_default_deserializer(vm: &mut Vm, args: &[JValue]) -> R {
    let this = receiver_id(vm, args)?;
    require_payload!(mut vm, JValue::Obj(this) => Native::SerializersModule { polys });
    let Some((_, _, slot)) = polys.last_mut() else {
        return Err(npe(vm));
    };
    *slot = Some(args[1]);
    Ok(JValue::Null)
}

/// `PolymorphicModuleBuilder.buildTo(builder)` — merges the registration
/// into the SerializersModuleBuilder.
pub(super) fn polymorphic_module_builder_build_to(vm: &mut Vm, args: &[JValue]) -> R {
    let polys = match payload(vm, args[0]) {
        Some(Native::SerializersModule { polys }) => polys.clone(),
        _ => Vec::new(),
    };
    require_payload!(mut vm, args[1] => Native::SerializersModule { polys: target });
    target.extend(polys);
    Ok(JValue::Null)
}

/// `SerializersModuleBuilder.build()` — yields the completed module.
pub(super) fn serializers_module_builder_build(vm: &mut Vm, args: &[JValue]) -> R {
    let polys = match payload(vm, args[0]) {
        Some(Native::SerializersModule { polys }) => polys.clone(),
        _ => Vec::new(),
    };
    alloc(
        vm,
        "Lkotlinx/serialization/modules/SerializersModule;",
        Native::SerializersModule { polys },
    )
}

/// `SerializersModuleKt.plus(a, b)` — folds the second module into the first.
pub(super) fn serializers_module_plus(vm: &mut Vm, args: &[JValue]) -> R {
    let mut polys = match payload(vm, args[0]) {
        Some(Native::SerializersModule { polys }) => polys.clone(),
        _ => Vec::new(),
    };
    if let Some(Native::SerializersModule { polys: more }) = payload(vm, args[1]) {
        polys.extend(more.clone());
    }
    alloc(
        vm,
        "Lkotlinx/serialization/modules/SerializersModule;",
        Native::SerializersModule { polys },
    )
}

/// `JsonBuilder.setSerializersModule(module)` — keeps the module on the
/// builder so `Json$default` can attach it to the resulting Json.
pub(super) fn json_builder_set_serializers_module(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(Native::JsonWithModule { module, .. }) = payload_mut(vm, args[0]) {
        *module = args[1];
    } else {
        return Err(npe(vm));
    }
    Ok(JValue::Null)
}

/// `PolymorphicSerializer.<init>(kclass, annotations)` — remembers the base.
pub(super) fn polymorphic_serializer_init(vm: &mut Vm, args: &[JValue]) -> R {
    initialize_receiver!(vm, args, Native::Polymorphic { base: args[1] })
}

/// `PolymorphicSerializer.getDescriptor()` — minimal base descriptor.
pub(super) fn polymorphic_get_descriptor(vm: &mut Vm, _args: &[JValue]) -> R {
    new_descriptor(vm, "Polymorphic".into())
}

/// Resolves a serializer object's descriptor name through the guest's
/// `getDescriptor()` (plugin generated serializers carry the serial name).
fn serializer_descriptor_name(vm: &mut Vm, serializer: JValue) -> Result<String, NatErr> {
    let JValue::Obj(_) = serializer else {
        return Ok(String::new());
    };
    let desc = vm
        .invoke_instance_slice(
            InvokeKind::Interface,
            serializer,
            "getDescriptor",
            "()Lkotlinx/serialization/descriptors/SerialDescriptor;",
            &[],
        )
        .map_err(nat_fatal)?;
    match payload(vm, desc) {
        Some(Native::SerialDescriptor { name, .. }) => Ok(name.clone()),
        _ => Ok(String::new()),
    }
}

/// `PolymorphicSerializer.deserialize(decoder)` — reads the "type"
/// discriminator and dispatches to the subtype serializer registered in the
/// Json's SerializersModule.
pub(super) fn polymorphic_deserialize(vm: &mut Vm, args: &[JValue]) -> R {
    let base = match payload(vm, args[0]) {
        Some(Native::Polymorphic { base }) => *base,
        _ => {
            return Err(nat_fatal(JvmError::Resolution(
                "polymorphic: no base class".into(),
            )));
        }
    };
    let (element, module) = match payload(vm, args[1]) {
        Some(Native::JsonDecoder {
            element, module, ..
        }) => (*element, *module),
        _ => {
            return Err(nat_fatal(JvmError::Resolution(
                "polymorphic: no decoder".into(),
            )));
        }
    };
    let discriminator = match payload(vm, element) {
        Some(Native::Json(JsonVal::Object(entries))) => entries
            .iter()
            .find(|(k, _)| k == "type")
            .and_then(|(_, v)| match v {
                JsonVal::Str(s) => Some(s.clone()),
                _ => None,
            }),
        _ => None,
    };
    let Some(discriminator) = discriminator else {
        return Err(nat_fatal(JvmError::Resolution(
            "polymorphic: no type discriminator".into(),
        )));
    };
    let Some(module) = module else {
        return Err(nat_fatal(JvmError::Resolution(format!(
            "polymorphic: no module for {discriminator}"
        ))));
    };
    let polys = match payload(vm, module) {
        Some(Native::SerializersModule { polys }) => polys.clone(),
        _ => Vec::new(),
    };
    let mut found = None;
    let mut fallback = None;
    let mut candidates = Vec::new();
    for (poly_base, subs, default) in polys {
        if poly_base == base {
            fallback = default;
            for (kclass, serializer) in subs {
                let name = serializer_descriptor_name(vm, serializer)?;
                candidates.push(name.clone());
                if name == discriminator {
                    found = Some((kclass, serializer));
                    break;
                }
            }
        }
    }
    let serializer = if let Some((_, serializer)) = found {
        serializer
    } else {
        let Some(default) = fallback else {
            return Err(nat_fatal(JvmError::Resolution(format!(
                "polymorphic: no subtype for {discriminator} (candidates: {})",
                candidates.join(",")
            ))));
        };
        let key = new_str(vm, &discriminator);
        invoke_function1(vm, default, key)?
    };
    run_serializer(vm, serializer, element, Some(module))
}
