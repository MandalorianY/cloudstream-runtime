//! java.lang.System host shims.

use crate::permission::Permission;
use crate::vm::native::*;

// java.lang.System / java.io.PrintStream
// ---------------------------------------------------------------------------

pub(crate) fn sys_current_time_millis(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Long(now_millis()))
}

pub(crate) fn sys_nano_time(vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Long(
        vm.monotonic_origin
            .elapsed()
            .as_nanos()
            .min(i64::MAX as u128) as i64,
    ))
}

pub(crate) fn runtime_available_processors(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Int(
        std::thread::available_parallelism().map_or(1, |n| n.get() as i32),
    ))
}

// Conservative virtual capacity hint used by guest cache sizing. This does not
// report physical device capacity and is not an allocation enforcement limit.
pub(crate) fn runtime_max_memory(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Long(64 * 1024 * 1024))
}

pub(crate) fn sys_arraycopy(vm: &mut Vm, args: &[JValue]) -> R {
    let (src, dst) = (args[0], args[2]);
    if !matches!((src, dst), (JValue::Obj(_), JValue::Obj(_))) {
        return Err(npe(vm));
    }
    let start = i64::from(int_of(vm, args[1]));
    let offset = i64::from(int_of(vm, args[3]));
    let len = int_of(vm, args[4]);
    if len < 0 {
        return Err(aioobe(vm, len, 0));
    }
    require_payload!(vm, src => Native::Array(a));
    require_payload!(vm, dst => Native::Array(b));
    if start < 0
        || offset < 0
        || start + i64::from(len) > a.len() as i64
        || offset + i64::from(len) > b.len() as i64
    {
        return Err(aioobe(vm, len, a.len() as i32));
    }
    copy_array_region(vm, src, start as usize, dst, offset as usize, len as usize)?;
    Ok(JValue::Null)
}

pub(crate) fn sys_exit(_vm: &mut Vm, args: &[JValue]) -> R {
    Err(NatErr::Fatal(JvmError::Exit(int_of(_vm, args[0]))))
}

pub(crate) fn sys_identity_hash_code(_vm: &mut Vm, args: &[JValue]) -> R {
    match args[0] {
        JValue::Obj(id) => Ok(JValue::Int(id as i32)),
        _ => Ok(JValue::Int(0)),
    }
}

const SYSTEM_PROPERTIES: &[(&str, &str)] = &[
    ("java.version", "17"),
    ("java.vm.name", "dexvm"),
    ("java.vendor", "dexvm"),
    ("line.separator", "\n"),
    ("file.separator", if cfg!(windows) { "\\" } else { "/" }),
    ("path.separator", if cfg!(windows) { ";" } else { ":" }),
    ("os.name", std::env::consts::OS),
    ("os.arch", std::env::consts::ARCH),
];

fn sys_get_properties(vm: &mut Vm, _: &[JValue]) -> R {
    if let Some(properties) = vm.system_properties {
        return Ok(properties);
    }
    let entries = SYSTEM_PROPERTIES
        .iter()
        .map(|(key, value)| (new_str(vm, key), new_str(vm, value)))
        .collect();
    let properties = alloc(vm, "Ljava/util/Properties;", Native::Map(entries))?;
    vm.system_properties = Some(properties);
    Ok(properties)
}

fn properties_get_property(vm: &mut Vm, args: &[JValue]) -> R {
    let value = map_get(vm, &args[..2])?;
    if matches!(payload(vm, value), Some(Native::Str(_))) {
        return Ok(value);
    }
    Ok(args.get(2).copied().unwrap_or(JValue::Null))
}

fn sys_change_property(vm: &mut Vm, args: &[JValue]) -> R {
    if jstr(vm, args[0])?.is_empty() {
        return Err(iae(vm, "empty system property name"));
    }
    let properties = sys_get_properties(vm, &[])?;
    if let Some(value) = args.get(1) {
        properties_put(vm, &[properties, args[0], *value])
    } else {
        map_remove(vm, &[properties, args[0]])
    }
}

pub(crate) fn sys_get_property(vm: &mut Vm, args: &[JValue]) -> R {
    let key = jstr(vm, args[0])?;
    if key.is_empty() {
        return Err(iae(vm, "empty system property name"));
    }
    let properties = sys_get_properties(vm, &[])?;
    let default = args.get(1).copied().unwrap_or(JValue::Null);
    properties_get_property(vm, &[properties, args[0], default])
}

fn properties_get(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    map_get(vm, args)
}

fn properties_put_if_absent(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() || args[2].is_null_ref() {
        return Err(npe(vm));
    }
    map_put_if_absent(vm, args)
}

fn properties_put(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() || args[2].is_null_ref() {
        return Err(npe(vm));
    }
    map_put(vm, args)
}

