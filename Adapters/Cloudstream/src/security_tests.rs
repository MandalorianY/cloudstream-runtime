//! Hostile packages use the real SDK and native shims, not simulated execution.
use super::*;
use std::time::{Duration, Instant};

fn libraries() -> Vec<&'static [u8]> {
    vec![
        include_bytes!("../../../Resources/Cloudstream/cloudstream.dex"),
        include_bytes!("../../../Resources/Cloudstream/jackson.dex"),
        include_bytes!("../../../Resources/Cloudstream/kotlin-support.dex"),
        include_bytes!("../../../Resources/Cloudstream/nicehttp.dex"),
        include_bytes!("../../../Resources/Cloudstream/datetime.dex"),
        include_bytes!("../../../Resources/Cloudstream/cryptography.dex"),
    ]
}

fn attack(name: &str, package: &[u8], expected: &str) {
    check_guest_limit(name, package, expected, Duration::from_millis(200));
}

fn check_guest_limit(name: &str, package: &[u8], expected: &str, deadline: Duration) {
    let mut runtime =
        Runtime::prepare(package, &libraries()).expect("prepare genuine malicious package");
    runtime.context.vm().execution.deadline = Some(Instant::now() + deadline);
    let started = Instant::now();
    let result = catch_unwind(AssertUnwindSafe(|| {
        runtime.initialize_plugin(&format!("Lapp/cloudstream/SecurityFixture${name}Plugin;"))
    }));
    let message = match result {
        Ok(Err(message)) => message,
        Ok(Ok(())) => panic!("hostile {name} package executed successfully"),
        Err(payload) if payload.is::<dexvm::vm::object::HeapLimit>() => {
            "heap allocation limit".into()
        }
        Err(payload) => payload
            .downcast_ref::<&str>()
            .map(|s| (*s).to_string())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_default(),
    };
    assert!(
        message.contains(expected),
        "{name}: expected {expected}, got {message}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{name} was not interrupted promptly"
    );
}

