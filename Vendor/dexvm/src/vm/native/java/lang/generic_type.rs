use super::class::{class_cop, class_get_superclass};
use crate::vm::native::*;

const VARIABLE: &str = "Llibcore/reflect/TypeVariableImpl;";
const GENERIC_ARRAY: &str = "Llibcore/reflect/GenericArrayTypeImpl;";
type Variables<'a> = Vec<(&'a str, JValue)>;

const PARAMETERIZED: &str = "Llibcore/reflect/ParameterizedTypeImpl;";
const WILDCARD: &str = "Llibcore/reflect/WildcardTypeImpl;";
const TYPE: &str = "Ljava/lang/reflect/Type;";

fn unsupported(vm: &mut Vm) -> NatErr {
    NatErr::Throw(vm.err_uoe("unsupported generic signature"))
}

fn class_type(vm: &mut Vm, desc: &str) -> R {
    let class = vm.ensure_class_by_desc(desc).map_err(nat_fatal)?;
    vm.class_obj(class).map_err(nat_fatal)
}

fn read_type(vm: &mut Vm, remaining: &mut &str, depth: usize, vars: &[(&str, JValue)]) -> R {
    if depth >= 32 {
        return Err(unsupported(vm));
    }
    if let Some(tail) = remaining.strip_prefix('T') {
        let (name, rest) = tail.split_once(';').ok_or_else(|| unsupported(vm))?;
        *remaining = rest;
        return vars
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, v)| *v)
            .ok_or_else(|| unsupported(vm));
    }
    let Some(rest) = remaining.strip_prefix('L') else {
        // Concrete array types are Class objects and have a normal DEX descriptor.
        if remaining.starts_with('[') {
            let component = remaining.trim_start_matches('[');
            let end = if component.starts_with('L') {
                component
                    .find(';')
                    .filter(|end| !component[..*end].contains('<'))
                    .map(|end| end + 1)
            } else if component.starts_with(['B', 'C', 'D', 'F', 'I', 'J', 'S', 'Z']) {
                Some(1)
            } else {
                None
            };
            if let Some(end) = end {
                let (desc, rest) = remaining.split_at(remaining.len() - component.len() + end);
                *remaining = rest;
                return class_type(vm, desc);
            }
            *remaining = &remaining[1..];
            let element = read_type(vm, remaining, depth + 1, vars)?;
            return alloc(vm, GENERIC_ARRAY, Native::GenericArrayType(element));
        }
        return Err(unsupported(vm));
    };
    *remaining = rest;
    let mut name = String::from("L");
    let mut owner = JValue::Null;
    loop {
        let end = remaining
            .find(['<', '.', ';'])
            .ok_or_else(|| unsupported(vm))?;
        if end == 0 {
            return Err(unsupported(vm));
        }
        let (part, rest) = remaining.split_at(end);
        name.push_str(part);
        *remaining = rest;
        let mut arguments = Vec::new();
        if let Some(rest) = remaining.strip_prefix('<') {
            *remaining = rest;
            while !remaining.starts_with('>') {
                arguments.push(read_argument(vm, remaining, depth + 1, vars)?);
            }
            *remaining = &remaining[1..];
        }
        let desc = format!("{name};");
        let raw = vm.ensure_class_by_desc(&desc).map_err(nat_fatal)?;
        let value = if arguments.is_empty() && owner.is_null() {
            vm.class_obj(raw).map_err(nat_fatal)?
        } else {
            alloc(
                vm,
                PARAMETERIZED,
                Native::ParameterizedType {
                    raw,
                    owner,
                    arguments,
                },
            )?
        };
        if let Some(rest) = remaining.strip_prefix('.') {
            *remaining = rest;
            owner = value;
            name.push('$');
        } else if let Some(rest) = remaining.strip_prefix(';') {
            *remaining = rest;
            return Ok(value);
        } else {
            return Err(unsupported(vm));
        }
    }
}

pub(super) fn signature_type(vm: &mut Vm, signature: &str) -> R {
    if signature.len() > 4096 {
        return Err(unsupported(vm));
    }
    read_type(vm, &mut signature.as_ref(), 0, &[])
}

fn read_argument(vm: &mut Vm, remaining: &mut &str, depth: usize, vars: &[(&str, JValue)]) -> R {
    let (upper, lower) = if let Some(rest) = remaining.strip_prefix('+') {
        *remaining = rest;
        (read_type(vm, remaining, depth, vars)?, None)
    } else if let Some(rest) = remaining.strip_prefix('-') {
        *remaining = rest;
        let lower = read_type(vm, remaining, depth, vars)?;
        (class_type(vm, "Ljava/lang/Object;")?, Some(lower))
    } else if let Some(rest) = remaining.strip_prefix('*') {
        *remaining = rest;
        (class_type(vm, "Ljava/lang/Object;")?, None)
    } else {
        return read_type(vm, remaining, depth, vars);
    };
    alloc(vm, WILDCARD, Native::WildcardType { upper, lower })
}

