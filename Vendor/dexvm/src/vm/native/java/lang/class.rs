use crate::vm::native::*;

pub(crate) fn prim_class_obj(vm: &mut Vm, code: u8) -> JValue {
    vm.primitive_class_obj(code).unwrap_or(JValue::Null)
}

pub fn lazy_void_type(vm: &mut Vm) -> JValue {
    prim_class_obj(vm, b'V')
}
pub fn lazy_int_type(vm: &mut Vm) -> JValue {
    prim_class_obj(vm, b'I')
}
pub fn lazy_long_type(vm: &mut Vm) -> JValue {
    prim_class_obj(vm, b'J')
}
pub fn lazy_short_type(vm: &mut Vm) -> JValue {
    prim_class_obj(vm, b'S')
}
pub fn lazy_byte_type(vm: &mut Vm) -> JValue {
    prim_class_obj(vm, b'B')
}
pub fn lazy_char_type(vm: &mut Vm) -> JValue {
    prim_class_obj(vm, b'C')
}
pub fn lazy_bool_type(vm: &mut Vm) -> JValue {
    prim_class_obj(vm, b'Z')
}
pub fn lazy_float_type(vm: &mut Vm) -> JValue {
    prim_class_obj(vm, b'F')
}
pub fn lazy_double_type(vm: &mut Vm) -> JValue {
    prim_class_obj(vm, b'D')
}

// java.lang.Class host shims.

// java.lang.Class
// ---------------------------------------------------------------------------

pub(crate) fn desc_to_java_name(desc: &str) -> String {
    let mut dims = 0;
    let mut rest = desc;
    while let Some(r) = rest.strip_prefix('[') {
        dims += 1;
        rest = r;
    }
    let base = match rest {
        "B" => "byte".to_string(),
        "C" => "char".to_string(),
        "D" => "double".to_string(),
        "F" => "float".to_string(),
        "I" => "int".to_string(),
        "J" => "long".to_string(),
        "S" => "short".to_string(),
        "Z" => "boolean".to_string(),
        "V" => "void".to_string(),
        r if r.starts_with('L') => r
            .strip_prefix('L')
            .and_then(|r| r.strip_suffix(';'))
            .map(|r| r.replace('/', "."))
            .unwrap_or_else(|| r.to_string()),
        r => r.to_string(),
    };
    let mut s = base;
    for _ in 0..dims {
        s.push_str("[]");
    }
    s
}

pub(crate) fn prim_name(b: u8) -> String {
    match b {
        b'B' => "byte".to_string(),
        b'C' => "char".to_string(),
        b'D' => "double".to_string(),
        b'F' => "float".to_string(),
        b'I' => "int".to_string(),
        b'J' => "long".to_string(),
        b'S' => "short".to_string(),
        b'Z' => "boolean".to_string(),
        b'V' => "void".to_string(),
        _ => "unknown".to_string(),
    }
}

pub(crate) fn simple_name_of(desc: &str) -> String {
    let mut dims = 0;
    let mut rest = desc;
    while let Some(r) = rest.strip_prefix('[') {
        dims += 1;
        rest = r;
    }
    let base = if rest.len() == 1 {
        prim_name(rest.as_bytes()[0])
    } else if let Some(r) = rest.strip_prefix('L').and_then(|r| r.strip_suffix(';')) {
        let last = r.rsplit('/').next().unwrap_or(r);
        last.split('$').next().unwrap_or(last).to_string()
    } else {
        rest.to_string()
    };
    let mut s = base;
    for _ in 0..dims {
        s.push_str("[]");
    }
    s
}

pub(crate) fn class_cop(vm: &Vm, v: JValue) -> Option<&ClassOrPrim> {
    match payload(vm, v) {
        Some(Native::ClassObj(c)) => Some(c),
        _ => None,
    }
}

fn class_get_name<const CANONICAL: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(cop) = class_cop(vm, args[0]) else {
        return Err(npe(vm));
    };
    let name = match cop {
        ClassOrPrim::Class(c) => {
            let desc = vm.str_of(vm.classes[*c as usize].descriptor);
            if !CANONICAL && desc.starts_with('[') {
                desc.replace('/', ".")
            } else {
                desc_to_java_name(desc)
            }
        }
        ClassOrPrim::Primitive(b) => prim_name(*b),
    };
    Ok(new_str(vm, &name))
}

