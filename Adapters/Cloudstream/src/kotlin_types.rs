//! Kotlin type creation using genuine class and type-argument metadata.
use dexvm::vm::error::JvmError;
use dexvm::vm::object::{ClassOrPrim, Native};
use dexvm::vm::value::JValue;
use dexvm::vm::{NatErr, NativeEntry, Vm};
fn invalid() -> NatErr {
    NatErr::Fatal(JvmError::Resolution(
        "unsupported Kotlin type metadata".into(),
    ))
}
fn create(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let classifier = match args[0] {
        JValue::Obj(id) => match &vm.arena.objects[id as usize].native {
            Some(Native::ClassObj(ClassOrPrim::Class(cid))) => {
                vm.str_of(vm.classes[*cid as usize].descriptor).to_string()
            }
            Some(Native::ClassObj(ClassOrPrim::Primitive(c))) => (*c as char).to_string(),
            _ => return Err(invalid()),
        },
        _ => return Err(invalid()),
    };
    let parameters = match args[1] {
        JValue::Obj(id) => match &vm.arena.objects[id as usize].native {
            Some(Native::List(items)) => items.clone(),
            _ => return Err(invalid()),
        },
        _ => return Err(invalid()),
    };
    let mut descriptor = classifier;
    if !parameters.is_empty() {
        let mut types = String::new();
        for value in parameters {
            match value {
                JValue::Obj(id) => match &vm.arena.objects[id as usize].native {
                    Some(Native::Type { desc }) => types.push_str(desc),
                    _ => return Err(invalid()),
                },
                _ => return Err(invalid()),
            }
        }
        if !descriptor.ends_with(';') {
            return Err(invalid());
        }
        descriptor.pop();
        descriptor.push('<');
        descriptor.push_str(&types);
        descriptor.push_str(">;");
    }
    if !args[2].is_zero() {
        descriptor.push('?');
    }
    let cid = vm
        .ensure_class_by_desc("Lkotlin/reflect/KType;")
        .map_err(NatErr::Fatal)?;
    Ok(JValue::Obj(vm.arena.alloc(
        cid,
        vec![],
        Some(Native::Type { desc: descriptor }),
    )))
}
fn create_default(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let mut values = args[..4].to_vec();
    let mask = args[4].as_int();
    for (index, bit) in [(1, 1), (3, 4)] {
        if mask & bit != 0 {
            let cid = vm
                .ensure_class_by_desc("Ljava/util/ArrayList;")
                .map_err(NatErr::Fatal)?;
            values[index] = JValue::Obj(vm.arena.alloc(cid, vec![], Some(Native::List(vec![]))));
        }
    }
    if mask & 2 != 0 {
        values[2] = JValue::Int(0);
    }
    create(vm, &values)
}
fn serializer(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let desc = match args[0] {
        JValue::Obj(id) => match &vm.arena.objects[id as usize].native {
            Some(Native::ClassObj(ClassOrPrim::Class(cid))) => {
                vm.str_of(vm.classes[*cid as usize].descriptor).to_string()
            }
            Some(Native::ClassObj(ClassOrPrim::Primitive(code))) => (*code as char).to_string(),
            Some(Native::Type { desc }) => desc.clone(),
            _ => return Err(invalid()),
        },
        _ => return Err(invalid()),
    };
    let generated = format!("{}$$serializer;", desc.trim_end_matches(';'));
    if vm.class_location(&generated).is_none() {
        return Err(NatErr::Throw(vm.throwable_of(
            "Lkotlinx/serialization/SerializationException;",
            "No generated serializer registered for type",
        )));
    }
    let cid = vm.ensure_class_by_desc(&generated).map_err(NatErr::Fatal)?;
    let class = vm.intern(&generated);
    let name = vm.intern("INSTANCE");
    let ty = vm.intern(&generated);
    vm.ensure_class_initialized(cid).map_err(NatErr::Fatal)?;
    vm.static_field_get(dexvm::vm::FieldRef {
        class_desc: class,
        name,
        ty,
    })
    .map_err(NatErr::Fatal)
}
fn serializer_or_null(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    match serializer(vm, args) {
        Err(NatErr::Throw(_)) => Ok(JValue::Null),
        other => other,
    }
}
fn contextual(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    match args[0] {
        JValue::Obj(id) => match &vm.arena.objects[id as usize].native {
            Some(Native::SerializersModule { .. }) | Some(Native::Opaque) => Ok(JValue::Null),
            _ => Err(invalid()),
        },
        _ => Err(invalid()),
    }
}
fn reference(_vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    Ok(args[0])
}
pub const TABLE:&[NativeEntry]=&[
 NativeEntry{class:"Lkotlin/jvm/internal/Reflection;",name:"mutableProperty1",sig:"(Lkotlin/jvm/internal/MutablePropertyReference1;)Lkotlin/reflect/KMutableProperty1;",instance:false,f:reference},
 NativeEntry{class:"Lkotlin/jvm/internal/Reflection;",name:"property1",sig:"(Lkotlin/jvm/internal/PropertyReference1;)Lkotlin/reflect/KProperty1;",instance:false,f:reference},
 NativeEntry{class:"Lkotlinx/serialization/SerializersKt;",name:"serializerOrNull",sig:"(Lkotlin/reflect/KClass;)Lkotlinx/serialization/KSerializer;",instance:false,f:serializer_or_null},
 NativeEntry{class:"Lkotlinx/serialization/SerializersKt;",name:"serializer",sig:"(Lkotlin/reflect/KType;)Lkotlinx/serialization/KSerializer;",instance:false,f:serializer},
 NativeEntry{class:"Lkotlinx/serialization/modules/SerializersModule;",name:"getContextual$default",sig:"(Lkotlinx/serialization/modules/SerializersModule;Lkotlin/reflect/KClass;Ljava/util/List;ILjava/lang/Object;)Lkotlinx/serialization/KSerializer;",instance:false,f:contextual},
 NativeEntry{class:"Lkotlin/reflect/full/KClassifiers;",name:"createType$default",sig:"(Lkotlin/reflect/KClassifier;Ljava/util/List;ZLjava/util/List;ILjava/lang/Object;)Lkotlin/reflect/KType;",instance:false,f:create_default},
 NativeEntry{class:"Lkotlin/reflect/full/KClassifiers;",name:"createType",sig:"(Lkotlin/reflect/KClassifier;Ljava/util/List;ZLjava/util/List;)Lkotlin/reflect/KType;",instance:false,f:create},
];
