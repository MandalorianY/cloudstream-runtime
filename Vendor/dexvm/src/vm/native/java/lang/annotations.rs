use super::class::class_cop;
use crate::dex::{Annotation, EncodedValue};
use crate::vm::native::*;

fn class_annotation(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(ClassOrPrim::Class(class)) = class_cop(vm, args[0]) else {
        return Ok(JValue::Null);
    };
    let Some(ClassOrPrim::Class(annotation)) = class_cop(vm, args[1]) else {
        return Err(npe(vm));
    };
    let (class, annotation) = (*class, *annotation);
    let Some((dex_idx, def_idx)) =
        vm.class_location(vm.str_of(vm.classes[class as usize].descriptor))
    else {
        return Ok(JValue::Null);
    };
    let annotation_type = vm
        .str_of(vm.classes[annotation as usize].descriptor)
        .to_owned();
    let dex = vm.dex_at(dex_idx);
    let elements = dex
        .class_annotation(&dex.classes[def_idx], &annotation_type, 1)
        .map_err(|error| nat_fatal(JvmError::Resolution(error.to_string())))?;
    let Some(elements) = elements else {
        return Ok(JValue::Null);
    };
    make_annotation(vm, annotation, dex_idx, elements)
}

const ACC_ANNOTATION: u32 = 0x2000;
const ANNOTATION: &str = "Ljava/lang/annotation/Annotation;";

fn declared_annotations(vm: &mut Vm, args: &[JValue]) -> R {
    let descriptor = match class_cop(vm, args[0]) {
        Some(ClassOrPrim::Class(class)) => vm.str_of(vm.classes[*class as usize].descriptor),
        _ => "",
    };
    let Some((dex_idx, def_idx)) = vm.class_location(descriptor) else {
        return alloc_empty_arr(vm, ANNOTATION);
    };
    let dex = vm.dex_at(dex_idx);
    let annotations = dex
        .declared_runtime_annotations(&dex.classes[def_idx])
        .map_err(|error| nat_fatal(JvmError::Resolution(error.to_string())))?;
    annotation_array(vm, dex_idx, annotations)
}

pub(super) fn annotation_array(vm: &mut Vm, dex_idx: u32, annotations: Vec<Annotation>) -> R {
    let mut result = Vec::with_capacity(annotations.len());
    for elements in annotations {
        let class = vm
            .ensure_class_by_type(dex_idx, elements.type_idx)
            .map_err(nat_fatal)?;
        result.push(make_annotation(vm, class, dex_idx, elements)?);
    }
    alloc_arr(vm, ANNOTATION, result.len(), || ArrayData::Obj(result))
}

fn is_annotation(vm: &mut Vm, args: &[JValue]) -> R {
    let matches = match class_cop(vm, args[0]) {
        Some(ClassOrPrim::Class(class)) => {
            vm.classes[*class as usize].access_flags & ACC_ANNOTATION != 0
        }
        _ => false,
    };
    Ok(JValue::Int(i32::from(matches)))
}

fn annotation_type(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::ReflectAnnotation { .. });
    let class = vm.object_class(args[0]).ok_or_else(|| npe(vm))?;
    vm.class_obj(class).map_err(nat_fatal)
}

pub(super) fn make_annotation(vm: &mut Vm, class: u32, dex_idx: u32, elements: Annotation) -> R {
    let annotation = &vm.classes[class as usize];
    if annotation.access_flags & ACC_ANNOTATION == 0 || !annotation.is_interface {
        return Err(iae(vm, "annotation interface required"));
    }
    let descriptor = vm.str_of(annotation.descriptor).to_owned();
    let methods: Vec<_> = annotation
        .dispatch
        .values()
        .map(|&slot| &annotation.methods[slot as usize])
        .filter(|method| {
            method.args.is_empty()
                && !method.static_method
                && method.native_key.is_none()
                && method.access_flags & crate::vm::class::ACC_ABSTRACT != 0
                && vm.str_of(method.name) != "<init>"
                && vm.str_of(method.name) != "<clinit>"
        })
        .map(|method| {
            (
                vm.str_of(method.name).to_owned(),
                vm.str_of(method.sig).to_owned(),
            )
        })
        .collect();
    for (name, signature) in methods {
        vm.register_platform_method(
            &descriptor,
            &name,
            &signature,
            true,
            rooted_native!(annotation_value),
        )
        .map_err(nat_fatal)?;
    }
    alloc(
        vm,
        &descriptor,
        Native::ReflectAnnotation {
            dex: dex_idx,
            elements,
        },
    )
}

