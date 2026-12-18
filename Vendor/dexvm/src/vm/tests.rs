use super::*;
use crate::dex::DexFile;

#[test]
fn dispatch_cache_respects_collisions_and_late_registration() {
    let dex = DexFile::parse(&hello_dex()).unwrap();
    let mut vm = Vm::new(vec![dex], Box::new(std::io::sink())).unwrap();
    let class = vm.ensure_class_by_desc("Ljava/lang/Object;").unwrap();
    let key = (vm.intern("fixtureMethod"), vm.intern("()V"));
    for _ in 0..2 {
        vm.register_platform_method(
            "Ljava/lang/Object;",
            "fixtureMethod",
            "()V",
            true,
            |_, _| Ok(JValue::Null),
        )
        .unwrap();
        let expected = vm.hierarchy_slot(class, &key).unwrap();
        assert!(expected.1.is_some());
        assert_eq!(vm.dispatch_slot(class, &key).unwrap(), expected);
        assert_eq!(vm.dispatch_slot(class, &key).unwrap(), expected);
        assert_eq!(
            vm.dispatch_slot(class, &(key.0, key.1 ^ (1 << 30)))
                .unwrap()
                .1,
            None
        );
    }
}

#[test]
fn method_ref_preserves_dex_descriptors_on_cold_and_cached_lookups() {
    let dex = Arc::new(DexFile::parse(&crate::test_fixture()).unwrap());
    let mut vm = Vm::new_shared(vec![dex.clone()], Box::new(std::io::sink())).unwrap();
    for (index, method) in dex.methods.iter().enumerate() {
        let proto = dex.protos.at(method.proto as usize);
        let args: Vec<_> = proto
            .params
            .iter()
            .map(|&ty| dex.type_descriptor(ty))
            .collect();
        let ret = dex.type_descriptor(proto.return_type);
        let sig = format!("({}){ret}", args.concat());
        for _ in 0..2 {
            let reference = vm.method_ref(0, index as u32).unwrap();
            assert_eq!(
                vm.str_of(reference.name),
                &dex.strings[method.name as usize]
            );
            assert_eq!(
                vm.str_of(reference.class_desc),
                dex.type_descriptor(method.class)
            );
            assert_eq!(vm.str_of(reference.sig), sig);
            assert_eq!(vm.str_of(reference.ret), ret);
            assert!(reference
                .args
                .iter()
                .map(|&id| vm.str_of(id))
                .eq(args.iter().copied()));
        }
    }
    let past_end = dex.methods.len() as u32;
    assert!(
        matches!(vm.method_ref(0, past_end), Err(JvmError::Resolution(message)) if message == format!("bad method idx {past_end}"))
    );
}

#[test]
fn array_assignability_uses_component_descriptors_without_dex_type_ids() {
    let mut dex = DexFile::parse(&hello_dex()).unwrap();
    assert!(dex.type_id_of("[B").is_none());
    let nested_bytes = dex.types.len() as u32;
    dex.types.push(dex.strings.len() as u32);
    dex.strings.push("[[B".into());

    let mut vm = Vm::new(vec![dex], Box::new(std::io::sink())).unwrap();
    let byte_rows = vm.ensure_class_by_type(0, nested_bytes).unwrap();
    assert_eq!(byte_rows, vm.ensure_class_by_desc("[[B").unwrap());

    for (from, to, expected) in [
        ("[[B", "[Ljava/lang/Object;", true),
        ("[[B", "[Ljava/lang/Cloneable;", true),
        ("[[B", "[Ljava/io/Serializable;", true),
        ("[B", "Ljava/lang/Object;", true),
        ("[B", "[Ljava/lang/Object;", false),
        ("[[B", "[[Ljava/lang/Object;", false),
        ("[[B", "[[I", false),
        ("[[Ljava/lang/String;", "[[Ljava/lang/Object;", true),
        ("[Ljava/lang/Object;", "[[B", false),
    ] {
        let source = vm.ensure_class_by_desc(from).unwrap();
        let target = vm.ensure_class_by_desc(to).unwrap();
        assert_eq!(
            vm.is_assignable(source, target).unwrap(),
            expected,
            "{from} -> {to}"
        );
    }
}