fn generic_superclass(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(ClassOrPrim::Class(class)) = class_cop(vm, args[0]) else {
        return Ok(JValue::Null);
    };
    if vm.classes[*class as usize].is_interface {
        return Ok(JValue::Null);
    }
    let Some(signature) = vm.generic_signature(*class) else {
        return class_get_superclass(vm, args);
    };
    if signature.len() > 4096 {
        return Err(unsupported(vm));
    }
    let (vars, mut superclass) = parameters(vm, &signature)?;
    read_type(vm, &mut superclass, 0, &vars)
}

// A bound can refer to its own declaration or a later variable. Allocate
// the declarations first, then resolve their bounds using those same objects.
fn parameters<'a>(vm: &mut Vm, signature: &'a str) -> Result<(Variables<'a>, &'a str), NatErr> {
    if signature.len() > 4096 {
        return Err(unsupported(vm));
    }
    let Some(mut tail) = signature.strip_prefix('<') else {
        return Ok((Vec::new(), signature));
    };
    let mut vars = Vec::new();
    let mut spans = Vec::new();
    while !tail.starts_with('>') {
        let (name, rest) = tail.split_once(':').ok_or_else(|| unsupported(vm))?;
        if name.is_empty() || name.contains(['<', '>', ';']) || vars.iter().any(|(n, _)| *n == name)
        {
            return Err(unsupported(vm));
        }
        let value = alloc(
            vm,
            VARIABLE,
            Native::TypeVariable {
                name: name.into(),
                bounds: Vec::new(),
            },
        )?;
        vars.push((name, value));
        tail = rest;
        let mut bounds = Vec::new();
        loop {
            if !tail.starts_with(':') {
                let mut nesting = 0usize;
                let end = tail
                    .bytes()
                    .position(|byte| match byte {
                        b'<' => {
                            nesting += 1;
                            false
                        }
                        b'>' => {
                            nesting = nesting.saturating_sub(1);
                            false
                        }
                        b';' => nesting == 0,
                        _ => false,
                    })
                    .ok_or_else(|| unsupported(vm))?
                    + 1;
                bounds.push(&tail[..end]);
                tail = &tail[end..];
            }
            let Some(next) = tail.strip_prefix(':') else {
                break;
            };
            tail = next;
        }
        spans.push(bounds);
    }
    for ((_, value), signature_bounds) in vars.iter().zip(spans) {
        let mut bounds = Vec::new();
        for mut span in signature_bounds {
            bounds.push(read_type(vm, &mut span, 0, &vars)?);
            if !span.is_empty() {
                return Err(unsupported(vm));
            }
        }
        let Some(Native::TypeVariable { bounds: target, .. }) = payload_mut(vm, *value) else {
            return Err(unsupported(vm));
        };
        *target = bounds;
    }
    Ok((vars, &tail[1..]))
}

fn type_parameters(vm: &mut Vm, args: &[JValue]) -> R {
    let signature = match class_cop(vm, args[0]) {
        Some(ClassOrPrim::Class(id)) => vm.generic_signature(*id),
        _ => None,
    };
    let (vars, _) = parameters(vm, signature.as_deref().unwrap_or_default())?;
    alloc_arr(vm, "Ljava/lang/reflect/TypeVariable;", vars.len(), || {
        ArrayData::Obj(vars.into_iter().map(|(_, v)| v).collect())
    })
}

fn component_type(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::GenericArrayType(component));
    Ok(*component)
}

fn read_interfaces(vm: &mut Vm, signature: &str) -> Result<Vec<JValue>, NatErr> {
    if signature.len() > 4096 {
        return Err(unsupported(vm));
    }
    let (vars, mut rest) = parameters(vm, signature)?;
    // The superclass is present even in an interface signature.
    read_type(vm, &mut rest, 0, &vars)?;
    let mut interfaces = Vec::new();
    while !rest.is_empty() {
        interfaces.push(read_type(vm, &mut rest, 0, &vars)?);
    }
    Ok(interfaces)
}

fn generic_interfaces(vm: &mut Vm, args: &[JValue]) -> R {
    let signature = match class_cop(vm, args[0]) {
        Some(ClassOrPrim::Class(class)) => vm.generic_signature(*class),
        _ => None,
    };
    let interfaces = match signature {
        Some(signature) => read_interfaces(vm, &signature)?,
        None => super::class::direct_interfaces(vm, args[0])?,
    };
    object_array(vm, TYPE, interfaces)
}