fn properties_compute_if_absent(vm: &mut Vm, args: &[JValue]) -> R {
    if args[2].is_null_ref() {
        return Err(npe(vm));
    }
    let previous = properties_get(vm, &args[..2])?;
    if !previous.is_null_ref() {
        return Ok(previous);
    }
    let value = vm
        .invoke_virtual_args(
            args[2],
            "apply",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
            vec![args[1]],
        )
        .map_err(nat_fatal)?;
    if value.is_null_ref() {
        return Ok(JValue::Null);
    }
    let existing = properties_put_if_absent(vm, &[args[0], args[1], value])?;
    Ok(if existing.is_null_ref() {
        value
    } else {
        existing
    })
}

pub(crate) fn sys_getenv(vm: &mut Vm, args: &[JValue]) -> R {
    check_native_permission(vm, &Permission::Env)?;
    let key = jstr(vm, args[0])?;
    match std::env::var(key) {
        Ok(value) => Ok(new_str(vm, &value)),
        Err(_) => Ok(JValue::Null),
    }
}

pub(crate) fn sys_getenv_all(vm: &mut Vm, _args: &[JValue]) -> R {
    check_native_permission(vm, &Permission::Env)?;
    let vars = std::env::vars().collect::<Vec<_>>();
    let mut entries = Vec::with_capacity(vars.len());
    for (key, value) in vars {
        entries.push((new_str(vm, &key), new_str(vm, &value)));
    }
    alloc(vm, "Ljava/util/HashMap;", Native::Map(entries))
}

