//! java.lang.ClassLoader access to resources embedded in the input APK.

use crate::vm::native::*;

fn get_resource_as_stream(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1])?;
    let name = name.trim_start_matches('/');
    let Some(bytes) = vm.read_resource(name).map_err(nat_fatal)? else {
        return Ok(JValue::Null);
    };
    byte_input(vm, bytes.into())
}

// Only resolve classes from the current VM and its linked platform facades.
// Loading a class does not execute its static initializer.
fn load_class(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1])?;
    if name.is_empty() || name.contains(['/', ';', '[']) {
        return Err(guest_exception(
            vm,
            "Ljava/lang/ClassNotFoundException;",
            name,
        ));
    }
    let desc = format!("L{};", name.replace('.', "/"));
    match vm.ensure_class_by_desc(&desc) {
        Ok(class) => vm.class_obj(class).map_err(nat_fatal),
        Err(JvmError::MissingClass(_)) => Err(guest_exception(
            vm,
            "Ljava/lang/ClassNotFoundException;",
            name,
        )),
        Err(error) => Err(nat_fatal(error)),
    }
}

#[test]
fn loader_resolves_linked_classes_and_reports_unknown_names() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let loader = class_get_class_loader(&mut vm, &[]).unwrap();
    let name = vm.alloc_string("java.lang.String");
    let id = vm.ensure_class_by_desc("Ljava/lang/String;").unwrap();
    let state = vm.classes[id as usize].clinit_state;
    let value = vm
        .invoke_virtual_args(
            loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            vec![name],
        )
        .unwrap();
    assert_eq!(vm.classes[id as usize].clinit_state, state);
    assert_eq!(value, vm.class_obj(id).unwrap());
    let missing = vm.alloc_string("example.DoesNotExist");
    assert!(matches!(
        load_class(&mut vm, &[loader, missing]),
        Err(NatErr::Throw(_))
    ));
}

fn protection_domain(vm: &mut Vm, a: &[JValue]) -> R {
    let owned = match payload(vm, a[0]) {
        Some(Native::ClassObj(ClassOrPrim::Class(class))) => {
            let name = vm
                .str_of(vm.classes[*class as usize].descriptor)
                .trim_start_matches('[');
            vm.class_location(name)
                .is_some_and(|(dex, _)| vm.resources.owns_dex(dex))
        }
        Some(Native::ClassObj(ClassOrPrim::Primitive(_))) => false,
        _ => return Err(npe(vm)),
    };
    alloc(
        vm,
        "Ljava/security/ProtectionDomain;",
        Native::GuestDomain(owned),
    )
}

fn code_source(vm: &mut Vm, a: &[JValue]) -> R {
    match payload(vm, a[0]) {
        Some(Native::GuestDomain(true)) => {
            alloc(vm, "Ljava/security/CodeSource;", Native::GuestCodeSource)
        }
        Some(Native::GuestDomain(false)) => Ok(JValue::Null),
        _ => Err(npe(vm)),
    }
}

fn location(vm: &mut Vm, a: &[JValue]) -> R {
    if !matches!(payload(vm, a[0]), Some(Native::GuestCodeSource)) {
        return Err(npe(vm));
    }
    let url = format!("file:{}", crate::archive::APPLICATION_PATH);
    alloc(vm, "Ljava/net/URL;", Native::URI(url))
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/lang/Class;"] instance "getProtectionDomain" "()Ljava/security/ProtectionDomain;" => protection_domain;
    ["Ljava/security/ProtectionDomain;"] instance "getCodeSource" "()Ljava/security/CodeSource;" => code_source;
    ["Ljava/security/CodeSource;"] instance "getLocation" "()Ljava/net/URL;" => location;
    ["Ljava/lang/ClassLoader;"]
        instance "loadClass" ["(Ljava/lang/String;)Ljava/lang/Class;", "(Ljava/lang/String;Z)Ljava/lang/Class;"] => load_class;
        instance "getResourceAsStream" "(Ljava/lang/String;)Ljava/io/InputStream;" => get_resource_as_stream;
};