#[test]
fn interface_order_and_parameterized_arguments_survive_reflection() {
    let mut vm = Vm::shell(vec![], Box::new(std::io::sink()));
    let list = class_type(&mut vm, "Ljava/util/List;").unwrap();
    let serial = class_type(&mut vm, "Ljava/io/Serializable;").unwrap();
    let class = class_type(&mut vm, "Ljava/util/LinkedList;").unwrap();
    let direct = super::class::direct_interfaces(&mut vm, class).unwrap();
    assert_eq!(direct.len(), 4);
    assert_eq!(direct[0], list);
    assert_eq!(direct[3], serial);
    let signature = "<T:Ljava/lang/Object;>Ljava/lang/Object;Ljava/util/List<Ljava/lang/String;>;Ljava/io/Serializable;";
    let reflected = read_interfaces(&mut vm, signature).unwrap();
    assert_eq!(reflected.len(), 2);
    assert_eq!(reflected[1], serial);
    assert_eq!(raw_type(&mut vm, &reflected).unwrap(), list);
    let string = class_type(&mut vm, "Ljava/lang/String;").unwrap();
    let Some(Native::ParameterizedType { arguments, .. }) = payload(&vm, reflected[0]) else {
        panic!()
    };
    assert_eq!(arguments.as_slice(), &[string]);
    assert!(read_interfaces(&mut vm, "<T:Ljava/lang/Object;").is_err());
}

fn raw_type(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::ParameterizedType { raw, .. });
    vm.class_obj(*raw).map_err(nat_fatal)
}

fn lower_bounds(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::WildcardType { lower, .. });
    let lower = *lower;
    alloc_arr(vm, TYPE, usize::from(lower.is_some()), || {
        ArrayData::Obj(lower.into_iter().collect())
    })
}

#[test]
fn bounds_and_generic_arrays_keep_type_identity_across_collection() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let (vars, mut rest) =
        parameters(&mut vm, "<T:TU;U::Ljava/lang/Comparable<TU;>;>[TT;").unwrap();
    let array = read_type(&mut vm, &mut rest, 0, &vars).unwrap();
    vm.gc(&[array.as_obj()]);
    let first = component_type(&mut vm, &[array]).unwrap();
    assert_eq!(first, vars[0].1);
    let Some(Native::TypeVariable { bounds, name }) = payload(&vm, first) else {
        panic!()
    };
    assert_eq!(name, "T");
    assert_eq!(bounds.as_slice(), &[vars[1].1]);
    let Some(Native::TypeVariable { bounds, .. }) = payload(&vm, vars[1].1) else {
        panic!()
    };
    let Some(Native::ParameterizedType { arguments, .. }) = payload(&vm, bounds[0]) else {
        panic!()
    };
    assert_eq!(arguments.as_slice(), &[vars[1].1]);
    assert!(parameters(&mut vm, "<T:TX;>").is_err());
    assert!(parameters(&mut vm, "<T:Ljava/lang/Object;T:Ljava/lang/Object;>").is_err());
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/lang/Class;"] instance "getTypeParameters" "()[Ljava/lang/reflect/TypeVariable;" => rooted_native!(type_parameters);
    [VARIABLE]
        instance "getName" "()Ljava/lang/String;" => |vm, args| {
            require_payload!(vm, args[0] => Native::TypeVariable { name, .. });
            let name = name.clone();
            Ok(new_str(vm, &name))
        };
        instance "getBounds" "()[Ljava/lang/reflect/Type;" => |vm, args| {
            require_payload!(vm, args[0] => Native::TypeVariable { bounds, .. });
            let bounds = bounds.clone();
            object_array(vm, TYPE, bounds)
        };
    [GENERIC_ARRAY] instance "getGenericComponentType" "()Ljava/lang/reflect/Type;" => component_type;
    ["Ljava/lang/Class;"]
        instance "getGenericInterfaces" "()[Ljava/lang/reflect/Type;" => rooted_native!(generic_interfaces);
        instance "getGenericSuperclass" "()Ljava/lang/reflect/Type;" => rooted_native!(generic_superclass);
    [PARAMETERIZED]
        instance "getRawType" "()Ljava/lang/reflect/Type;" => raw_type;
        instance "getOwnerType" "()Ljava/lang/reflect/Type;" => getter!(ParameterizedType { owner, .. } => *owner);
        instance "getActualTypeArguments" "()[Ljava/lang/reflect/Type;" => |vm, args| {
            require_payload!(vm, args[0] => Native::ParameterizedType { arguments, .. });
            let arguments = arguments.clone();
            object_array(vm, TYPE, arguments)
        };
    [WILDCARD]
        instance "getUpperBounds" "()[Ljava/lang/reflect/Type;" => |vm, args| {
            require_payload!(vm, args[0] => Native::WildcardType { upper, .. });
            let upper = *upper;
            alloc_arr(vm, TYPE, 1, || ArrayData::Obj(vec![upper]))
        };
        instance "getLowerBounds" "()[Ljava/lang/reflect/Type;" => lower_bounds;
};