#[test]
fn hostile_javascript_loop_is_interrupted() {
    attack(
        "JSLoop",
        include_bytes!("../../../Tests/Fixtures/hostile-jsloop.cs3"),
        "JavaScript",
    );
}
#[test]
fn hostile_javascript_memory_is_bounded() {
    attack(
        "JSMemory",
        include_bytes!("../../../Tests/Fixtures/hostile-jsmemory.cs3"),
        "JavaScript",
    );
}
#[test]
fn hostile_multiple_javascript_engines_are_bounded() {
    attack(
        "Engines",
        include_bytes!("../../../Tests/Fixtures/hostile-engines.cs3"),
        "guest JavaScript heap reservation denied",
    );
}
#[test]
fn hostile_sleep_observes_deadline() {
    attack(
        "Sleep",
        include_bytes!("../../../Tests/Fixtures/hostile-sleep.cs3"),
        "deadline",
    );
}
#[test]
fn hostile_array_is_rejected_before_allocation() {
    attack(
        "Array",
        include_bytes!("../../../Tests/Fixtures/hostile-array.cs3"),
        "array allocation limit",
    );
}
#[test]
fn hostile_native_buffer_is_rejected_before_allocation() {
    attack(
        "Buffer",
        include_bytes!("../../../Tests/Fixtures/hostile-buffer.cs3"),
        "array allocation limit",
    );
}
#[test]
fn retained_guest_heap_is_bounded() {
    attack(
        "Heap",
        include_bytes!("../../../Tests/Fixtures/hostile-heap.cs3"),
        "heap allocation limit",
    );
}
#[test]
fn host_filesystem_access_is_denied() {
    attack(
        "File",
        include_bytes!("../../../Tests/Fixtures/hostile-file.cs3"),
        "uncaught java exception",
    );
}
#[test]
fn host_environment_access_is_denied() {
    attack(
        "Environment",
        include_bytes!("../../../Tests/Fixtures/hostile-environment.cs3"),
        "uncaught java exception",
    );
}
#[test]
fn host_process_execution_fails_closed() {
    attack(
        "Process",
        include_bytes!("../../../Tests/Fixtures/hostile-process.cs3"),
        "no method exec",
    );
}
#[test]
fn cancelled_native_execution_is_interrupted() {
    let mut runtime = Runtime::prepare(
        include_bytes!("../../../Tests/Fixtures/hostile-sleep.cs3"),
        &libraries(),
    )
    .expect("prepare");
    let cancelled_at = Instant::now() + Duration::from_millis(50);
    runtime.context.vm().execution.cancelled =
        Some(std::rc::Rc::new(move || Instant::now() >= cancelled_at));
    let result = runtime.initialize_plugin("Lapp/cloudstream/SecurityFixture$SleepPlugin;");
    assert!(result.unwrap_err().contains("cancelled"));
}
#[test]
fn dex_table_counts_and_encoded_nesting_are_bounded() {
    use dexvm::dex::{read::Cursor, DexFile, EncodedValue};
    let original = include_bytes!("../../../Tests/Fixtures/runtime-fixture.dex");
    for offset in [56, 64, 72, 80, 88, 96] {
        let mut bytes = original.to_vec();
        bytes[offset..offset + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(DexFile::parse(&bytes).is_err());
    }
    let mut nested = Vec::new();
    for _ in 0..1000 {
        nested.extend_from_slice(&[0x1c, 1]);
    }
    nested.push(0x1e);
    assert!(EncodedValue::decode(&mut Cursor::new(&nested))
        .unwrap_err()
        .to_string()
        .contains("nesting limit"));
}

#[test]
fn hostile_decompression_is_bounded() {
    attack(
        "Deflate",
        include_bytes!("../../../Tests/Fixtures/hostile-deflate.cs3"),
        "uncaught java exception",
    );
}
#[test]
fn hostile_native_string_growth_is_bounded() {
    attack(
        "Builder",
        include_bytes!("../../../Tests/Fixtures/hostile-builder.cs3"),
        "string allocation limit",
    );
}
#[test]
fn hostile_native_output_growth_is_bounded() {
    // Let this test reach the allocation guard on busy workers. The deadline has its own test.
    check_guest_limit(
        "Output",
        include_bytes!("../../../Tests/Fixtures/hostile-output.cs3"),
        "byte buffer allocation limit",
        Duration::from_secs(1),
    );
}
#[test]
fn hostile_native_integer_power_is_bounded() {
    attack(
        "Integer",
        include_bytes!("../../../Tests/Fixtures/hostile-integer.cs3"),
        "big integer allocation limit",
    );
}
#[test]
fn hostile_native_decimal_scale_is_bounded() {
    attack(
        "Decimal",
        include_bytes!("../../../Tests/Fixtures/hostile-decimal.cs3"),
        "decimal allocation limit",
    );
}
#[test]
fn hostile_archive_expansion_is_rejected() {
    let result = Runtime::prepare(
        include_bytes!("../../../Tests/Fixtures/hostile-archive.cs3"),
        &libraries(),
    );
    assert!(result
        .err()
        .expect("archive must be rejected")
        .contains("expanded archive"));
}
#[test]
fn malformed_dex_header_mutations_fail_closed() {
    let original = include_bytes!("../../../Tests/Fixtures/runtime-fixture.dex");
    let mut seed = 0x712312u32;
    for index in 0..1024 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let mut bytes = original.to_vec();
        let offset = [56, 64, 72, 80, 88, 96][index % 6];
        bytes[offset..offset + 4].copy_from_slice(&(seed | 0x80000000).to_le_bytes());
        assert!(dexvm::dex::DexFile::parse(&bytes).is_err());
    }
}

