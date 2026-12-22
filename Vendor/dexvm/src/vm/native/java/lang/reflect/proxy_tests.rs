use super::*;
use JValue::{Int, Null, Obj};

const PROXY: &str = "Ljava/lang/reflect/Proxy;";
const NEW: &str =
    "(Ljava/lang/ClassLoader;[Ljava/lang/Class;Ljava/lang/reflect/InvocationHandler;)Ljava/lang/Object;";

fn handler(vm: &mut Vm, callback: crate::vm::NativeFn) -> JValue {
    let name = "Lfixture/ProxyHandler;";
    let cid = vm.define_host_class(name).unwrap();
    let interface = vm
        .ensure_class_by_desc("Ljava/lang/reflect/InvocationHandler;")
        .unwrap();
    vm.classes[cid as usize].interfaces.push(interface);
    vm.register_platform_method(
        name,
        "invoke",
        "(Ljava/lang/Object;Ljava/lang/reflect/Method;[Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        callback,
    )
    .unwrap();
    Obj(vm.alloc_instance(cid).unwrap())
}

fn make(vm: &mut Vm, interfaces: &[&str], handler: JValue) -> Result<JValue, JvmError> {
    let list = interfaces
        .iter()
        .map(|name| {
            let id = vm.ensure_class_by_desc(name).unwrap();
            vm.class_obj(id).unwrap()
        })
        .collect();
    let array = object_array(vm, "Ljava/lang/Class;", list).unwrap();
    vm.invoke_static(PROXY, "newProxyInstance", NEW, vec![Null, array, handler])
}

#[test]
fn proxy_forwards_interface_and_object_calls_after_collection() {
    with_vm(|vm| {
        let first = handler(vm, |vm, args| {
            let method = executable(vm, args[2]).unwrap();
            let owner = vm.str_of(vm.classes[method.class as usize].descriptor);
            match vm.str_of(method.name) {
                "charAt" => {
                    assert_eq!(owner, "Ljava/lang/CharSequence;");
                    let Some(Native::Array(ArrayData::Obj(params))) = payload(vm, args[3]) else {
                        panic!()
                    };
                    assert_eq!(unbox_exact(vm, "I", params[0]), Some(Int(3)));
                    box_value::<u16>(vm, 65)
                }
                "length" => {
                    assert!(args[3].is_null_ref());
                    box_value::<i32>(vm, 4)
                }
                "toString" => {
                    assert_eq!(owner, "Ljava/lang/Object;");
                    Ok(vm.alloc_string("test"))
                }
                _ => panic!(),
            }
        });
        let name = "Ljava/lang/CharSequence;";
        let proxy = make(vm, &[name], first).unwrap();
        let second = Obj(vm.alloc_instance(vm.object_class(first).unwrap()).unwrap());
        let other = make(vm, &[name], second).unwrap();
        assert_eq!(vm.object_class(proxy), vm.object_class(other));
        let class = vm.object_class(proxy).unwrap();
        let seq = vm.ensure_class_by_desc(name).unwrap();
        assert!(vm.is_assignable(class, seq).unwrap());
        vm.gc(&[proxy.as_obj()]);
        assert_eq!(
            vm.invoke_static(
                PROXY,
                "getInvocationHandler",
                "(Ljava/lang/Object;)Ljava/lang/reflect/InvocationHandler;",
                vec![proxy]
            )
            .unwrap(),
            first
        );
        assert_eq!(
            vm.invoke_instance_slice(
                crate::vm::InvokeKind::Interface,
                proxy,
                "charAt",
                "(I)C",
                &[Int(3)]
            )
            .unwrap(),
            Int(65)
        );
        assert_eq!(inv_virt(vm, proxy, "length", "()I", &[]).unwrap(), Int(4));
        let string = inv_virt(vm, proxy, "toString", "()Ljava/lang/String;", &[]).unwrap();
        assert_eq!(jstr(vm, string).unwrap(), "test");
    });
}

fn thrown(vm: &Vm, result: R) -> String {
    let Err(NatErr::Throw(id)) = result else {
        panic!("expected guest exception: {result:?}")
    };
    vm.str_of(vm.classes[vm.object_class(Obj(id)).unwrap() as usize].descriptor)
        .to_owned()
}

