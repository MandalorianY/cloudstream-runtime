//! Minimal java.lang.reflect: `Field` payloads from `Class.getDeclaredField`,
//! with `AccessibleObject.setAccessible` and `Field.set/get`. Host-owned
//! shim classes keep no instance fields, so field writes there are accepted
//! and exposed through the corresponding natives; real DEX classes get strict
//! NoSuchFieldException semantics.

use crate::vm::native::*;

mod fields;
mod proxy;
#[cfg(test)]
mod proxy_tests;
use fields::{
    accessible_override, class_get_declared_fields, class_get_field, class_get_fields,
    field_annotation, field_declared_annotations, field_declaring_class, field_generic_type,
    field_metadata, field_type, primitive_field, Primitive,
};
pub(crate) use fields::{
    accessible_set_accessible, class_get_declared_field, field_get, field_set,
};

mod members;
use members::{
    class_get_declared_constructor, constructor_modifiers, declared_constructors, declared_methods,
    enclosing_executable, executable, executable_declared_annotations, executable_flag,
    executable_is_var_args, find_method, method_name, parameter_types, public_constructor,
    public_constructors, public_methods, reflected_type,
};

mod arrays;
use arrays::{array_get, array_new_instance, reflected_array};

mod invocation;
#[cfg(test)]
use invocation::invocation_target;
use invocation::{
    allocate_serializable_guest, box_reflection_value, constructor_new_instance, method_invoke,
};