#[test]
fn sdk_current_activity_uses_the_browser_host() {
    let package = include_bytes!("../../../Tests/Fixtures/isolation-http.cs3");
    let mut runtime = Runtime::prepare(package, &libraries()).unwrap();
    let vm = runtime.context.vm();
    let class = vm
        .ensure_class_by_desc("Lcom/lagradost/cloudstream3/CommonActivity;")
        .unwrap();
    let receiver = vm.alloc_instance(class).unwrap();
    let signature = "()Landroid/app/Activity;";
    let headless = runtime
        .context
        .invoke_on(receiver, "getActivity", signature, &[])
        .unwrap();
    assert!(headless.is_null_ref());
    runtime.set_browser(|request| match request["command"]["op"].as_str() {
        Some("available") => Ok(json!({"available": true})),
        _ => Err("unexpected browser command".into()),
    });
    let current = runtime
        .context
        .invoke_on(receiver, "getActivity", signature, &[])
        .unwrap();
    assert!(
        !current.is_null_ref(),
        "SDK must expose the injected foreground browser"
    );
}

#[test]
fn prompt_gradient_orientation_survives_collection_outside_settings() {
    let package = include_bytes!("../../../Tests/Fixtures/isolation-http.cs3");
    let mut runtime = Runtime::prepare(package, &libraries()).unwrap();
    let vm = runtime.context.vm();
    custom_settings::install_prompt_styles(vm).unwrap();
    let class = vm
        .ensure_class_by_desc("Landroid/graphics/drawable/GradientDrawable;")
        .unwrap();
    let drawable = JValue::Obj(vm.alloc_instance(class).unwrap());
    vm.invoke_virtual_args(drawable, "<init>", "()V", vec![])
        .unwrap();
    let ty = vm.intern("Landroid/graphics/drawable/GradientDrawable$Orientation;");
    let name = vm.intern("LEFT_RIGHT");
    let direction = vm
        .static_field_get(dexvm::vm::FieldRef {
            class_desc: ty,
            name,
            ty,
        })
        .unwrap();
    assert!(!direction.is_null_ref());
    vm.invoke_virtual_args(
        drawable,
        "setOrientation",
        "(Landroid/graphics/drawable/GradientDrawable$Orientation;)V",
        vec![direction],
    )
    .unwrap();
    vm.gc(&[drawable.as_obj()]);
    let read = vm
        .invoke_virtual_args(
            drawable,
            "getOrientation",
            "()Landroid/graphics/drawable/GradientDrawable$Orientation;",
            vec![],
        )
        .unwrap();
    assert_eq!(read, direction);
}

#[test]
fn prompt_typeface_preserves_view_state_and_layout_after_collection() {
    let package = include_bytes!("../../../Tests/Fixtures/isolation-http.cs3");
    let mut runtime = Runtime::prepare(package, &libraries()).unwrap();
    let vm = runtime.context.vm();
    custom_settings::install_prompt_styles(vm).unwrap();
    let class = vm
        .ensure_class_by_desc("Landroid/widget/TextView;")
        .unwrap();
    let view = JValue::Obj(vm.alloc_instance(class).unwrap());
    vm.invoke_virtual_args(
        view,
        "<init>",
        "(Landroid/content/Context;)V",
        vec![JValue::Null],
    )
    .unwrap();
    let text = vm.alloc_string("Title");
    vm.invoke_virtual_args(view, "setText", "(Ljava/lang/CharSequence;)V", vec![text])
        .unwrap();
    let face = vm
        .invoke_virtual_args(view, "getTypeface", "()Landroid/graphics/Typeface;", vec![])
        .unwrap();
    vm.invoke_virtual_args(
        view,
        "setTypeface",
        "(Landroid/graphics/Typeface;)V",
        vec![face],
    )
    .unwrap();
    let class = vm
        .ensure_class_by_desc("Landroid/widget/LinearLayout$LayoutParams;")
        .unwrap();
    let layout = JValue::Obj(vm.alloc_instance(class).unwrap());
    vm.invoke_virtual_args(
        layout,
        "<init>",
        "(II)V",
        vec![JValue::Int(42), JValue::Int(-2)],
    )
    .unwrap();
    vm.invoke_virtual_args(
        view,
        "setLayoutParams",
        "(Landroid/view/ViewGroup$LayoutParams;)V",
        vec![layout],
    )
    .unwrap();
    vm.gc(&[view.as_obj()]);
    assert_eq!(
        vm.invoke_virtual_args(view, "getText", "()Ljava/lang/CharSequence;", vec![])
            .unwrap(),
        text
    );
    assert_eq!(
        vm.invoke_virtual_args(view, "getTypeface", "()Landroid/graphics/Typeface;", vec![])
            .unwrap(),
        face
    );
    assert_eq!(
        vm.invoke_virtual_args(view, "getWidth", "()I", vec![])
            .unwrap(),
        JValue::Int(42)
    );
}