fn annotation_value(vm: &mut Vm, args: &[JValue]) -> R {
    let Some((_, name, signature)) = vm.native_method() else {
        return Err(npe(vm));
    };
    let name = vm.str_of(name);
    require_payload!(vm, args[0] => Native::ReflectAnnotation { dex, elements });
    let dex_idx = *dex;
    let value = elements
        .elements
        .iter()
        .find(|(key, _)| vm.dex_at(dex_idx).strings.get(*key as usize) == Some(name))
        .map(|(_, value)| value.clone());
    let (dex_idx, value) = match value {
        Some(value) => (dex_idx, value),
        None => {
            default_value(vm, args[0], name)?.ok_or_else(|| iae(vm, "annotation member missing"))?
        }
    };
    let descriptor = vm.str_of(signature).trim_start_matches("()").to_owned();
    convert_value(vm, dex_idx, &descriptor, &value)
}

fn default_value(
    vm: &Vm,
    object: JValue,
    name: &str,
) -> Result<Option<(u32, EncodedValue)>, NatErr> {
    let Some(class) = vm.object_class(object) else {
        return Ok(None);
    };
    let desc = vm.str_of(vm.classes[class as usize].descriptor);
    let Some((dex_idx, def_idx)) = vm.class_location(desc) else {
        return Ok(None);
    };
    let dex = vm.dex_at(dex_idx);
    let annotation = dex
        .class_annotation(
            &dex.classes[def_idx],
            "Ldalvik/annotation/AnnotationDefault;",
            2,
        )
        .map_err(|error| nat_fatal(JvmError::Resolution(error.to_string())))?;
    let value = annotation
        .into_iter()
        .flat_map(|annotation| annotation.elements)
        .find_map(|(_, value)| {
            let EncodedValue::Annotation(annotation) = value else {
                return None;
            };
            annotation
                .elements
                .into_iter()
                .find(|(key, _)| dex.strings.get(*key as usize) == Some(name))
                .map(|(_, value)| value)
        });
    Ok(value.map(|value| (dex_idx, value)))
}

fn convert_value(vm: &mut Vm, dex_idx: u32, descriptor: &str, value: &EncodedValue) -> R {
    match value {
        EncodedValue::Array(items) => {
            let element = descriptor
                .strip_prefix('[')
                .ok_or_else(|| iae(vm, "annotation array type mismatch"))?;
            vm.check_array_allocation(element, items.len())
                .map_err(nat_fatal)?;
            let mut array = ArrayData::new(element, items.len());
            for (index, value) in items.iter().enumerate() {
                let value = convert_value(vm, dex_idx, element, value)?;
                let matches = match element {
                    "B" | "C" | "I" | "S" | "Z" => matches!(value, JValue::Int(_)),
                    "J" => matches!(value, JValue::Long(_)),
                    "D" => matches!(value, JValue::Double(_)),
                    "F" => matches!(value, JValue::Float(_)),
                    _ => matches!(value, JValue::Obj(_)),
                };
                if !matches {
                    return Err(iae(vm, "annotation array element type mismatch"));
                }
                array.set(index, value);
            }
            alloc_arr(vm, element, items.len(), || array)
        }
        EncodedValue::Annotation(elements) => {
            let class = vm
                .ensure_class_by_type(dex_idx, elements.type_idx)
                .map_err(nat_fatal)?;
            make_annotation(vm, class, dex_idx, elements.clone())
        }
        EncodedValue::String(_)
        | EncodedValue::Type(_)
        | EncodedValue::Bool(_)
        | EncodedValue::Byte(_)
        | EncodedValue::Short(_)
        | EncodedValue::Char(_)
        | EncodedValue::Int(_)
        | EncodedValue::Long(_)
        | EncodedValue::Float(_)
        | EncodedValue::Double(_) => vm.enc_to_value(value, dex_idx, 0).map_err(nat_fatal),
        _ => Err(NatErr::Throw(vm.err_uoe("unsupported annotation value"))),
    }
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/lang/Class;"]
        instance "getAnnotation" "(Ljava/lang/Class;)Ljava/lang/annotation/Annotation;" => rooted_native!(class_annotation);
        instance "getDeclaredAnnotations" "()[Ljava/lang/annotation/Annotation;" => rooted_native!(declared_annotations);
        instance "isAnnotation" "()Z" => is_annotation;
    [ANNOTATION] instance "annotationType" "()Ljava/lang/Class;" => annotation_type;
};

#[test]
fn declared_class_annotations_preserve_runtime_visibility_and_type() {
    let dex = include_bytes!("../../../../../../../Tests/Fixtures/declared-annotation.dex");
    let mut context = crate::Context::new_with(dex, crate::SandboxOptions::allow_all()).unwrap();
    assert_eq!(
        context
            .call("Lapp/cloudstream/DeclaredAnnotationFixture;", "run", &[])
            .unwrap(),
        JValue::Int(1)
    );
}