#[cfg(feature = "java")]
#[test]
fn iv_parameter_spec_is_an_algorithm_parameter_not_a_key() {
    let dex = DexFile::parse(&hello_dex()).unwrap();
    let mut vm = Vm::new(vec![dex], Box::new(std::io::sink())).unwrap();
    let iv = vm
        .ensure_class_by_desc("Ljavax/crypto/spec/IvParameterSpec;")
        .unwrap();
    let spec = vm
        .ensure_class_by_desc("Ljava/security/spec/AlgorithmParameterSpec;")
        .unwrap();
    let key = vm.ensure_class_by_desc("Ljava/security/Key;").unwrap();
    assert!(vm.is_assignable(iv, spec).unwrap());
    assert!(!vm.is_assignable(iv, key).unwrap());
}

#[cfg(feature = "java")]
#[test]
fn host_shims_support_platform_casts_used_by_package_code() {
    let dex = DexFile::parse(&hello_dex()).unwrap();
    let mut vm = Vm::new(vec![dex], Box::new(std::io::sink())).unwrap();
    for (from, to) in [
        ("Ljava/io/FileOutputStream;", "Ljava/io/OutputStream;"),
        ("Ljava/io/FileOutputStream;", "Ljava/io/Closeable;"),
        ("Ljava/util/zip/GZIPInputStream;", "Ljava/io/InputStream;"),
        ("Ljava/util/zip/ZipInputStream;", "Ljava/io/Closeable;"),
        ("Ljava/net/ServerSocket;", "Ljava/io/Closeable;"),
        (
            "Ljavax/crypto/spec/PBEKeySpec;",
            "Ljava/security/spec/KeySpec;",
        ),
        (
            "Ljava/security/spec/X509EncodedKeySpec;",
            "Ljava/security/spec/KeySpec;",
        ),
        #[cfg(feature = "android")]
        ("Landroid/util/JsonReader;", "Ljava/io/Closeable;"),
        #[cfg(feature = "android")]
        ("Landroid/text/SpannableString;", "Ljava/lang/CharSequence;"),
        #[cfg(feature = "okhttp")]
        ("Lokio/Buffer;", "Lokio/BufferedSink;"),
    ] {
        let source = vm.ensure_class_by_desc(from).unwrap();
        let target = vm.ensure_class_by_desc(to).unwrap();
        assert!(vm.is_assignable(source, target).unwrap(), "{from} -> {to}");
    }
}

#[cfg(feature = "java")]
#[test]
fn built_in_native_dispatch_is_lazy_and_respects_host_overrides() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let descriptor = "Ljava/lang/Math;";
    let key = (vm.intern(descriptor), vm.intern("abs"), vm.intern("(I)I"));
    assert!(vm.natives.is_empty());
    assert_eq!(
        vm.invoke_static(descriptor, "abs", "(I)I", vec![JValue::Int(-7)])
            .unwrap(),
        JValue::Int(7)
    );
    assert!(vm.natives.contains_key(&key));
    vm.register_native(NativeEntry {
        class: descriptor,
        name: "abs",
        sig: "(I)I",
        instance: false,
        f: |_, _| Ok(JValue::Int(42)),
    })
    .unwrap();
    assert_eq!(
        vm.invoke_static(descriptor, "abs", "(I)I", vec![JValue::Int(-7)])
            .unwrap(),
        JValue::Int(42)
    );
}

#[test]
fn repeated_gc_keeps_class_objects_and_does_not_duplicate_free_slots() {
    let dex = DexFile::parse(&hello_dex()).unwrap();
    let mut vm = Vm::new(vec![dex], Box::new(Vec::new())).unwrap();
    let cid = vm.ensure_class_by_desc("Ljava/lang/Object;").unwrap();
    let class = vm.class_obj(cid).unwrap();
    let dead = vm.alloc_instance(cid).unwrap();
    assert!(vm.gc(&[]) > 0);
    assert_eq!(vm.gc(&[]), 0);
    assert_eq!(vm.class_obj(cid).unwrap(), class);
    let first = vm.alloc_instance(cid).unwrap();
    let second = vm.alloc_instance(cid).unwrap();
    assert_ne!(first, second);
    assert!(vm.arena.is_allocated(first));
    assert!(vm.arena.is_allocated(second));
    assert_eq!(first, dead);
}