pub(crate) fn class_get_simple_name(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(cop) = class_cop(vm, args[0]) else {
        return Err(npe(vm));
    };
    let name = match cop {
        ClassOrPrim::Class(c) => {
            let desc = vm.str_of(vm.classes[*c as usize].descriptor);
            simple_name_of(desc)
        }
        ClassOrPrim::Primitive(b) => prim_name(*b),
    };
    Ok(new_str(vm, &name))
}

pub(crate) fn class_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(cop) = class_cop(vm, args[0]) else {
        return Err(npe(vm));
    };
    let name = match cop {
        ClassOrPrim::Class(c) => {
            let desc = vm.str_of(vm.classes[*c as usize].descriptor);
            desc_to_java_name(desc)
        }
        ClassOrPrim::Primitive(b) => prim_name(*b),
    };
    Ok(new_str(vm, &format!("class {name}")))
}

pub(crate) fn class_is_instance(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(ClassOrPrim::Class(target)) = class_cop(vm, args[0]) else {
        return Err(npe(vm));
    };
    let target = *target;
    let obj = args[1];
    if obj.is_null() {
        return Ok(JValue::Int(0));
    }
    let obj_class = obj_class(vm, obj.as_obj());
    let ok = vm.is_assignable(obj_class, target).map_err(nat_fatal)?;
    Ok(JValue::Int(i32::from(ok)))
}

pub(crate) fn class_is_array(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(cop) = class_cop(vm, args[0]) else {
        return Err(npe(vm));
    };
    let is_arr = matches!(cop, ClassOrPrim::Class(c) if vm.str_of(vm.classes[*c as usize].descriptor).starts_with('['));
    Ok(JValue::Int(i32::from(is_arr)))
}

pub(crate) fn class_is_primitive(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(cop) = class_cop(vm, args[0]) else {
        return Err(npe(vm));
    };
    Ok(JValue::Int(i32::from(matches!(
        cop,
        ClassOrPrim::Primitive(_)
    ))))
}

pub(crate) fn class_is_interface(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(cop) = class_cop(vm, args[0]) else {
        return Err(npe(vm));
    };
    let is_if = matches!(cop, ClassOrPrim::Class(c) if vm.classes[*c as usize].is_interface);
    Ok(JValue::Int(i32::from(is_if)))
}

pub(crate) fn class_get_component_type(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(cop) = class_cop(vm, args[0]) else {
        return Err(npe(vm));
    };
    match cop {
        ClassOrPrim::Class(c) => {
            let Some(e_desc) = vm
                .str_of(vm.classes[*c as usize].descriptor)
                .strip_prefix('[')
            else {
                return Ok(JValue::Null);
            };
            let e_desc = e_desc.to_owned();
            if e_desc.len() == 1 {
                return vm
                    .primitive_class_obj(e_desc.as_bytes()[0])
                    .map_err(nat_fatal);
            }
            let ec = vm.ensure_class_by_desc(&e_desc).map_err(nat_fatal)?;
            vm.class_obj(ec).map_err(nat_fatal)
        }
        ClassOrPrim::Primitive(_) => Ok(JValue::Null),
    }
}

pub(crate) fn class_get_superclass(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(ClassOrPrim::Class(c)) = class_cop(vm, args[0]) else {
        return Ok(JValue::Null);
    };
    match vm.classes[*c as usize].superclass {
        Some(s) => vm.class_obj(s).map_err(nat_fatal),
        None => Ok(JValue::Null),
    }
}

pub(crate) fn class_nesting(
    vm: &Vm,
    value: JValue,
) -> Result<Option<(u32, crate::dex::ClassNesting)>, NatErr> {
    let Some(ClassOrPrim::Class(class)) = class_cop(vm, value) else {
        return Ok(None);
    };
    let desc = vm.str_of(vm.classes[*class as usize].descriptor);
    let Some((dex_idx, def_idx)) = vm.class_location(desc) else {
        return Ok(None);
    };
    let dex = vm.dex_at(dex_idx);
    let nesting = dex
        .class_nesting(&dex.classes[def_idx])
        .map_err(|error| nat_fatal(JvmError::Resolution(error.to_string())))?;
    Ok(Some((dex_idx, nesting)))
}