#[test]
fn proxy_validates_interfaces_return_values_and_exceptions() {
    with_vm(|vm| {
        let h = handler(vm, |vm, args| {
            let method = executable(vm, args[2]).unwrap();
            match vm.str_of(method.name) {
                "run" | "close" => Err(ioe(vm, "test")),
                "toString" => Err(iae(vm, "guest")),
                "length" => Ok(Null),
                "charAt" => box_value::<i32>(vm, 0),
                _ => panic!(),
            }
        });
        let runnable = "Ljava/lang/Runnable;";
        for bad in [vec![runnable, runnable], vec!["Ljava/lang/String;"]] {
            assert!(matches!(make(vm, &bad, h), Err(JvmError::Uncaught(_))));
        }
        let proxy = make(
            vm,
            &[
                runnable,
                "Ljava/lang/CharSequence;",
                "Ljava/lang/AutoCloseable;",
            ],
            h,
        )
        .unwrap();
        for (name, sig, args, ex) in [
            ("length", "()I", vec![], "Ljava/lang/NullPointerException;"),
            (
                "charAt",
                "(I)C",
                vec![Int(0)],
                "Ljava/lang/ClassCastException;",
            ),
            (
                "toString",
                "()Ljava/lang/String;",
                vec![],
                "Ljava/lang/IllegalArgumentException;",
            ),
            ("close", "()V", vec![], "Ljava/io/IOException;"),
            (
                "run",
                "()V",
                vec![],
                "Ljava/lang/reflect/UndeclaredThrowableException;",
            ),
        ] {
            let result = inv_virt(vm, proxy, name, sig, &args);
            if name == "run" {
                let Err(NatErr::Throw(id)) = &result else {
                    panic!()
                };
                let cause = inv_virt(
                    vm,
                    Obj(*id),
                    "getUndeclaredThrowable",
                    "()Ljava/lang/Throwable;",
                    &[],
                )
                .unwrap();
                assert_eq!(
                    vm.object_class(cause).unwrap(),
                    vm.ensure_class_by_desc("Ljava/io/IOException;").unwrap()
                );
            }
            assert_eq!(thrown(vm, result), ex);
        }
    });
}

#[test]
fn proxy_forwards_declared_guest_interface_by_reflection() {
    let dex = include_bytes!("../../../../../../../../Tests/Fixtures/declared-annotation.dex");
    let mut ctx = crate::Context::new_with(dex, crate::SandboxOptions::allow_all()).unwrap();
    let vm = ctx.vm();
    let name = "Lapp/cloudstream/DeclaredAnnotationFixture$Mark;";
    let cid = vm.ensure_class_by_desc(name).unwrap();
    let cls = vm.class_obj(cid).unwrap();
    let loader = inv_virt(vm, cls, "getClassLoader", "()Ljava/lang/ClassLoader;", &[]).unwrap();
    let h = handler(vm, |vm, args| {
        let owner = inv_virt(vm, args[2], "getDeclaringClass", "()Ljava/lang/Class;", &[])?;
        let name = inv_virt(vm, owner, "getName", "()Ljava/lang/String;", &[])?;
        assert_eq!(
            jstr(vm, name)?,
            "app.cloudstream.DeclaredAnnotationFixture$Mark"
        );
        Ok(vm.alloc_string("guest"))
    });
    let interfaces = object_array(vm, "Ljava/lang/Class;", vec![cls]).unwrap();
    let proxy = vm
        .invoke_static(PROXY, "newProxyInstance", NEW, vec![loader, interfaces, h])
        .unwrap();
    let id = vm.object_class(proxy).unwrap();
    let generated = vm.class_obj(id).unwrap();
    for (class, expected) in [(cls, 0), (generated, 1)] {
        assert_eq!(
            vm.invoke_static(PROXY, "isProxyClass", "(Ljava/lang/Class;)Z", vec![class])
                .unwrap(),
            Int(expected)
        );
    }
    let val = vm.alloc_string("value");
    let params = object_array(vm, "Ljava/lang/Class;", vec![]).unwrap();
    let method = inv_virt(
        vm,
        cls,
        "getDeclaredMethod",
        "(Ljava/lang/String;[Ljava/lang/Class;)Ljava/lang/reflect/Method;",
        &[val, params],
    )
    .unwrap();
    let got = inv_virt(
        vm,
        method,
        "invoke",
        "(Ljava/lang/Object;[Ljava/lang/Object;)Ljava/lang/Object;",
        &[proxy, Null],
    )
    .unwrap();
    assert_eq!(jstr(vm, got).unwrap(), "guest");
}