fn uleb(d: &mut Vec<u8>, mut v: u32) {
    loop {
        let mut b = (v & 0x7f) as u8;
        v >>= 7;
        if v != 0 {
            b |= 0x80;
        }
        d.push(b);
        if v == 0 {
            break;
        }
    }
}

fn pad4(d: &mut Vec<u8>) {
    while !d.len().is_multiple_of(4) {
        d.push(0);
    }
}

// Hand-assembled dex containing:
//   class LHello; : Ljava/lang/Object;
//     static int f(int a, int b) { return a + b; }  // add-int, return
//     static int g() { return f(1, 2); }            // const/16, invoke-static, return
fn hello_dex() -> Vec<u8> {
    let mut d = Vec::new();
    let push4 = |d: &mut Vec<u8>, v: u32| d.extend_from_slice(&v.to_le_bytes());

    // header placeholder: 20 u32 fields, remember their offsets for patching
    d.extend_from_slice(b"dex\n035\0");
    d.extend_from_slice(&[0u8; 4]); // checksum
    d.extend_from_slice(&[0u8; 20]); // signature
    let mut hdr = Vec::new();
    for _ in 0..20 {
        hdr.push(d.len());
        push4(&mut d, 0);
    }
    assert_eq!(d.len(), 0x70);

    // string_data
    let strings: [&[u8]; 6] = [b"LHello;", b"Ljava/lang/Object;", b"f", b"g", b"I", b"II"];
    let mut str_off = [0u32; 6];
    for (i, s) in strings.iter().enumerate() {
        str_off[i] = d.len() as u32;
        uleb(&mut d, s.len() as u32);
        d.extend_from_slice(s);
        d.push(0);
    }
    let string_data_off = str_off[0];

    // string_ids
    pad4(&mut d);
    let string_ids_off = d.len() as u32;
    for o in str_off {
        push4(&mut d, o);
    }

    // type_ids: 0 = LHello;, 1 = Ljava/lang/Object;, 2 = I
    let type_ids_off = d.len() as u32;
    push4(&mut d, 0);
    push4(&mut d, 1);
    push4(&mut d, 4); // "I"

    // type_list: params (I, I)
    let type_list_off = d.len() as u32;
    push4(&mut d, 2);
    d.extend_from_slice(&2u16.to_le_bytes());
    d.extend_from_slice(&2u16.to_le_bytes());
    pad4(&mut d);

    // proto_ids: p0 = (II)I, p1 = ()I
    let proto_ids_off = d.len() as u32;
    push4(&mut d, 5); // shorty "II"
    push4(&mut d, 2); // return "I"
    push4(&mut d, type_list_off);
    push4(&mut d, 4); // shorty "I"
    push4(&mut d, 2); // return "I"
    push4(&mut d, 0); // no params

    // method_ids: m0 = LHello;.f(II)I, m1 = LHello;.g()I
    let method_ids_off = d.len() as u32;
    push4(&mut d, 0); // class 0, proto 0
    push4(&mut d, 2); // name "f"
    push4(&mut d, 1u32 << 16); // class 0, proto 1
    push4(&mut d, 3); // name "g"

    // class_defs: one class
    let class_defs_off = d.len() as u32;
    push4(&mut d, 0); // class_idx
    push4(&mut d, 0x1); // access_flags: public
    push4(&mut d, 1); // superclass_idx = Ljava/lang/Object;
    push4(&mut d, 0); // interfaces_off
    push4(&mut d, u32::MAX); // source_file_idx
    push4(&mut d, 0); // annotations_off
    let class_data_off_pos = d.len();
    push4(&mut d, 0); // class_data_off (patched)
    push4(&mut d, 0); // static_values_off

    // code_item f: add-int v0,v0,v1; return v0
    let code_f_off = d.len() as u32;
    d.extend_from_slice(&2u16.to_le_bytes()); // registers
    d.extend_from_slice(&2u16.to_le_bytes()); // ins
    d.extend_from_slice(&0u16.to_le_bytes()); // outs
    d.extend_from_slice(&0u16.to_le_bytes()); // tries
    push4(&mut d, 0); // debug_info_off
    push4(&mut d, 3); // insns_size
    d.extend_from_slice(&0x0090u16.to_le_bytes()); // add-int v0,v0,v1
    d.extend_from_slice(&0x0100u16.to_le_bytes());
    d.extend_from_slice(&0x000fu16.to_le_bytes()); // return v0

    // code_item g: const/16 v0,#1; const/16 v1,#2;
    //               invoke-static {v0,v1} m0; move-result v0; return v0
    pad4(&mut d);
    let code_g_off = d.len() as u32;
    d.extend_from_slice(&2u16.to_le_bytes()); // registers
    d.extend_from_slice(&0u16.to_le_bytes()); // ins
    d.extend_from_slice(&2u16.to_le_bytes()); // outs
    d.extend_from_slice(&0u16.to_le_bytes()); // tries
    push4(&mut d, 0); // debug_info_off
    push4(&mut d, 9); // insns_size
    d.extend_from_slice(&0x0013u16.to_le_bytes()); // const/16 v0, #1
    d.extend_from_slice(&0x0001u16.to_le_bytes());
    d.extend_from_slice(&0x0113u16.to_le_bytes()); // const/16 v1, #2
    d.extend_from_slice(&0x0002u16.to_le_bytes());
    d.extend_from_slice(&0x1271u16.to_le_bytes()); // invoke-static {v0,v1}, m0 (A=2)
    d.extend_from_slice(&0x0000u16.to_le_bytes()); // BBBB=m0
    d.extend_from_slice(&0x0010u16.to_le_bytes()); // C=0, D=1
    d.extend_from_slice(&0x000au16.to_le_bytes()); // move-result v0
    d.extend_from_slice(&0x000fu16.to_le_bytes()); // return v0

    // class_data: 2 direct (static) methods
    pad4(&mut d);
    let class_data_off = d.len() as u32;
    uleb(&mut d, 0); // static_fields
    uleb(&mut d, 0); // instance_fields
    uleb(&mut d, 2); // direct_methods
    uleb(&mut d, 0); // virtual_methods
    uleb(&mut d, 0); // m0 idx diff
    uleb(&mut d, 0x8); // access_flags: static
    uleb(&mut d, code_f_off);
    uleb(&mut d, 1); // m1 idx diff
    uleb(&mut d, 0x8); // access_flags: static
    uleb(&mut d, code_g_off);

    // map_list
    pad4(&mut d);
    let map_off = d.len() as u32;
    let map_entries: [(u16, u32, u32); 10] = [
        (0x0000, 1, 0), // header
        (0x0001, 6, string_ids_off),
        (0x0002, 2, type_ids_off),
        (0x0003, 2, proto_ids_off),
        (0x0005, 2, method_ids_off),
        (0x0006, 1, class_defs_off),
        (0x1000, 1, map_off),
        (0x1001, 1, type_list_off),
        (0x2001, 2, code_f_off),
        (0x2002, 6, string_data_off),
    ];
    push4(&mut d, map_entries.len() as u32);
    for (ty, size, off) in map_entries {
        push4(&mut d, u32::from(ty));
        push4(&mut d, size);
        push4(&mut d, off);
    }

    // patch header
    let file_size = d.len() as u32;
    let patch = |d: &mut Vec<u8>, off: usize, v: u32| {
        d[off..off + 4].copy_from_slice(&v.to_le_bytes());
    };
    let mut it = hdr.into_iter();
    let mut f = |d: &mut Vec<u8>, v: u32| patch(d, it.next().unwrap(), v);
    f(&mut d, file_size); // file_size
    f(&mut d, 0x70); // header_size
    f(&mut d, 0x1234_5678); // endian
    f(&mut d, 0); // link_size
    f(&mut d, 0); // link_off
    f(&mut d, map_off);
    f(&mut d, 6); // string_ids_size
    f(&mut d, string_ids_off);
    f(&mut d, 2); // type_ids_size
    f(&mut d, type_ids_off);
    f(&mut d, 2); // proto_ids_size
    f(&mut d, proto_ids_off);
    f(&mut d, 0); // field_ids_size
    f(&mut d, 0); // field_ids_off
    f(&mut d, 2); // method_ids_size
    f(&mut d, method_ids_off);
    f(&mut d, 1); // class_defs_size
    f(&mut d, class_defs_off);
    f(&mut d, 0); // data_size
    f(&mut d, 0); // data_off
    patch(&mut d, class_data_off_pos, class_data_off);
    d
}