#[test]
fn reflective_get_boxes_filled_chars_and_preserves_references() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let chars = alloc_arr(&mut vm, "C", 2, || ArrayData::Char(vec![0; 2])).unwrap();
    vm.invoke_static(
        "Ljava/util/Arrays;",
        "fill",
        "([CC)V",
        vec![chars, JValue::Int(0xd800)],
    )
    .unwrap();
    let get = |vm: &mut Vm, array, index| {
        vm.invoke_static(
            "Ljava/lang/reflect/Array;",
            "get",
            "(Ljava/lang/Object;I)Ljava/lang/Object;",
            vec![array, JValue::Int(index)],
        )
    };
    let boxed = get(&mut vm, chars, 1).unwrap();
    assert!(matches!(payload(&vm, boxed), Some(Native::CharBox(0xd800))));
    let refs = alloc_arr(&mut vm, "Ljava/lang/Object;", 2, || {
        ArrayData::Obj(vec![boxed, JValue::Null])
    })
    .unwrap();
    assert_eq!(get(&mut vm, refs, 0).unwrap().as_obj(), boxed.as_obj());
    assert!(get(&mut vm, refs, 1).unwrap().is_null_ref());
    for (array, index) in [(chars, -1), (chars, 2), (boxed, 0), (JValue::Null, 0)] {
        assert!(get(&mut vm, array, index).is_err());
    }
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/lang/Class;"]
        instance "getMethods" "()[Ljava/lang/reflect/Method;" => rooted_native!(public_methods);
        instance "getConstructor" "([Ljava/lang/Class;)Ljava/lang/reflect/Constructor;" => rooted_native!(public_constructor);
        instance "getField" "(Ljava/lang/String;)Ljava/lang/reflect/Field;" => rooted_native!(class_get_field);
    ["Ljava/lang/reflect/Proxy;"]
        static "newProxyInstance" "(Ljava/lang/ClassLoader;[Ljava/lang/Class;Ljava/lang/reflect/InvocationHandler;)Ljava/lang/Object;" => rooted_native!(proxy::new_proxy);
        static "isProxyClass" "(Ljava/lang/Class;)Z" => proxy::is_proxy_class;
        static "getInvocationHandler" "(Ljava/lang/Object;)Ljava/lang/reflect/InvocationHandler;" => proxy::get_handler;
    ["Ljava/lang/reflect/UndeclaredThrowableException;"]
        instance "getUndeclaredThrowable" "()Ljava/lang/Throwable;" => super::throwable::throwable_get_cause;
    ["Ljava/lang/reflect/InvocationTargetException;"]
        instance "getTargetException" "()Ljava/lang/Throwable;" => super::throwable::throwable_get_cause;
    ["Ljava/lang/reflect/Field;"]
        instance "getBoolean" "(Ljava/lang/Object;)Z" => |vm,a| primitive_field(vm,a,Primitive::Boolean);
        instance "getInt" "(Ljava/lang/Object;)I" => |vm,a| primitive_field(vm,a,Primitive::Int);
        instance "getLong" "(Ljava/lang/Object;)J" => |vm,a| primitive_field(vm,a,Primitive::Long);
        instance "setBoolean" "(Ljava/lang/Object;Z)V" => |vm,a| primitive_field(vm,a,Primitive::Boolean);
        instance "setLong" "(Ljava/lang/Object;J)V" => |vm,a| primitive_field(vm,a,Primitive::Long);
    ["Ljava/lang/reflect/AccessibleObject;"] instance "isAccessible" "()Z" => accessible_override;
    ["Ljava/lang/Class;"] instance "getDeclaredFields" "()[Ljava/lang/reflect/Field;" => rooted_native!(class_get_declared_fields);
    ["Ljava/lang/reflect/Field;"]
        instance "getType" "()Ljava/lang/Class;" => field_type;
        instance "getGenericType" "()Ljava/lang/reflect/Type;" => rooted_native!(field_generic_type);
        instance "getModifiers" "()I" => |vm, args| Ok(JValue::Int(field_metadata(vm, args[0])?.modifiers as i32));
        instance "isSynthetic" "()Z" => |vm, args| {
            let modifiers = field_metadata(vm, args[0])?.modifiers;
            Ok(JValue::Int(i32::from(modifiers & crate::vm::class::ACC_SYNTHETIC != 0)))
        };
        instance "getAnnotation" "(Ljava/lang/Class;)Ljava/lang/annotation/Annotation;" => rooted_native!(field_annotation);
        instance "getDeclaredAnnotations" "()[Ljava/lang/annotation/Annotation;" => rooted_native!(field_declared_annotations);
        instance "getAnnotations" "()[Ljava/lang/annotation/Annotation;" => rooted_native!(field_declared_annotations);
        instance "getDeclaringClass" "()Ljava/lang/Class;" => field_declaring_class;
    ["Ljava/lang/Class;"]
        instance "getMethod" "(Ljava/lang/String;[Ljava/lang/Class;)Ljava/lang/reflect/Method;" => |vm, args| find_method(vm, args, false);
        instance "getDeclaredMethod" "(Ljava/lang/String;[Ljava/lang/Class;)Ljava/lang/reflect/Method;" =>
            |vm, args| find_method(vm, args, true);
        instance "getDeclaredMethods" "()[Ljava/lang/reflect/Method;" => rooted_native!(declared_methods);
        instance "getEnclosingMethod" "()Ljava/lang/reflect/Method;" => |vm, args| enclosing_executable(vm, args, false);
        instance "getEnclosingConstructor" "()Ljava/lang/reflect/Constructor;" => |vm, args| enclosing_executable(vm, args, true);
    ["Ljava/lang/reflect/Method;"]
        instance "getName" "()Ljava/lang/String;" => method_name;
        instance "getDeclaredAnnotations" "()[Ljava/lang/annotation/Annotation;" => rooted_native!(executable_declared_annotations);
        instance "getAnnotations" "()[Ljava/lang/annotation/Annotation;" => rooted_native!(executable_declared_annotations);
        instance "isSynthetic" "()Z" => |vm, args| executable_flag(vm, args, crate::vm::class::ACC_SYNTHETIC);
        instance "isBridge" "()Z" => |vm, args| executable_flag(vm, args, 0x40);
        instance "getDeclaringClass" "()Ljava/lang/Class;" => |vm, args| {
            let Some(method) = executable(vm, args[0]) else { return Err(npe(vm)); };
            vm.class_obj(method.class).map_err(nat_fatal)
        };
        instance "getModifiers" "()I" => |vm, args| {
            let Some(method) = executable(vm, args[0]) else { return Err(npe(vm)); };
            Ok(JValue::Int(method.access_flags as i32))
        };
        instance "getReturnType" "()Ljava/lang/Class;" => |vm, args| {
            let Some(method) = executable(vm, args[0]) else { return Err(npe(vm)); };
            reflected_type(vm, method.ret)
        };
        instance "getParameterTypes" "()[Ljava/lang/Class;" => rooted_native!(parameter_types);
        instance "invoke" "(Ljava/lang/Object;[Ljava/lang/Object;)Ljava/lang/Object;" => rooted_native!(method_invoke);
    ["Ljava/io/ObjectInputStream;"]
        static "newInstance" "(Ljava/lang/Class;Ljava/lang/Class;)Ljava/lang/Object;" => rooted_native!(allocate_serializable_guest);
    ["Ljava/lang/Class;"] instance "getFields" "()[Ljava/lang/reflect/Field;" => class_get_fields;
    ["Ljava/lang/reflect/Field;"]
        instance "getName" "()Ljava/lang/String;" => |vm, args| {
            let name = require_payload!(vm, args[0] => Native::Field { name, .. } => vm.str_of(*name).to_string());
            Ok(new_str(vm, &name))
        };
    ["Ljava/lang/reflect/Modifier;"]
        static "isPublic" "(I)Z" => |vm, args| Ok(JValue::Int(i32::from(int_of(vm, args[0]) & 1 != 0)));
        static "isPrivate" "(I)Z" => |vm, args| Ok(JValue::Int(i32::from(int_of(vm, args[0]) & 2 != 0)));
        static "isProtected" "(I)Z" => |vm, args| Ok(JValue::Int(i32::from(int_of(vm, args[0]) & 4 != 0)));
        static "isStatic" "(I)Z" => |vm, args| Ok(JValue::Int(i32::from(int_of(vm, args[0]) & 8 != 0)));
        static "isFinal" "(I)Z" => |vm, args| Ok(JValue::Int(i32::from(int_of(vm, args[0]) & 16 != 0)));
        static "isSynchronized" "(I)Z" => |vm, args| Ok(JValue::Int(i32::from(int_of(vm, args[0]) & 32 != 0)));
        static "isVolatile" "(I)Z" => |vm, args| Ok(JValue::Int(i32::from(int_of(vm, args[0]) & 64 != 0)));
        static "isTransient" "(I)Z" => |vm, args| Ok(JValue::Int(i32::from(int_of(vm, args[0]) & 128 != 0)));
        static "isNative" "(I)Z" => |vm, args| Ok(JValue::Int(i32::from(int_of(vm, args[0]) & 256 != 0)));
        static "isInterface" "(I)Z" => |vm, args| Ok(JValue::Int(i32::from(int_of(vm, args[0]) & 512 != 0)));
        static "isAbstract" "(I)Z" => |vm, args| Ok(JValue::Int(i32::from(int_of(vm, args[0]) & 1024 != 0)));
        static "isStrict" "(I)Z" => |vm, args| Ok(JValue::Int(i32::from(int_of(vm, args[0]) & 2048 != 0)));
    ["Ljava/lang/Class;"]
        instance "getDeclaredConstructor" "([Ljava/lang/Class;)Ljava/lang/reflect/Constructor;" => class_get_declared_constructor;
    ["Ljava/lang/reflect/Constructor;"]
        instance "getModifiers" "()I" => constructor_modifiers;
        instance "getDeclaredAnnotations" "()[Ljava/lang/annotation/Annotation;" => rooted_native!(executable_declared_annotations);
        instance "getAnnotations" "()[Ljava/lang/annotation/Annotation;" => rooted_native!(executable_declared_annotations);
        instance "newInstance" "([Ljava/lang/Object;)Ljava/lang/Object;" => constructor_new_instance;
    ["Ljava/lang/reflect/Array;"] static "newInstance" "(Ljava/lang/Class;I)Ljava/lang/Object;" => array_new_instance;
    ["Ljava/lang/Class;"] instance "getDeclaredField" "(Ljava/lang/String;)Ljava/lang/reflect/Field;" => class_get_declared_field;
    ["Ljava/lang/reflect/AccessibleObject;"] instance "setAccessible" ["(Z)V", "(Z)Z"] => accessible_set_accessible;
    ["Ljava/lang/reflect/Field;"]
        instance "set" "(Ljava/lang/Object;Ljava/lang/Object;)V" => field_set;
        instance "get" "(Ljava/lang/Object;)Ljava/lang/Object;" => field_get;
    ["Ljava/lang/Class;"]
        instance "getConstructors" "()[Ljava/lang/reflect/Constructor;" => public_constructors;
        instance "getDeclaredConstructors" "()[Ljava/lang/reflect/Constructor;" => declared_constructors;
    ["Ljava/lang/reflect/Constructor;"]
        instance "getParameterTypes" "()[Ljava/lang/Class;" => rooted_native!(parameter_types);
        instance "isVarArgs" "()Z" => executable_is_var_args;
    ["Ljava/lang/reflect/Method;"] instance "isVarArgs" "()Z" => executable_is_var_args;
    // Annotation queries are declarative metadata; host shims carry none.
    ["Ljava/lang/reflect/AccessibleObject;"] instance "isAnnotationPresent" "(Ljava/lang/Class;)Z" => return_int::<0>;
    ["Ljava/lang/reflect/Method;"]
        instance "isAnnotationPresent" "(Ljava/lang/Class;)Z" => return_int::<0>;
        instance "getAnnotation" "(Ljava/lang/Class;)Ljava/lang/annotation/Annotation;" => return_void;
    ["Ljava/lang/reflect/AccessibleObject;"] static "setAccessible" "([Ljava/lang/reflect/AccessibleObject;Z)V" => return_void;
    ["Ljava/lang/reflect/Array;"]
        static "get" "(Ljava/lang/Object;I)Ljava/lang/Object;" => array_get;
        static "getLength" "(Ljava/lang/Object;)I" => |vm, args| Ok(JValue::Int(reflected_array(vm, args[0], ArrayData::len)? as i32));
};