fn class_get_declaring_class(vm: &mut Vm, args: &[JValue]) -> R {
    let Some((
        dex_idx,
        crate::dex::ClassNesting {
            enclosing_class: Some(declaring),
            has_name: Some(true),
            ..
        },
    )) = class_nesting(vm, args[0])?
    else {
        return Ok(JValue::Null);
    };
    let class = vm
        .ensure_class_by_type(dex_idx, declaring)
        .map_err(nat_fatal)?;
    vm.class_obj(class).map_err(nat_fatal)
}

fn class_get_enclosing_class(vm: &mut Vm, args: &[JValue]) -> R {
    let Some((dex_idx, nesting)) = class_nesting(vm, args[0])? else {
        return Ok(JValue::Null);
    };
    let owner = nesting.enclosing_class.or_else(|| {
        let (owner, _, _) = vm.dex_at(dex_idx).method_key(nesting.enclosing_method?)?;
        Some(owner)
    });
    let Some(owner) = owner else {
        return Ok(JValue::Null);
    };
    let class = vm.ensure_class_by_type(dex_idx, owner).map_err(nat_fatal)?;
    vm.class_obj(class).map_err(nat_fatal)
}

fn class_is_local(vm: &mut Vm, args: &[JValue]) -> R {
    let result = class_nesting(vm, args[0])?.is_some_and(|(_, nesting)| {
        nesting.enclosing_method.is_some() && nesting.has_name == Some(true)
    });
    Ok(JValue::Int(i32::from(result)))
}

pub(crate) fn class_cast(vm: &mut Vm, args: &[JValue]) -> R {
    let obj = args[1];
    if obj.is_null() {
        return Ok(JValue::Null);
    }
    let Some(ClassOrPrim::Class(target)) = class_cop(vm, args[0]) else {
        return Ok(obj);
    };
    let obj_class = obj_class(vm, obj.as_obj());
    let target = *target;
    let ok = vm.is_assignable(obj_class, target).map_err(nat_fatal)?;
    if ok {
        Ok(obj)
    } else {
        let target_name = {
            let desc = vm.str_of(vm.classes[target as usize].descriptor);
            desc_to_java_name(desc)
        };
        Err(cce(vm, format!("cannot cast to {target_name}")))
    }
}

pub(crate) fn class_get_class_loader(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(vm, "Ljava/lang/ClassLoader;")
}

pub(crate) fn class_for_name(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[0])?;
    // Class.forName takes binary names. An array class also requires its
    // element class to exist, but must not run the element initializer.
    let element = name.trim_start_matches('[');
    let dimensions = name.len() - element.len();
    let missing =
        |vm: &mut Vm| guest_exception(vm, "Ljava/lang/ClassNotFoundException;", name.as_str());
    if name.contains('/') || dimensions > 255 || element.contains('[') || element.is_empty() {
        return Err(missing(vm));
    }
    let desc = if dimensions == 0 {
        if name.contains(';') {
            return Err(missing(vm));
        }
        format!("L{};", name.replace('.', "/"))
    } else {
        if let Some(binary) = element.strip_prefix('L').and_then(|s| s.strip_suffix(';')) {
            if binary.is_empty() || binary.contains(';') {
                return Err(missing(vm));
            }
            let component = element.replace('.', "/");
            match vm.check_class_linkage(&component) {
                Ok(_) => {}
                Err(JvmError::MissingClass(_)) => return Err(missing(vm)),
                Err(error) => return Err(nat_fatal(error)),
            }
        } else if !matches!(element, "Z" | "B" | "S" | "C" | "I" | "J" | "F" | "D") {
            return Err(missing(vm));
        }
        name.replace('.', "/")
    };
    let class = match vm.check_class_linkage(&desc) {
        Ok(class) => class,
        Err(JvmError::MissingClass(_)) => return Err(missing(vm)),
        Err(error) => return Err(nat_fatal(error)),
    };
    if args.len() == 1 || args[1].as_int() != 0 {
        vm.ensure_class_initialized(class).map_err(nat_fatal)?;
    }
    vm.class_obj(class).map_err(nat_fatal)
}
pub(crate) fn class_is_assignable_from(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(ClassOrPrim::Class(target)) = class_cop(vm, args[0]) else {
        return Ok(JValue::Int(0));
    };
    let Some(ClassOrPrim::Class(src)) = class_cop(vm, args[1]) else {
        return Ok(JValue::Int(0));
    };
    let ok = vm.is_assignable(*src, *target).map_err(nat_fatal)?;
    Ok(JValue::Int(i32::from(ok)))
}