#[test]
fn trace_source_uses_the_defining_dex_and_handles_stripped_metadata() {
    for (index, expected) in [(2, Some("f")), (u32::MAX, None), (99, None)] {
        let mut dex = DexFile::parse(&hello_dex()).unwrap();
        dex.classes[0].source_file_idx = index;
        let vm = Vm::new(vec![dex], Box::new(Vec::new())).unwrap();
        assert_eq!(vm.class_source_file("LHello;"), expected);
        assert_eq!(vm.class_source_file("LUnknown;"), None);
    }
}

#[test]
fn runs_hello_dex() {
    let dex = DexFile::parse(&hello_dex()).expect("parse dex");
    let mut vm = Vm::new(vec![dex], Box::new(Vec::new())).expect("vm");
    let cid = vm.ensure_class_by_desc("LHello;").expect("load LHello;");
    let f_slot = vm.classes[cid as usize]
        .methods
        .iter()
        .position(|m| vm.str_of(m.name) == "f")
        .expect("method f") as u32;
    let r =
        interpret::run(&mut vm, cid, f_slot, vec![JValue::Int(2), JValue::Int(3)]).expect("run f");
    assert_eq!(r, JValue::Int(5));
    let g_slot = vm.classes[cid as usize]
        .methods
        .iter()
        .position(|m| vm.str_of(m.name) == "g")
        .expect("method g") as u32;
    let r = interpret::run(&mut vm, cid, g_slot, vec![]).expect("run g");
    assert_eq!(r, JValue::Int(3));
}