#[test]
fn sheet_fragment_uses_a_real_dialog_and_retains_behavior_across_gc() {
    let package = include_bytes!("../../../Tests/Fixtures/isolation-http.cs3");
    let mut runtime = Runtime::prepare(package, &libraries()).unwrap();
    runtime.set_browser(|request| match request["command"]["op"].as_str() {
        Some("available") => Ok(json!({"available":true})),
        Some("create") => Ok(json!({"session":"sheet-fixture"})),
        Some("dialog") => Ok(json!({})),
        _ => Err("unexpected browser command".into()),
    });
    let vm = runtime.context.vm();
    custom_settings::install_prompt_styles(vm).unwrap();
    let activity = dexvm::vm::browser::activity(vm).unwrap();
    let manager = vm
        .invoke_virtual_args(
            activity,
            "getSupportFragmentManager",
            "()Landroidx/fragment/app/FragmentManager;",
            vec![],
        )
        .unwrap();
    let class = vm
        .ensure_class_by_desc("Lcom/google/android/material/bottomsheet/BottomSheetDialogFragment;")
        .unwrap();
    let fragment = JValue::Obj(vm.alloc_instance(class).unwrap());
    vm.invoke_virtual_args(fragment, "<init>", "()V", vec![])
        .unwrap();
    let tag = vm.alloc_string("sheet");
    // No browser attached: show must fail and roll back the transaction.
    assert!(vm
        .invoke_virtual_args(
            fragment,
            "show",
            "(Landroidx/fragment/app/FragmentManager;Ljava/lang/String;)V",
            vec![manager, tag]
        )
        .is_err());
    assert_eq!(
        vm.invoke_virtual_args(
            manager,
            "findFragmentByTag",
            "(Ljava/lang/String;)Landroidx/fragment/app/Fragment;",
            vec![tag]
        )
        .unwrap(),
        JValue::Null
    );
    let class = vm
        .ensure_class_by_desc("Lcom/google/android/material/bottomsheet/BottomSheetDialog;")
        .unwrap();
    let dialog = JValue::Obj(vm.alloc_instance(class).unwrap());
    vm.invoke_virtual_args(
        dialog,
        "<init>",
        "(Landroid/content/Context;)V",
        vec![activity],
    )
    .unwrap();
    let signature = "()Lcom/google/android/material/bottomsheet/BottomSheetBehavior;";
    let behavior = vm
        .invoke_virtual_args(dialog, "getBehavior", signature, vec![])
        .unwrap();
    vm.invoke_virtual_args(behavior, "setState", "(I)V", vec![JValue::Int(3)])
        .unwrap();
    vm.invoke_virtual_args(behavior, "setPeekHeight", "(I)V", vec![JValue::Int(320)])
        .unwrap();
    vm.invoke_virtual_args(behavior, "setSkipCollapsed", "(Z)V", vec![JValue::Int(1)])
        .unwrap();
    vm.gc(&[dialog.as_obj()]);
    assert_eq!(
        behavior,
        vm.invoke_virtual_args(dialog, "getBehavior", signature, vec![])
            .unwrap()
    );
    for (name, sig, value) in [
        ("getState", "()I", 3),
        ("getPeekHeight", "()I", 320),
        ("getSkipCollapsed", "()Z", 1),
    ] {
        assert_eq!(
            vm.invoke_virtual_args(behavior, name, sig, vec![]).unwrap(),
            JValue::Int(value)
        );
    }
    let class = vm.ensure_class_by_desc("Landroid/webkit/WebView;").unwrap();
    let browser = JValue::Obj(vm.alloc_instance(class).unwrap());
    vm.invoke_virtual_args(
        browser,
        "<init>",
        "(Landroid/content/Context;)V",
        vec![activity],
    )
    .unwrap();
    vm.invoke_virtual_args(
        dialog,
        "setContentView",
        "(Landroid/view/View;)V",
        vec![browser],
    )
    .unwrap();
    vm.invoke_virtual_args(dialog, "show", "()V", vec![])
        .unwrap();
    assert_eq!(
        vm.invoke_virtual_args(dialog, "isShowing", "()Z", vec![])
            .unwrap(),
        JValue::Int(1)
    );
    vm.invoke_virtual_args(behavior, "setState", "(I)V", vec![JValue::Int(5)])
        .unwrap();
    assert_eq!(
        vm.invoke_virtual_args(dialog, "isShowing", "()Z", vec![])
            .unwrap(),
        JValue::Int(0)
    );
    assert!(vm
        .invoke_virtual_args(behavior, "setState", "(I)V", vec![JValue::Int(2)])
        .is_err());
}