/// Resolve a classpath resource embedded in the extension APK.
fn class_resource_key(vm: &mut Vm, args: &[JValue]) -> Result<String, NatErr> {
    let path = jstr(vm, args[1])?;
    if let Some(absolute) = path.strip_prefix('/') {
        return Ok(absolute.to_string());
    }
    let Some(ClassOrPrim::Class(class_id)) = class_cop(vm, args[0]) else {
        return Err(npe(vm));
    };
    let descriptor = vm.str_of(vm.classes[*class_id as usize].descriptor);
    let package = descriptor
        .strip_prefix('L')
        .and_then(|name| name.rsplit_once('/'));
    Ok(match package {
        Some((package, _)) => format!("{package}/{path}"),
        None => path,
    })
}

pub(crate) fn class_get_resource(vm: &mut Vm, args: &[JValue]) -> R {
    let key = class_resource_key(vm, args)?;
    if !vm.contains_resource(&key) {
        return Ok(JValue::Null);
    }
    alloc(
        vm,
        "Ljava/net/URL;",
        Native::URI(format!("resource:/{key}")),
    )
}

pub(crate) fn class_get_resource_as_stream(vm: &mut Vm, args: &[JValue]) -> R {
    let key = class_resource_key(vm, args)?;
    let Some(bytes) = vm.read_resource(&key).map_err(nat_fatal)? else {
        return Ok(JValue::Null);
    };
    byte_input(vm, bytes.into())
}

pub(super) fn direct_interfaces(vm: &mut Vm, receiver: JValue) -> Result<Vec<JValue>, NatErr> {
    let ids = match class_cop(vm, receiver) {
        Some(ClassOrPrim::Primitive(_)) => return Ok(Vec::new()),
        Some(ClassOrPrim::Class(id)) => {
            let class = &vm.classes[*id as usize];
            if vm.str_of(class.descriptor).starts_with('[') {
                vec![
                    vm.ensure_class_by_desc("Ljava/lang/Cloneable;")
                        .map_err(nat_fatal)?,
                    vm.ensure_class_by_desc("Ljava/io/Serializable;")
                        .map_err(nat_fatal)?,
                ]
            } else {
                class.interfaces.clone()
            }
        }
        None => return Err(npe(vm)),
    };
    ids.into_iter()
        .map(|id| vm.class_obj(id).map_err(nat_fatal))
        .collect()
}

pub(crate) fn class_get_interfaces(vm: &mut Vm, args: &[JValue]) -> R {
    let interfaces = direct_interfaces(vm, args[0])?;
    object_array(vm, "Ljava/lang/Class;", interfaces)
}

pub(crate) fn class_get_enum_constants(vm: &mut Vm, args: &[JValue]) -> R {
    let class_id = match class_cop(vm, args[0]) {
        Some(ClassOrPrim::Class(id)) => *id,
        _ => return Ok(JValue::Null),
    };
    if vm.classes[class_id as usize].access_flags & 0x4000 == 0 {
        return Ok(JValue::Null);
    }
    let desc = vm
        .str_of(vm.classes[class_id as usize].descriptor)
        .to_string();
    let value = vm
        .invoke_static(&desc, "values", &format!("()[{desc}"), vec![])
        .map_err(NatErr::Fatal)?;
    require_payload!(vm, value => Native::Array(array));
    let array = array.clone();
    let array_class = vm.arena.objects[value.as_obj() as usize].class;
    Ok(JValue::Obj(vm.arena.alloc(
        array_class,
        vec![],
        Some(Native::Array(array)),
    )))
}

// ---------------------------------------------------------------------------