// Hand-assembled dex containing just class LHello; whose only method
// `static int g()` is declared `native` (access_flags 0x100 | 0x8) with
// no code item.
fn native_dex() -> Vec<u8> {
    let mut d = Vec::new();
    let push4 = |d: &mut Vec<u8>, v: u32| d.extend_from_slice(&v.to_le_bytes());
    d.extend_from_slice(b"dex\n035\0");
    d.extend_from_slice(&[0u8; 4]);
    d.extend_from_slice(&[0u8; 20]);
    let mut hdr = Vec::new();
    for _ in 0..20 {
        hdr.push(d.len());
        push4(&mut d, 0);
    }
    assert_eq!(d.len(), 0x70);

    let strings: [&[u8]; 4] = [b"LHello;", b"Ljava/lang/Object;", b"g", b"I"];
    let mut str_off = [0u32; 4];
    for (i, s) in strings.iter().enumerate() {
        str_off[i] = d.len() as u32;
        uleb(&mut d, s.len() as u32);
        d.extend_from_slice(s);
        d.push(0);
    }
    let string_data_off = str_off[0];

    pad4(&mut d);
    let string_ids_off = d.len() as u32;
    for o in str_off {
        push4(&mut d, o);
    }

    let type_ids_off = d.len() as u32;
    push4(&mut d, 0); // "LHello;"
    push4(&mut d, 1); // "Ljava/lang/Object;"
    push4(&mut d, 3); // "I"

    let proto_ids_off = d.len() as u32;
    push4(&mut d, 3); // shorty "I"
    push4(&mut d, 2); // return "I"
    push4(&mut d, 0); // no params

    let method_ids_off = d.len() as u32;
    push4(&mut d, 0); // class 0, proto 0
    push4(&mut d, 2); // name "g"

    let class_defs_off = d.len() as u32;
    push4(&mut d, 0); // class_idx
    push4(&mut d, 0x1); // access_flags: public
    push4(&mut d, 1); // superclass_idx
    push4(&mut d, 0); // interfaces_off
    push4(&mut d, u32::MAX); // source_file_idx
    push4(&mut d, 0); // annotations_off
    let class_data_off_pos = d.len();
    push4(&mut d, 0); // class_data_off (patched)
    push4(&mut d, 0); // static_values_off

    // class_data: 1 direct (static) native method, no code
    pad4(&mut d);
    let class_data_off = d.len() as u32;
    uleb(&mut d, 0); // static_fields
    uleb(&mut d, 0); // instance_fields
    uleb(&mut d, 1); // direct_methods
    uleb(&mut d, 0); // virtual_methods
    uleb(&mut d, 0); // m0 idx diff
    uleb(&mut d, 0x108); // access_flags: static | native
    uleb(&mut d, 0); // code_off = 0 (native: no code item)

    pad4(&mut d);
    let map_off = d.len() as u32;
    let map_entries: [(u16, u32, u32); 8] = [
        (0x0000, 1, 0), // header
        (0x0001, 4, string_ids_off),
        (0x0002, 3, type_ids_off),
        (0x0003, 1, proto_ids_off),
        (0x0005, 1, method_ids_off),
        (0x0006, 1, class_defs_off),
        (0x1000, 1, map_off),
        (0x2002, 4, string_data_off),
    ];
    push4(&mut d, map_entries.len() as u32);
    for (ty, size, off) in map_entries {
        push4(&mut d, u32::from(ty));
        push4(&mut d, size);
        push4(&mut d, off);
    }

    let file_size = d.len() as u32;
    let patch = |d: &mut Vec<u8>, off: usize, v: u32| {
        d[off..off + 4].copy_from_slice(&v.to_le_bytes());
    };
    let mut it = hdr.into_iter();
    let mut f = |d: &mut Vec<u8>, v: u32| patch(d, it.next().unwrap(), v);
    f(&mut d, file_size); // file_size
    f(&mut d, 0x70); // header_size
    f(&mut d, 0x1234_5678); // endian
    f(&mut d, 0); // link_size
    f(&mut d, 0); // link_off
    f(&mut d, map_off);
    f(&mut d, 4); // string_ids_size
    f(&mut d, string_ids_off);
    f(&mut d, 3); // type_ids_size
    f(&mut d, type_ids_off);
    f(&mut d, 1); // proto_ids_size
    f(&mut d, proto_ids_off);
    f(&mut d, 0); // field_ids_size
    f(&mut d, 0); // field_ids_off
    f(&mut d, 1); // method_ids_size
    f(&mut d, method_ids_off);
    f(&mut d, 1); // class_defs_size
    f(&mut d, class_defs_off);
    f(&mut d, 0); // data_size
    f(&mut d, 0); // data_off
    patch(&mut d, class_data_off_pos, class_data_off);
    d
}