#[test]
fn prompt_controls_retain_independent_tints_and_text_options() {
    let package = include_bytes!("../../../Tests/Fixtures/isolation-http.cs3");
    let mut runtime = Runtime::prepare(package, &libraries()).unwrap();
    let vm = runtime.context.vm();
    custom_settings::install_prompt_styles(vm).unwrap();
    let class = vm
        .ensure_class_by_desc("Landroid/widget/ProgressBar;")
        .unwrap();
    let bar = JValue::Obj(vm.alloc_instance(class).unwrap());
    vm.invoke_virtual_args(
        bar,
        "<init>",
        "(Landroid/content/Context;)V",
        vec![JValue::Null],
    )
    .unwrap();
    let colors = "Landroid/content/res/ColorStateList;";
    for (setter, argb) in [
        ("setProgressTintList", -65536),
        ("setIndeterminateTintList", -16711936),
    ] {
        let color = vm
            .invoke_static(
                colors,
                "valueOf",
                "(I)Landroid/content/res/ColorStateList;",
                vec![JValue::Int(argb)],
            )
            .unwrap();
        vm.invoke_virtual_args(
            bar,
            setter,
            "(Landroid/content/res/ColorStateList;)V",
            vec![color],
        )
        .unwrap();
    }
    vm.gc(&[bar.as_obj()]);
    for (getter, argb) in [
        ("getProgressTintList", -65536),
        ("getIndeterminateTintList", -16711936),
    ] {
        let color = vm
            .invoke_virtual_args(
                bar,
                getter,
                "()Landroid/content/res/ColorStateList;",
                vec![],
            )
            .unwrap();
        assert_eq!(
            vm.invoke_virtual_args(color, "getDefaultColor", "()I", vec![])
                .unwrap(),
            JValue::Int(argb)
        );
    }
    let class = vm.ensure_class_by_desc("Landroid/widget/Button;").unwrap();
    let button = JValue::Obj(vm.alloc_instance(class).unwrap());
    vm.invoke_virtual_args(
        button,
        "<init>",
        "(Landroid/content/Context;)V",
        vec![JValue::Null],
    )
    .unwrap();
    vm.invoke_virtual_args(button, "setAllCaps", "(Z)V", vec![JValue::Int(1)])
        .unwrap();
    vm.invoke_virtual_args(
        button,
        "setTransformationMethod",
        "(Landroid/text/method/TransformationMethod;)V",
        vec![JValue::Null],
    )
    .unwrap();
    assert_eq!(
        vm.invoke_virtual_args(button, "isAllCaps", "()Z", vec![])
            .unwrap(),
        JValue::Int(0)
    );
    vm.invoke_virtual_args(button, "setAlpha", "(F)V", vec![JValue::Float(0.75)])
        .unwrap();
    assert_eq!(
        vm.invoke_virtual_args(button, "getAlpha", "()F", vec![])
            .unwrap(),
        JValue::Float(0.75)
    );
}
