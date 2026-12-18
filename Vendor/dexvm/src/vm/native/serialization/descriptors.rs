//! Serial descriptor metadata and generated-field lookup.

use super::*;

pub(super) fn descriptor_push_annotation(vm: &mut Vm, args: &[JValue]) -> R {
    // Capture the annotation object (e.g. @ProtoNumber(n)) on the most
    // recently added element — the protobuf decoder reads these to map wire
    // field numbers back to descriptor indexes.
    let anno = args.get(1).copied().unwrap_or(JValue::Null);
    if let Some(Native::SerialDescriptor {
        element_annotations,
        ..
    }) = payload_mut(vm, args[0])
    {
        if let Some(last) = element_annotations.last_mut() {
            last.push(anno);
        }
    }
    Ok(JValue::Null)
}

pub(super) fn object_members(vm: &Vm, element: JValue) -> &[(String, JsonVal)] {
    match payload(vm, element) {
        Some(Native::Json(JsonVal::Object(m))) => m,
        _ => &[],
    }
}

pub(super) fn member_by_index(
    vm: &Vm,
    element: JValue,
    descriptor: JValue,
    index: i32,
) -> Option<&JsonVal> {
    let Native::SerialDescriptor { elements, .. } = payload(vm, descriptor)? else {
        return None;
    };
    let name = elements.get(index as usize)?;
    object_members(vm, element)
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value)
}

/// `PluginGeneratedSerialDescriptor.<init>(serialName, previous, count)`.
pub(crate) fn descriptor_init(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1]).unwrap_or_default();
    let desc = descriptor_payload(name);
    require_payload!(mut vm, args[0] => n);
    *n = desc;
    Ok(JValue::Null)
}

/// `PluginGeneratedSerialDescriptor.addElement(name, isInline)`.
pub(crate) fn descriptor_add_element(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1]).unwrap_or_default();
    require_payload!(mut vm, args[0] => Native::SerialDescriptor { elements, element_annotations, .. });
    elements.push(name);
    // Keep the parallel per-element annotation list in sync so a following
    // `pushAnnotation` lands on this element.
    element_annotations.push(Vec::new());
    Ok(JValue::Null)
}

/// `getElementName(descriptor, index)`.
pub(crate) fn descriptor_get_element_name(vm: &mut Vm, args: &[JValue]) -> R {
    let index = int_of(vm, args[1]);
    let name = match payload(vm, args[0]) {
        Some(Native::SerialDescriptor { elements, .. }) => {
            elements.get(index as usize).cloned().unwrap_or_default()
        }
        _ => String::new(),
    };
    Ok(new_str(vm, &name))
}

/// `getElementsCount(descriptor)`.
pub(crate) fn descriptor_get_elements_count(vm: &mut Vm, args: &[JValue]) -> R {
    let n = match payload(vm, args[0]) {
        Some(Native::SerialDescriptor { elements, .. }) => elements.len(),
        _ => 0,
    };
    Ok(JValue::Int(n as i32))
}

/// `getSerialName(descriptor)`.
pub(crate) fn descriptor_get_serial_name(vm: &mut Vm, args: &[JValue]) -> R {
    let name = match payload(vm, args[0]) {
        Some(Native::SerialDescriptor { name, .. }) => name.clone(),
        _ => String::new(),
    };
    Ok(new_str(vm, &name))
}

fn descriptor_payload(name: String) -> Native {
    Native::SerialDescriptor {
        name,
        elements: Vec::new(),
        element_annotations: Vec::new(),
    }
}

pub(super) fn new_descriptor(vm: &mut Vm, name: String) -> R {
    alloc(
        vm,
        "Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;",
        descriptor_payload(name),
    )
}

// Generated serializers populate either descriptor with subsequent addElement calls.
pub(super) fn named_descriptor(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[0]).unwrap_or_default();
    new_descriptor(vm, name)
}

/// `InlineClassDescriptor.<init>(name, serializer)`.
pub(super) fn inline_class_descriptor_init(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1]).unwrap_or_default();
    initialize_receiver!(vm, args, descriptor_payload(name))
}

/// `InlineClassDescriptor.addElement(name, isInline)`.
pub(super) fn inline_class_descriptor_add_element(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1]).unwrap_or_default();
    require_payload!(mut vm, args[0] => Native::SerialDescriptor { elements, .. });
    elements.push(name);
    Ok(JValue::Null)
}
