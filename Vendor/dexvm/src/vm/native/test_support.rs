use super::*;

pub(super) fn with_vm<T>(test: impl FnOnce(&mut Vm) -> T) -> T {
    let data = crate::test_fixture();
    let mut context = crate::Context::new_with(&data, crate::SandboxOptions::allow_all()).unwrap();
    test(context.vm())
}

/// Materialize through the same lazy static field path as guest bytecode.
pub(crate) fn singleton(vm: &mut Vm, class: &str, name: &str) -> JValue {
    let class_desc = vm.intern(class);
    let field = crate::vm::FieldRef {
        name: vm.intern(name),
        ty: class_desc,
        class_desc,
    };
    let value = vm.static_field_get(field).unwrap();
    assert!(!value.is_null_ref());
    assert_eq!(vm.static_field_get(field).unwrap(), value);
    value
}

pub(crate) fn s(vm: &mut Vm, text: &str) -> JValue {
    vm.alloc_string(text)
}

pub(crate) fn int_of(value: JValue) -> i32 {
    match value {
        JValue::Int(i) => i,
        other => panic!("expected int, got {other:?}"),
    }
}

pub(crate) fn bool_of(value: JValue) -> bool {
    int_of(value) != 0
}

// Finish the native call before borrowing the VM to decode the result.
macro_rules! s_of {
    ($vm:expr, $call:expr) => {{
        let result = $call.unwrap();
        jstr($vm, result).unwrap()
    }};
}
pub(crate) use s_of;

// Apple adds raster shims; smaller feature sets intentionally expose fewer APIs.
#[cfg(all(
    vm_graphics,
    vm_crypto,
    feature = "java",
    feature = "kotlin",
    feature = "android",
    feature = "okhttp",
    feature = "jsoup",
    feature = "injekt",
    feature = "serialization",
    feature = "proto",
    feature = "rx",
    feature = "quickjs"
))]
#[test]
fn apple_registry_contract() {
    use crate::vm::class::{ShimValue, SHIM_CLASSES};
    use sha2::{Digest, Sha256};
    use std::fmt::Write;

    fn fingerprint(text: String) -> String {
        Sha256::digest(text)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    // Order matters for overloaded and repeated declarations. Never hash
    // function addresses: they are not stable across builds.
    let mut keys = String::new();
    for entry in native_tables().into_iter().flatten() {
        writeln!(
            keys,
            "{} {} {} {}",
            entry.class, entry.name, entry.sig, entry.instance
        )
        .unwrap();
    }
    assert_eq!(keys.lines().count(), 5204);
    assert_eq!(
        fingerprint(keys),
        "7b36e07192880245ccfd02161d8d722cada79626d51e601777e3cfc561c4341b"
    );

    let mut classes = String::new();
    for class in SHIM_CLASSES {
        writeln!(
            classes,
            "{} {:?} {:?} {} {:?}",
            class.desc, class.super_desc, class.interfaces, class.flags, class.instance_fields
        )
        .unwrap();
        for field in class.statics {
            write!(classes, "{} {} ", field.name, field.ty).unwrap();
            match field.value {
                ShimValue::Const(value) => writeln!(classes, "{value:?}"),
                ShimValue::EnumOrdinal(index) => writeln!(classes, "enum {index}"),
                ShimValue::Lazy(_) => writeln!(classes, "lazy"),
            }
            .unwrap();
        }
    }
    assert_eq!(SHIM_CLASSES.len(), 1142);
    assert_eq!(
        fingerprint(classes),
        "721f3a409f210de9a23d8279e301c0b42bdaa52af09864c1f646f3386fc6222d"
    );
}

#[test]
fn byte_windows_preserve_consumed_ranges() {
    let bytes = std::rc::Rc::new(vec![1, 2, 3]);
    let mut pos = 0;
    let first = super::ByteWindow::take(&bytes, &mut pos, 2);
    assert_eq!(
        super::ByteWindow::take(&bytes, &mut pos, usize::MAX).slice(),
        &[3]
    );
    assert_eq!(pos, bytes.len());
    assert!(super::ByteWindow::take(&bytes, &mut pos, 1)
        .slice()
        .is_empty());
    assert_eq!(first.slice(), &[1, 2]);
}

#[test]
fn typed_adapters_distinguish_strings_sequences_and_missing_slots() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let builder = alloc(
        &mut vm,
        "Ljava/lang/StringBuilder;",
        Native::StringBuilder("ab".into()),
    )
    .unwrap();
    let text = vm.alloc_string("c");
    let join: NativeFn = typed!(|a: seq, b: str| format!("{a}{b}"));
    let result = join(&mut vm, &[builder, text, JValue::Null]).unwrap();
    assert_eq!(peek_str(&vm, result), Some("abc"));
    assert!(join(&mut vm, &[text, builder]).is_err());
    assert!(join(&mut vm, &[text]).is_err());
    assert!(join(&mut vm, &[JValue::Null, text]).is_err());
}

#[test]
fn typed_adapters_preserve_numeric_width_and_boolean_rules() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let boxed = box_value(&mut vm, i64::MAX).unwrap();
    let read: NativeFn = typed!(|x: i64| x);
    assert_eq!(read(&mut vm, &[boxed]).unwrap(), JValue::Long(i64::MAX));
    let flag: NativeFn = typed!(|x: bool| x);
    assert_eq!(
        flag(&mut vm, &[JValue::Long(1 << 32)]).unwrap(),
        JValue::Int(1)
    );
    let round = vm.invoke_static(
        "Ljava/lang/Math;",
        "round",
        "(D)J",
        vec![JValue::Double(f64::NAN)],
    );
    assert_eq!(round.unwrap(), JValue::Long(0));
}