#[test]
fn native_method_reports_missing_jni_bridge() {
    let dex = DexFile::parse(&native_dex()).expect("parse dex");
    let mut vm = Vm::new(vec![dex], Box::new(Vec::new())).expect("vm");
    let cid = vm.ensure_class_by_desc("LHello;").expect("load LHello;");
    let g_slot = vm.classes[cid as usize]
        .methods
        .iter()
        .position(|m| vm.str_of(m.name) == "g")
        .expect("method g") as u32;
    assert!(vm.classes[cid as usize].methods[g_slot as usize].native_decl);
    let reference = vm.method_ref(0, 0).unwrap();
    let linkage = vm.ensure_class_by_desc("Ljava/lang/LinkageError;").unwrap();
    let missing = vm
        .ensure_class_by_desc("Ljava/lang/UnsatisfiedLinkError;")
        .unwrap();
    for err in [
        interpret::run(&mut vm, cid, g_slot, vec![]).unwrap_err(),
        vm.resolve_target(InvokeKind::Static, &reference, None, cid)
            .err()
            .unwrap(),
    ] {
        let JvmError::Uncaught(id) = err else {
            panic!("unexpected error: {err}")
        };
        assert_eq!(vm.arena.get(id).unwrap().class, missing);
        assert!(vm.is_assignable(missing, linkage).unwrap());
        assert!(matches!(vm.payload_of(JValue::Obj(id)),
            Some(Native::Throwable { message: Some(message), .. })
                if message.contains("has no JNI bridge")));
    }
}