#[test]
fn public_lookup_filters_nonpublic_members_and_preserves_throwable_target() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let cid = vm.ensure_class_by_desc("Ljava/lang/Object;").unwrap();
    let object = vm.class_obj(cid).unwrap();
    let constructor = vm.classes[cid as usize]
        .methods
        .iter()
        .position(|m| vm.str_of(m.name) == "<init>" && m.args.is_empty())
        .unwrap();
    vm.classes[cid as usize].methods[constructor].access_flags |= 1;
    public_constructor(&mut vm, &[object, JValue::Null]).unwrap();
    vm.classes[cid as usize].methods[constructor].access_flags &= !1;
    assert!(public_constructor(&mut vm, &[object, JValue::Null]).is_err());
    let name = vm.intern("member");
    let ty = vm.intern("I");
    vm.classes[cid as usize].instance_fields.push((name, ty, 1));
    let key = vm.alloc_string("member");
    class_get_field(&mut vm, &[object, key]).unwrap();
    vm.classes[cid as usize]
        .instance_fields
        .last_mut()
        .unwrap()
        .2 = 2;
    assert!(class_get_field(&mut vm, &[object, key]).is_err());
    let method = vm.classes[cid as usize]
        .methods
        .iter()
        .position(|m| vm.str_of(m.name) == "toString")
        .unwrap();
    vm.classes[cid as usize].methods[method].access_flags |= 1;
    let methods = public_methods(&mut vm, &[object]).unwrap();
    let Some(Native::Array(ArrayData::Obj(values))) = payload(&vm, methods) else {
        panic!()
    };
    assert!(values.iter().any(|v| matches!(payload(&vm, *v), Some(Native::ReflectMethod { slot, .. }) if *slot as usize == method)));
    let cause = vm.err_iae("cause");
    let NatErr::Throw(id) = invocation_target(&mut vm, cause) else {
        panic!()
    };
    assert_eq!(
        vm.invoke_virtual_args(
            JValue::Obj(id),
            "getTargetException",
            "()Ljava/lang/Throwable;",
            vec![]
        )
        .unwrap(),
        JValue::Obj(cause)
    );
}

#[cfg(test)]
mod primitive_tests;