/// Native methods for Ljava/lang/Class;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/lang/Class;"]
        instance "getEnumConstants" "()[Ljava/lang/Object;" => class_get_enum_constants;
        instance "getName" "()Ljava/lang/String;" => class_get_name::<false>;
        instance "getSimpleName" "()Ljava/lang/String;" => class_get_simple_name;
        instance "getCanonicalName" "()Ljava/lang/String;" => class_get_name::<true>;
        instance "toString" "()Ljava/lang/String;" => class_to_string;
        instance "isInstance" "(Ljava/lang/Object;)Z" => class_is_instance;
        instance "isArray" "()Z" => class_is_array;
        instance "isPrimitive" "()Z" => class_is_primitive;
        instance "isInterface" "()Z" => class_is_interface;
        instance "getComponentType" "()Ljava/lang/Class;" => class_get_component_type;
        instance "getSuperclass" "()Ljava/lang/Class;" => class_get_superclass;
        instance "getDeclaringClass" "()Ljava/lang/Class;" => class_get_declaring_class;
        instance "getEnclosingClass" "()Ljava/lang/Class;" => class_get_enclosing_class;
        instance "isAnonymousClass" "()Z" => |vm, args| {
            let result = class_nesting(vm, args[0])?.is_some_and(|(_, nesting)| nesting.has_name == Some(false));
            Ok(JValue::Int(i32::from(result)))
        };
        instance "isLocalClass" "()Z" => class_is_local;
        instance "cast" "(Ljava/lang/Object;)Ljava/lang/Object;" => class_cast;
        instance "desiredAssertionStatus" "()Z" => return_int::<0>;
        instance "getClassLoader" "()Ljava/lang/ClassLoader;" => class_get_class_loader;
        instance "getModifiers" "()I" => return_int::<0>;
        instance "isAssignableFrom" "(Ljava/lang/Class;)Z" => class_is_assignable_from;
        instance "getInterfaces" "()[Ljava/lang/Class;" => rooted_native!(class_get_interfaces);
        static "forName" "(Ljava/lang/String;)Ljava/lang/Class;" => class_for_name;
        static "forName" "(Ljava/lang/String;ZLjava/lang/ClassLoader;)Ljava/lang/Class;" => class_for_name;
        instance "getResource" "(Ljava/lang/String;)Ljava/net/URL;" => class_get_resource;
        instance "getResourceAsStream" "(Ljava/lang/String;)Ljava/io/InputStream;" => class_get_resource_as_stream;
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn for_name_throws_class_not_found_for_a_missing_class() {
        let dex = crate::test_fixture();
        let mut context = crate::Context::new(&dex).unwrap();
        let vm = context.vm();
        let name = vm.alloc_string("example.OptionalClass");
        let result = vm.invoke_static(
            "Ljava/lang/Class;",
            "forName",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            vec![name],
        );
        let Err(JvmError::Uncaught(exception)) = result else {
            panic!("expected a Java exception, got {result:?}");
        };
        let class = vm.arena.objects[exception as usize].class;
        assert_eq!(vm.class_desc_str(class), "java.lang.ClassNotFoundException");
    }
}

#[test]
fn class_for_name_requires_binary_names() {
    with_vm(|vm| {
        for name in [
            "int",
            "void",
            "int[]",
            "java.lang.String[]",
            "java/lang/String",
        ] {
            let input = vm.alloc_string(name);
            assert!(
                matches!(class_for_name(vm, &[input]), Err(NatErr::Throw(_))),
                "{name}"
            );
        }
        for (binary, canonical) in [
            ("[I", "int[]"),
            ("[[Ljava.lang.String;", "java.lang.String[][]"),
        ] {
            let input = vm.alloc_string(binary);
            let class = class_for_name(vm, &[input]).unwrap();
            let name = class_get_name::<false>(vm, &[class]).unwrap();
            let readable = class_get_name::<true>(vm, &[class]).unwrap();
            assert_eq!(peek_str(vm, name), Some(binary));
            assert_eq!(peek_str(vm, readable), Some(canonical));
        }
        let array = vm.alloc_string("[Ljava.lang.String;");
        let expected = vm.ensure_class_by_desc("[Ljava/lang/String;").unwrap();
        assert_eq!(
            class_for_name(vm, &[array]).unwrap(),
            vm.class_obj(expected).unwrap()
        );
    });
}