/// Native methods for Ljava/lang/System;
pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/lang/System;"]
        static "currentTimeMillis" "()J" => sys_current_time_millis;
        static "nanoTime" "()J" => sys_nano_time;
        static "arraycopy" "(Ljava/lang/Object;ILjava/lang/Object;II)V" => sys_arraycopy;
        static "exit" "(I)V" => sys_exit;
    // Terminate only this guest invocation, never the hosting process.
    ["Ljava/lang/Runtime;"] instance "exit" "(I)V" => |vm,a| sys_exit(vm, &a[1..]);
    ["Ljava/lang/System;"]
        static "gc" "()V" => return_void;
        static "setProperty" "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;" => rooted_native!(sys_change_property);
        static "clearProperty" "(Ljava/lang/String;)Ljava/lang/String;" => rooted_native!(sys_change_property);
        static "getProperties" "()Ljava/util/Properties;" => sys_get_properties;
    ["Ljava/util/Properties;"]
        instance "get" "(Ljava/lang/Object;)Ljava/lang/Object;" => properties_get;
        instance "put" "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;" => rooted_native!(properties_put);
        instance "setProperty" "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/Object;" => rooted_native!(properties_put);
        instance "putIfAbsent" "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;" => properties_put_if_absent;
        instance "computeIfAbsent" "(Ljava/lang/Object;Ljava/util/function/Function;)Ljava/lang/Object;" => rooted_native!(properties_compute_if_absent);
    ["Ljava/lang/System;"]
        static "identityHashCode" "(Ljava/lang/Object;)I" => sys_identity_hash_code;
        static "getProperty" "(Ljava/lang/String;)Ljava/lang/String;" => sys_get_property;
        static "getProperty" "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;" => sys_get_property;
        static "getenv" "(Ljava/lang/String;)Ljava/lang/String;" => sys_getenv;
        static "getenv" "()Ljava/util/Map;" => sys_getenv_all;
        static "lineSeparator" "()Ljava/lang/String;" => |vm, _| Ok(new_str(vm, "\n"));
    ["Ljava/lang/Runtime;"]
        static "getRuntime" "()Ljava/lang/Runtime;" => |vm, _| opaque_object(vm, "Ljava/lang/Runtime;");
        instance "availableProcessors" "()I" => runtime_available_processors;
        instance "maxMemory" "()J" => runtime_max_memory;
    // Guest JNI libraries are Android ELF payloads. They can never load here,
    // so fail like the platform does and let guarded feature detection fall
    // back instead of silently pretending the library is live.
    ["Ljava/lang/System;"]
        static "load" "(Ljava/lang/String;)V" => |vm, args| {
            let path = jstr(vm, args[0])?;
            Err(NatErr::Throw(vm.throwable_of(
                "Ljava/lang/UnsatisfiedLinkError;",
                &format!("native library unavailable: {path}"),
            )))
        };
        static "loadLibrary" "(Ljava/lang/String;)V" => |vm, args| {
            let name = jstr(vm, args[0])?;
            Err(NatErr::Throw(vm.throwable_of(
                "Ljava/lang/UnsatisfiedLinkError;",
                &format!("native library unavailable: {name}"),
            )))
        };
        static "getSecurityManager" "()Ljava/lang/SecurityManager;" => return_void;
        static "setSecurityManager" "(Ljava/lang/SecurityManager;)V" => return_void;
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Context, SandboxOptions};

    #[test]
    fn arraycopy_overlaps_converts_and_rejects_bad_bounds() {
        use JValue::Int;
        with_vm(|vm| {
            let a = alloc_arr(vm, "I", 4, || ArrayData::Int(vec![1, 2, 3, 4])).unwrap();
            let b = alloc_arr(vm, "J", 2, || ArrayData::Long(vec![0; 2])).unwrap();
            sys_arraycopy(vm, &[a, Int(0), a, Int(1), Int(3)]).unwrap();
            assert!(
                matches!(payload(vm, a), Some(Native::Array(ArrayData::Int(v))) if v == &[1, 1, 2, 3])
            );
            sys_arraycopy(vm, &[a, Int(2), b, Int(0), Int(2)]).unwrap();
            assert!(sys_arraycopy(vm, &[a, Int(0), b, Int(1), Int(2)]).is_err());
            assert!(
                matches!(payload(vm, b), Some(Native::Array(ArrayData::Long(v))) if v == &[2, 3])
            );
        });
    }

    #[test]
    fn system_properties_share_guest_updates_without_leaking_across_vms() {
        let data = crate::test_fixture();
        let mut first = Context::new(&data).unwrap();
        let vm = first.vm();
        let properties = vm
            .invoke_static(
                "Ljava/lang/System;",
                "getProperties",
                "()Ljava/util/Properties;",
                vec![],
            )
            .unwrap();
        let key = vm.alloc_string("runtime.test.property");
        let value = vm.alloc_string("guest");
        vm.register_native(NativeEntry {
            class: "Lfixture/PropertyDefault;",
            name: "apply",
            sig: "(Ljava/lang/Object;)Ljava/lang/Object;",
            instance: true,
            f: |vm, _| Ok(vm.alloc_string("computed")),
        })
        .unwrap();
        let class = vm
            .ensure_class_by_desc("Lfixture/PropertyDefault;")
            .unwrap();
        let factory = JValue::Obj(vm.alloc_instance(class).unwrap());
        let signature = "(Ljava/lang/Object;Ljava/util/function/Function;)Ljava/lang/Object;";
        let first = vm
            .invoke_virtual_args(properties, "computeIfAbsent", signature, vec![key, factory])
            .unwrap();
        assert_eq!(jstr(vm, first).unwrap(), "computed");
        assert_eq!(
            properties_put_if_absent(vm, &[properties, key, value]).unwrap(),
            first
        );
        let previous = vm
            .invoke_virtual_args(
                properties,
                "put",
                "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
                vec![key, value],
            )
            .unwrap();
        assert_eq!(previous, first);
        let setter = |vm: &mut Vm, value| {
            vm.invoke_static(
                "Ljava/lang/System;",
                "setProperty",
                "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
                vec![key, value],
            )
            .unwrap()
        };
        assert_eq!(setter(vm, first), value);
        assert_eq!(sys_get_property(vm, &[key]).unwrap(), first);
        assert_eq!(setter(vm, value), first);
        assert!(properties_put(vm, &[properties, key, JValue::Null]).is_err());
        vm.gc(&[key.as_obj()]);
        assert_eq!(sys_get_property(vm, &[key]).unwrap(), value);

        for expected in [value, JValue::Null] {
            let removed = vm
                .invoke_static(
                    "Ljava/lang/System;",
                    "clearProperty",
                    "(Ljava/lang/String;)Ljava/lang/String;",
                    vec![key],
                )
                .unwrap();
            assert_eq!(removed, expected);
            assert_eq!(sys_get_property(vm, &[key]).unwrap(), JValue::Null);
        }
        setter(vm, value);
        let mut second = Context::new(&data).unwrap();
        let vm = second.vm();
        let key = vm.alloc_string("runtime.test.property");
        assert_eq!(sys_get_property(vm, &[key]).unwrap(), JValue::Null);
    }

    #[test]
    fn properties_are_virtual_and_environment_is_permissioned() {
        let data = crate::test_fixture();
        let mut denied = Context::new(&data).unwrap();
        let vm = denied.vm();
        let key = vm.alloc_string("java.vm.name");
        let value = sys_get_property(vm, &[key]).unwrap();
        assert_eq!(jstr(vm, value).unwrap(), "dexvm");

        let key = vm.alloc_string("PATH");
        assert!(matches!(sys_getenv(vm, &[key]), Err(NatErr::Throw(_))));

        let mut allowed = Context::new_with(
            &data,
            SandboxOptions {
                env: true,
                ..SandboxOptions::default()
            },
        )
        .unwrap();
        let vm = allowed.vm();
        let key = vm.alloc_string("DEXVM_VARIABLE_THAT_SHOULD_NOT_EXIST");
        assert!(sys_getenv(vm, &[key]).unwrap().is_null());
    }
}
