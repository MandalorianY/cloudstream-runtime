use super::*;
use JValue::{Int, Long, Null, Obj};

fn field(vm: &mut Vm, class: &str, name: &str) -> JValue {
    let cid = vm.ensure_class_by_desc(class).unwrap();
    let receiver = vm.class_obj(cid).unwrap();
    let key = vm.alloc_string(name);
    let field = inv_virt(
        vm,
        receiver,
        "getDeclaredField",
        "(Ljava/lang/String;)Ljava/lang/reflect/Field;",
        &[key],
    )
    .unwrap();
    inv_virt(vm, field, "setAccessible", "(Z)V", &[Int(1)]).unwrap();
    field
}

const GET: &str = "(Ljava/lang/Object;)J";
const PUT: &str = "(Ljava/lang/Object;J)V";
const PUT_BOOL: &str = "(Ljava/lang/Object;Z)V";

#[test]
fn compatibility_primitive_fields_preserve_width_and_declaring_slot() {
    let dex = include_bytes!("../../../../../../../../Tests/Fixtures/runtime-fixture.dex");
    let mut ctx = crate::Context::new_with(dex, crate::SandboxOptions::allow_all()).unwrap();
    let vm = ctx.vm();
    let owner = "Lapp/cloudstream/RuntimeFixture;";
    let target = field(vm, owner, "unsetLong");
    for value in [i64::MAX, i64::MIN, 0] {
        inv_virt(vm, target, "setLong", PUT, &[Null, Long(value)]).unwrap();
        assert_eq!(
            inv_virt(vm, target, "getLong", GET, &[Null]).unwrap(),
            Long(value)
        );
    }
    let other = field(vm, owner, "unsetDouble");
    inv_virt(vm, other, "setLong", PUT, &[Null, Long(42)]).unwrap();
    let class_desc = vm.intern(owner);
    let name = vm.intern("unsetDouble");
    let ty = vm.intern("D");
    assert_eq!(
        vm.static_field_get(crate::vm::FieldRef {
            class_desc,
            name,
            ty
        })
        .unwrap(),
        JValue::Double(42.0)
    );
    assert!(inv_virt(vm, other, "getLong", GET, &[Null]).is_err());
    let child = "Lapp/cloudstream/RuntimeFixture$Child;";
    let cid = vm.ensure_class_by_desc(child).unwrap();
    let receiver = Obj(vm.alloc_instance(cid).unwrap());
    inv_virt(vm, receiver, "<init>", "()V", &[]).unwrap();
    for (class, expected) in [("Lapp/cloudstream/RuntimeFixture$Parent;", 11), (child, 29)] {
        let f = field(vm, class, "value");
        assert_eq!(
            inv_virt(vm, f, "getLong", GET, &[receiver]).unwrap(),
            Long(expected)
        );
        assert!(inv_virt(vm, f, "setLong", PUT, &[receiver, Long(1)]).is_err());
        assert!(inv_virt(vm, f, "setBoolean", PUT_BOOL, &[receiver, Int(1)]).is_err());
    }
}

#[test]
fn compatibility_boolean_fields_check_receiver_and_type() {
    let dex =
        include_bytes!("../../../../../../../../Tests/Fixtures/extension-settings-fixture.dex");
    let mut ctx = crate::Context::new_with(dex, crate::SandboxOptions::allow_all()).unwrap();
    let vm = ctx.vm();
    let owner = "Lapp/cloudstream/GenericSettingsFixture$NamedState;";
    let target = field(vm, owner, "enabled");
    let class = vm.ensure_class_by_desc(owner).unwrap();
    let value = Obj(vm.alloc_instance(class).unwrap());
    for flag in [1, 0] {
        inv_virt(vm, target, "setBoolean", PUT_BOOL, &[value, Int(flag)]).unwrap();
        assert_eq!(
            inv_virt(vm, target, "getBoolean", "(Ljava/lang/Object;)Z", &[value]).unwrap(),
            Int(flag)
        );
    }
    assert!(inv_virt(vm, target, "getLong", GET, &[value]).is_err());
    let wrong = vm.alloc_string("wrong");
    for receiver in [wrong, Null] {
        assert!(inv_virt(vm, target, "setBoolean", PUT_BOOL, &[receiver, Int(1)]).is_err());
    }
}
