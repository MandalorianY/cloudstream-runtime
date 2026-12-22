use super::*;
use serde_json::json;
use JValue::{Float as F, Int as I, Long as J, Null};

#[test]
fn seekbar_clamps_then_notifies_only_changed_programmatic_progress() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let class = "Lfixture/ProgressListener;";
    vm.register_native(ne!(
        class,
        "onProgressChanged",
        "(Landroid/widget/SeekBar;IZ)V",
        true,
        |vm, a| {
            assert_eq!(a[3], I(0));
            assert_eq!(vm.instance_field(a[1].as_obj(), "progress"), Some(a[2]));
            require_payload!(mut vm, a[0] => Native::List(events));
            events.push(a[2]);
            Ok(Null)
        }
    ))
    .unwrap();
    let listener = alloc(&mut vm, class, Native::List(vec![])).unwrap();
    let seek = widget(&mut vm, "Landroid/widget/SeekBar;", Null);
    let set = |vm: &mut Vm, listener| {
        inv_virt(
            vm,
            seek,
            "setOnSeekBarChangeListener",
            "(Landroid/widget/SeekBar$OnSeekBarChangeListener;)V",
            &[listener],
        )
        .unwrap()
    };
    set(&mut vm, listener);
    vm.gc(&[seek.as_obj()]);
    for (name, value) in [
        ("setProgress", 120),
        ("setProgress", 100),
        ("setMax", 42),
        ("setProgress", -2),
    ] {
        inv_virt(&mut vm, seek, name, "(I)V", &[I(value)]).unwrap();
    }
    set(&mut vm, Null);
    inv_virt(&mut vm, seek, "setProgress", "(I)V", &[I(11)]).unwrap();
    assert_eq!(
        inv_virt(&mut vm, seek, "getProgress", "()I", &[]).unwrap(),
        I(11)
    );
    assert!(
        matches!(payload(&vm, listener),Some(Native::List(events)) if events == &[I(100),I(42),I(0)])
    );
}

#[test]
fn builder_show_neutral_click_and_cancel_have_distinct_callbacks() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.browser = Some(std::rc::Rc::new(|_| {
        Ok(json!({"available":true,"session":"fixture"}))
    }));
    let activity = crate::vm::browser::activity(&mut vm).unwrap();
    let page = opaque_object(&mut vm, "Landroid/webkit/WebView;").unwrap();
    super::super::browser::webview_init(&mut vm, &[page, activity]).unwrap();
    let builder = opaque_object(&mut vm, "Landroid/app/AlertDialog$Builder;").unwrap();
    dialog_init(&mut vm, &[builder, activity]).unwrap();
    content(&mut vm, &[builder, page]).unwrap();
    let class = "Lfixture/DialogEvents;";
    vm.register_native(ne!(
        class,
        "onClick",
        "(Landroid/content/DialogInterface;I)V",
        true,
        |vm, a| {
            require_payload!(mut vm, a[0] => Native::List(events));
            events.push(a[2]);
            Ok(Null)
        }
    ))
    .unwrap();
    vm.register_native(ne!(
        class,
        "onCancel",
        "(Landroid/content/DialogInterface;)V",
        true,
        |vm, a| {
            require_payload!(mut vm, a[0] => Native::List(events));
            events.push(I(0));
            Ok(Null)
        }
    ))
    .unwrap();
    let listener = alloc(&mut vm, class, Native::List(vec![])).unwrap();
    let label = new_str(&mut vm, "Later");
    inv_virt(
        &mut vm,
        builder,
        "setOnCancelListener",
        "(Landroid/content/DialogInterface$OnCancelListener;)Landroid/app/AlertDialog$Builder;",
        &[listener],
    )
    .unwrap();
    inv_virt(&mut vm,builder,"setNeutralButton","(Ljava/lang/CharSequence;Landroid/content/DialogInterface$OnClickListener;)Landroid/app/AlertDialog$Builder;",&[label,listener]).unwrap();
    let present =
        |vm: &mut Vm| inv_virt(vm, builder, "show", "()Landroid/app/AlertDialog;", &[]).unwrap();
    let first = present(&mut vm);
    cancel(&mut vm, &[first]).unwrap();
    cancel(&mut vm, &[first]).unwrap();
    let second = present(&mut vm);
    assert_ne!(first, second);
    vm.gc(&[second.as_obj()]);
    let button = dialog_button(&mut vm, &[second, I(-3)]).unwrap();
    assert!(!button.is_null_ref());
    dialog_action(
        &mut vm,
        page,
        &json!({"id":button.as_obj(),"label":"Later"}),
    )
    .unwrap();
    assert_eq!(is_showing(&mut vm, &[second]).unwrap(), I(0));
    assert!(matches!(payload(&vm, listener),Some(Native::List(events)) if events == &[I(0),I(-3)]));
}

#[test]
fn motion_event_retains_single_pointer_and_time_when_copied() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let class = "Landroid/view/MotionEvent;";
    let event = vm
        .invoke_static(
            class,
            "obtain",
            "(JJIFFI)Landroid/view/MotionEvent;",
            vec![J(9), J(12), I(2), F(1.5), F(2.5), I(1)],
        )
        .unwrap();
    let copy = vm
        .invoke_static(
            class,
            "obtain",
            "(Landroid/view/MotionEvent;)Landroid/view/MotionEvent;",
            vec![event],
        )
        .unwrap();
    for (name, sig, value) in [
        ("getX", "()F", F(1.5)),
        ("getY", "()F", F(2.5)),
        ("getAction", "()I", I(2)),
        ("getEventTime", "()J", J(12)),
        ("getDownTime", "()J", J(9)),
        ("getMetaState", "()I", I(1)),
    ] {
        assert_eq!(
            vm.invoke_virtual_args(copy, name, sig, vec![]).unwrap(),
            value
        );
    }
}

#[test]
fn dialog_actions_validate_labels_and_detach_the_view_tree() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.browser = Some(std::rc::Rc::new(|_| {
        Ok(json!({"available":true,"session":"fixture"}))
    }));
    let activity = crate::vm::browser::activity(&mut vm).unwrap();
    let page = opaque_object(&mut vm, "Landroid/webkit/WebView;").unwrap();
    super::super::browser::webview_init(&mut vm, &[page, activity]).unwrap();
    let root = opaque_object(&mut vm, "Landroid/widget/FrameLayout;").unwrap();
    view_init(&mut vm, &[root, activity]).unwrap();
    add(&mut vm, &[root, page]).unwrap();
    let builder = opaque_object(&mut vm, "Landroid/app/AlertDialog$Builder;").unwrap();
    dialog_init(&mut vm, &[builder, activity]).unwrap();
    content(&mut vm, &[builder, root]).unwrap();
    let label = new_str(&mut vm, "Close");
    let listener_class = "Lfixture/DialogButton;";
    vm.register_native(NativeEntry {
        class: listener_class,
        name: "onClick",
        sig: "(Landroid/content/DialogInterface;I)V",
        instance: true,
        f: |vm, a| {
            require_payload!(mut vm, a[0] => Native::List(values));
            values.push(a[2]);
            Ok(Null)
        },
    })
    .unwrap();
    let listener = alloc(&mut vm, listener_class, Native::List(vec![])).unwrap();
    vm.invoke_virtual_args(builder,"setNegativeButton","(Ljava/lang/CharSequence;Landroid/content/DialogInterface$OnClickListener;)Landroid/app/AlertDialog$Builder;",vec![label,listener]).unwrap();
    let dialog = vm
        .invoke_virtual_args(builder, "create", "()Landroid/app/AlertDialog;", vec![])
        .unwrap();
    show(&mut vm, &[dialog]).unwrap();
    let button = dialog_button(&mut vm, &[dialog, I(-2)]).unwrap();
    vm.gc(&[dialog.as_obj()]);
    let attached = |vm: &mut Vm| {
        vm.invoke_static(
            "Landroidx/core/view/ViewCompat;",
            "isAttachedToWindow",
            "(Landroid/view/View;)Z",
            vec![page],
        )
        .unwrap()
    };
    assert_eq!(attached(&mut vm), I(1));
    vm.invoke_virtual_args(root, "setDescendantFocusability", "(I)V", vec![I(0x60000)])
        .unwrap();
    assert_eq!(focus(&mut vm, &[page]).unwrap(), I(0));
    assert!(!properties(&mut vm, root).unwrap().layout_requested);
    request_layout(&mut vm, &[page]).unwrap();
    assert!(properties(&mut vm, root).unwrap().layout_requested);
    for (text, state) in [("Wrong", 1), ("Close", 0), ("Close", 0)] {
        dialog_action(&mut vm, page, &json!({"id":button.as_obj(),"label":text})).unwrap();
        assert_eq!(attached(&mut vm), I(state));
    }
    assert!(matches!(payload(&vm,listener),Some(Native::List(values)) if values == &[I(-2)]));
}

fn widget(vm: &mut Vm, class: &str, host: JValue) -> JValue {
    let v = opaque_object(vm, class).unwrap();
    inv_virt(vm, v, "<init>", "(Landroid/content/Context;)V", &[host]).unwrap();
    v
}

#[test]
fn nested_focus_and_tag_search_only_include_descendants() {
    with_vm(|vm| {
        let host = opaque_object(vm, "Landroid/app/Activity;").unwrap();
        super::super::activity_init(vm, &[host]).unwrap();
        let root = widget(vm, "Landroid/widget/FrameLayout;", host);
        let row = widget(vm, "Landroid/widget/LinearLayout;", host);
        let button = widget(vm, "Landroid/widget/Button;", host);
        let peer = widget(vm, "Landroid/widget/Button;", host);
        add(vm, &[root, row]).unwrap();
        add(vm, &[row, button]).unwrap();
        add(vm, &[root, peer]).unwrap();
        let tag = new_str(vm, "button");
        inv_virt(vm, button, "setTag", "(Ljava/lang/Object;)V", &[tag]).unwrap();
        let key = new_str(vm, "button");
        assert_eq!(
            inv_virt(
                vm,
                root,
                "findViewWithTag",
                "(Ljava/lang/Object;)Landroid/view/View;",
                &[key]
            )
            .unwrap(),
            button
        );
        assert_eq!(
            inv_virt(vm, button, "requestFocus", "()Z", &[]).unwrap(),
            I(1)
        );
        assert_eq!(
            inv_virt(vm, row, "findFocus", "()Landroid/view/View;", &[]).unwrap(),
            button
        );
        inv_virt(vm, peer, "clearFocus", "()V", &[]).unwrap();
        assert_eq!(inv_virt(vm, root, "hasFocus", "()Z", &[]).unwrap(), I(1));
        inv_virt(vm, row, "clearFocus", "()V", &[]).unwrap();
        assert_eq!(
            inv_virt(vm, root, "findFocus", "()Landroid/view/View;", &[]).unwrap(),
            Null
        );
    });
}

#[test]
fn inherited_button_attributes_and_measured_size_state() {
    with_vm(|vm| {
        let b = widget(vm, "Landroid/widget/Button;", Null);
        inv_virt(vm, b, "setTextSize", "(IF)V", &[I(4), F(0.5)]).unwrap();
        assert_eq!(inv_virt(vm, b, "getTextSize", "()F", &[]).unwrap(), F(80.0));
        inv_virt(vm, b, "setTextIsSelectable", "(Z)V", &[I(1)]).unwrap();
        assert_eq!(
            inv_virt(vm, b, "isTextSelectable", "()Z", &[]).unwrap(),
            I(1)
        );
        inv_virt(vm, b, "setPadding", "(IIII)V", &[I(4), I(5), I(7), I(9)]).unwrap();
        assert_eq!(
            inv_virt(vm, b, "getPaddingRight", "()I", &[]).unwrap(),
            I(7)
        );
        let limited = I(i32::MIN | 12);
        assert_eq!(
            vm.invoke_static(
                "Landroid/view/View$MeasureSpec;",
                "getSize",
                "(I)I",
                vec![limited]
            )
            .unwrap(),
            I(12)
        );
        assert_eq!(
            vm.invoke_static(
                "Landroid/view/View;",
                "resolveSizeAndState",
                "(III)I",
                vec![I(99), limited, I(0x02000001)]
            )
            .unwrap(),
            I(0x0300000c)
        );
    });
}

#[test]
fn image_dimensions_and_drawable_are_owned_per_view() {
    with_vm(|vm| {
        let image = widget(vm, "Landroid/widget/ImageView;", Null);
        assert_eq!(
            inv_virt(vm, image, "getMaxHeight", "()I", &[]).unwrap(),
            I(i32::MAX)
        );
        inv_virt(vm, image, "setMaxHeight", "(I)V", &[I(171)]).unwrap();
        inv_virt(vm, image, "setAdjustViewBounds", "(Z)V", &[I(1)]).unwrap();
        assert_eq!(
            inv_virt(vm, image, "getAdjustViewBounds", "()Z", &[]).unwrap(),
            I(1)
        );
        assert_eq!(
            inv_virt(vm, image, "getMaxHeight", "()I", &[]).unwrap(),
            I(171)
        );
        let bitmap = opaque_object(vm, "Landroid/graphics/Bitmap;").unwrap();
        inv_virt(
            vm,
            image,
            "setImageBitmap",
            "(Landroid/graphics/Bitmap;)V",
            &[bitmap],
        )
        .unwrap();
        vm.gc(&[image.as_obj()]);
        let drawable = inv_virt(
            vm,
            image,
            "getDrawable",
            "()Landroid/graphics/drawable/Drawable;",
            &[],
        )
        .unwrap();
        assert_eq!(
            inv_virt(
                vm,
                drawable,
                "getBitmap",
                "()Landroid/graphics/Bitmap;",
                &[]
            )
            .unwrap(),
            bitmap
        );
    });
}

#[test]
fn direct_click_does_not_toggle_or_swallow_long_click_result() {
    with_vm(|vm| {
        let check = widget(vm, "Landroid/widget/CheckBox;", Null);
        assert_eq!(
            inv_virt(vm, check, "callOnClick", "()Z", &[]).unwrap(),
            I(0)
        );
        assert_eq!(inv_virt(vm, check, "isChecked", "()Z", &[]).unwrap(), I(0));
        let callback = "Landroid/view/View$OnLongClickListener;";
        vm.register_platform_method(
            callback,
            "onLongClick",
            "(Landroid/view/View;)Z",
            true,
            |vm, a| inv_virt(vm, a[1], "isChecked", "()Z", &[]),
        )
        .unwrap();
        let listener = opaque_object(vm, callback).unwrap();
        inv_virt(
            vm,
            check,
            "setOnLongClickListener",
            "(Landroid/view/View$OnLongClickListener;)V",
            &[listener],
        )
        .unwrap();
        assert_eq!(
            inv_virt(vm, check, "performLongClick", "()Z", &[]).unwrap(),
            I(0)
        );
        inv_virt(vm, check, "performClick", "()Z", &[]).unwrap();
        assert_eq!(
            inv_virt(vm, check, "performLongClick", "()Z", &[]).unwrap(),
            I(1)
        );
    });
}

#[test]
fn filters_truncate_utf16_only_at_codepoint_boundaries() {
    with_vm(|vm| {
        let text = widget(vm, "Landroid/widget/EditText;", Null);
        let filter = opaque_object(vm, "Landroid/text/InputFilter$LengthFilter;").unwrap();
        inv_virt(vm, filter, "<init>", "(I)V", &[I(2)]).unwrap();
        let filters = alloc_arr(vm, "Landroid/text/InputFilter;", 1, || {
            ArrayData::Obj(vec![filter])
        })
        .unwrap();
        inv_virt(
            vm,
            text,
            "setFilters",
            "([Landroid/text/InputFilter;)V",
            &[filters],
        )
        .unwrap();
        for (src, want) in [("a😀", "a"), ("😀x", "😀"), ("ab", "ab")] {
            let value = new_str(vm, src);
            inv_virt(vm, text, "setText", "(Ljava/lang/CharSequence;)V", &[value]).unwrap();
            let result = inv_virt(vm, text, "getText", "()Ljava/lang/CharSequence;", &[]).unwrap();
            assert_eq!(jstr(vm, result).unwrap(), want);
        }
    })
}

#[test]
fn view_geometry_callbacks_scroll_and_clip_descendants() {
    with_vm(|vm| {
        let class = "Lfixture/BoundsListener;";
        vm.register_native(ne!(
            class,
            "onLayoutChange",
            "(Landroid/view/View;IIIIIIII)V",
            true,
            |vm, a| {
                require_payload!(mut vm, a[0] => Native::List(events));
                events.push(a[5]);
                Ok(Null)
            }
        ))
        .unwrap();
        let listener = alloc(vm, class, Native::List(vec![])).unwrap();
        let root = widget(vm, "Landroid/widget/ScrollView;", Null);
        let child = widget(vm, "Landroid/widget/TextView;", Null);
        add(vm, &[root, child]).unwrap();
        let sig = "(Landroid/view/View$OnLayoutChangeListener;)V";
        inv_virt(vm, child, "addOnLayoutChangeListener", sig, &[listener]).unwrap();
        vm.gc(&[root.as_obj()]);
        let bounds = [I(0), I(0), I(100), I(50)];
        inv_virt(vm, root, "layout", "(IIII)V", &bounds).unwrap();
        inv_virt(vm, child, "layout", "(IIII)V", &[I(0), I(0), I(90), I(160)]).unwrap();
        inv_virt(vm, child, "removeOnLayoutChangeListener", sig, &[listener]).unwrap();
        inv_virt(vm, child, "layout", "(IIII)V", &[I(0), I(0), I(90), I(140)]).unwrap();
        assert!(matches!(payload(vm,listener),Some(Native::List(events)) if events==&[I(160)]));
        assert_eq!(
            inv_virt(vm, root, "canScrollVertically", "(I)Z", &[I(1)]).unwrap(),
            I(1)
        );
        inv_virt(vm, root, "scrollBy", "(II)V", &[I(0), I(500)]).unwrap();
        assert_eq!(inv_virt(vm, root, "getScrollY", "()I", &[]).unwrap(), I(90));
        assert_eq!(
            inv_virt(vm, root, "fullScroll", "(I)Z", &[I(130)]).unwrap(),
            I(0)
        );
        let rect = opaque_object(vm, "Landroid/graphics/Rect;").unwrap();
        assert_eq!(
            inv_virt(
                vm,
                child,
                "getGlobalVisibleRect",
                "(Landroid/graphics/Rect;)Z",
                &[rect]
            )
            .unwrap(),
            I(1)
        );
        assert_eq!(vm.instance_field(rect.as_obj(), "bottom"), Some(I(50)));
        for changed in [1, 0] {
            let result = inv_virt(
                vm,
                child,
                "requestRectangleOnScreen",
                "(Landroid/graphics/Rect;Z)Z",
                &[rect, I(1)],
            )
            .unwrap();
            assert_eq!(result, I(changed));
            assert_eq!(inv_virt(vm, root, "getScrollY", "()I", &[]).unwrap(), I(0));
        }
        inv_virt(
            vm,
            root,
            "measureChild",
            "(Landroid/view/View;II)V",
            &[child, I(0x40000040), I(0x40000020)],
        )
        .unwrap();
        assert_eq!(properties(vm, child).unwrap().measured, [64, 32]);
    })
}

#[test]
fn observer_detach_kills_old_tree_and_releases_callbacks() {
    with_vm(|vm| {
        let class = "Lfixture/WindowListener;";
        vm.register_native(ne!(class, "onWindowFocusChanged", "(Z)V", true, |vm, a| {
            require_payload!(mut vm, a[0] => Native::List(events));
            events.push(a[1]);
            Ok(Null)
        }))
        .unwrap();
        let listener = alloc(vm, class, Native::List(vec![])).unwrap();
        let view = widget(vm, "Landroid/widget/TextView;", Null);
        let observer = tree_observer(vm, &[view]).unwrap();
        let sig = "(Landroid/view/ViewTreeObserver$OnWindowFocusChangeListener;)V";
        inv_virt(
            vm,
            observer,
            "addOnWindowFocusChangeListener",
            sig,
            &[listener],
        )
        .unwrap();
        vm.gc(&[view.as_obj()]);
        geometry::attachment(vm, view, true).unwrap();
        inv_virt(
            vm,
            observer,
            "removeOnWindowFocusChangeListener",
            sig,
            &[listener],
        )
        .unwrap();
        geometry::attachment(vm, view, false).unwrap();
        assert!(matches!(payload(vm,listener),Some(Native::List(events)) if events==&[I(1)]));
        assert_eq!(inv_virt(vm, observer, "isAlive", "()Z", &[]).unwrap(), I(0));
        assert_ne!(tree_observer(vm, &[view]).unwrap(), observer);
    })
}

#[test]
fn compat_insets_union_uses_immutable_snapshots() {
    with_vm(|vm| {
        let b = opaque_object(vm, "Landroidx/core/view/WindowInsetsCompat$Builder;").unwrap();
        inv_virt(vm, b, "<init>", "()V", &[]).unwrap();
        for (bit, edges) in [(1, [0, 20, 0, 0]), (2, [4, 0, 0, 8])] {
            let v = insets::of(vm, &edges.map(I)).unwrap();
            inv_virt(
                vm,
                b,
                "setInsets",
                "(ILandroidx/core/graphics/Insets;)Landroidx/core/view/WindowInsetsCompat$Builder;",
                &[I(bit), v],
            )
            .unwrap();
        }
        let first = insets::build(vm, &[b]).unwrap();
        insets::visible(vm, &[b, I(1), I(0)]).unwrap();
        let second = insets::build(vm, &[b]).unwrap();
        for (obj, top) in [(first, 20), (second, 0)] {
            let v = inv_virt(
                vm,
                obj,
                "getInsets",
                "(I)Landroidx/core/graphics/Insets;",
                &[I(7)],
            )
            .unwrap();
            assert_eq!(vm.instance_field(v.as_obj(), "top"), Some(I(top)));
            assert_eq!(vm.instance_field(v.as_obj(), "bottom"), Some(I(8)));
        }
    });
}

#[test]
fn grid_measurement_sums_track_extents_with_margins() {
    with_vm(|vm| {
        let parent = widget(vm, "Landroid/widget/GridLayout;", Null);
        inv_virt(vm, parent, "setColumnCount", "(I)V", &[I(2)]).unwrap();
        for width in [10, 20, 15] {
            let v = widget(vm, "Landroid/view/View;", Null);
            let lp = opaque_object(vm, "Landroid/widget/GridLayout$LayoutParams;").unwrap();
            inv_virt(vm, lp, "<init>", "()V", &[]).unwrap();
            inv_virt(vm, lp, "setMargins", "(IIII)V", &[I(1), I(0), I(1), I(0)]).unwrap();
            vm.instance_field_set(lp.as_obj(), "width", I(width));
            vm.instance_field_set(lp.as_obj(), "height", I(10));
            add(vm, &[parent, v, lp]).unwrap();
        }
        inv_virt(vm, parent, "measure", "(II)V", &[I(0), I(0)]).unwrap();
        assert_eq!(properties(vm, parent).unwrap().measured, [39, 20]);
    });
}

#[test]
fn grid_bounds_share_the_largest_edge_and_defaults_respect_explicit_zero() {
    with_vm(|vm| {
        let grid = widget(vm, "Landroid/widget/GridLayout;", Null);
        inv_virt(vm, grid, "setColumnCount", "(I)V", &[I(1)]).unwrap();
        inv_virt(vm, grid, "setUseDefaultMargins", "(Z)V", &[I(1)]).unwrap();
        for (width, margins) in [(20, Some(0)), (10, Some(9)), (5, None)] {
            let item = widget(vm, "Landroid/view/View;", Null);
            let lp = opaque_object(vm, "Landroid/widget/GridLayout$LayoutParams;").unwrap();
            inv_virt(vm, lp, "<init>", "()V", &[]).unwrap();
            if let Some(left) = margins {
                inv_virt(
                    vm,
                    lp,
                    "setMargins",
                    "(IIII)V",
                    &[I(left), I(0), I(0), I(0)],
                )
                .unwrap();
            }
            vm.instance_field_set(lp.as_obj(), "width", I(width));
            vm.instance_field_set(lp.as_obj(), "height", I(10));
            add(vm, &[grid, item, lp]).unwrap();
        }
        for (mode, width) in [(1, 20), (0, 33)] {
            inv_virt(vm, grid, "setAlignmentMode", "(I)V", &[I(mode)]).unwrap();
            inv_virt(vm, grid, "measure", "(II)V", &[I(0), I(0)]).unwrap();
            assert_eq!(properties(vm, grid).unwrap().measured, [width, 38]);
        }
    });
}

#[test]
fn layout_snapshot_uses_utf16_newlines_and_current_text_size() {
    with_vm(|vm| {
        let v = widget(vm, "Landroid/widget/TextView;", Null);
        let text = new_str(vm, "🚀\nx\n");
        text_set(vm, &[v, text]).unwrap();
        inv_virt(vm, v, "setTextSize", "(IF)V", &[I(0), F(20.0)]).unwrap();
        let layout = inv_virt(vm, v, "getLayout", "()Landroid/text/Layout;", &[]).unwrap();
        assert_eq!(
            inv_virt(vm, layout, "getLineForOffset", "(I)I", &[I(2)]).unwrap(),
            I(0)
        );
        assert_eq!(
            inv_virt(vm, layout, "getLineForOffset", "(I)I", &[I(3)]).unwrap(),
            I(1)
        );
        assert_eq!(
            inv_virt(vm, layout, "getLineTop", "(I)I", &[I(2)]).unwrap(),
            I(40)
        );
        assert_eq!(
            inv_virt(vm, layout, "getHeight", "()I", &[]).unwrap(),
            I(60)
        );
    });
}

#[test]
fn dialog_list_validates_label_and_reports_original_position() {
    with_vm(|vm| {
        vm.browser = Some(std::rc::Rc::new(|_| {
            Ok(json!({"available":true,"session":"fixture"}))
        }));
        let activity = crate::vm::browser::activity(vm).unwrap();
        let page = opaque_object(vm, "Landroid/webkit/WebView;").unwrap();
        super::super::browser::webview_init(vm, &[page, activity]).unwrap();
        let builder = opaque_object(vm, "Landroid/app/AlertDialog$Builder;").unwrap();
        dialog_init(vm, &[builder, activity]).unwrap();
        content(vm, &[builder, page]).unwrap();
        let class = "Lfixture/ItemCallback;";
        vm.register_native(ne!(
            class,
            "onClick",
            "(Landroid/content/DialogInterface;I)V",
            true,
            |vm, a| {
                require_payload!(mut vm,a[0]=>Native::List(events));
                events.push(a[2]);
                Ok(Null)
            }
        ))
        .unwrap();
        let listener = alloc(vm, class, Native::List(vec![])).unwrap();
        let labels = vec![new_str(vm, "A"), new_str(vm, "B")];
        let items = object_array(vm, "Ljava/lang/CharSequence;", labels).unwrap();
        inv_virt(vm,builder,"setItems","([Ljava/lang/CharSequence;Landroid/content/DialogInterface$OnClickListener;)Landroid/app/AlertDialog$Builder;",&[items,listener]).unwrap();
        let dialog = builder_show(vm, &[builder]).unwrap();
        vm.gc(&[dialog.as_obj()]);
        let Some(Native::AndroidDialog(d)) = payload(vm, dialog) else {
            panic!()
        };
        let id = d.item_buttons[1].as_obj();
        dialog_action(vm, page, &json!({"id":id,"label":"A"})).unwrap();
        assert_eq!(is_showing(vm, &[dialog]).unwrap(), I(1));
        dialog_action(vm, page, &json!({"id":id,"label":"B"})).unwrap();
        assert_eq!(is_showing(vm, &[dialog]).unwrap(), I(0));
        assert!(matches!(payload(vm,listener),Some(Native::List(values)) if values==&[I(1)]));
    });
}

#[test]
fn material_widgets_keep_per_instance_style_and_layout() {
    with_vm(|vm| {
        let class = "Lcom/google/android/material/button/MaterialButton;";
        let first = widget(vm, class, Null);
        let second = widget(vm, class, Null);
        inv_virt(vm, first, "setCornerRadius", "(I)V", &[I(13)]).unwrap();
        assert_eq!(
            inv_virt(vm, first, "getCornerRadius", "()I", &[]).unwrap(),
            I(13)
        );
        assert_eq!(
            inv_virt(vm, second, "getCornerRadius", "()I", &[]).unwrap(),
            I(0)
        );
        let bar = widget(vm, "Landroidx/appcompat/widget/ButtonBarLayout;", Null);
        inv_virt(vm, bar, "setOrientation", "(I)V", &[I(1)]).unwrap();
        inv_virt(vm, bar, "setAllowStacking", "(Z)V", &[I(0)]).unwrap();
        assert_eq!(
            inv_virt(vm, bar, "getOrientation", "()I", &[]).unwrap(),
            I(0)
        );
        inv_virt(vm, bar, "setPadding", "(IIII)V", &[I(1), I(2), I(3), I(4)]).unwrap();
        assert_eq!(
            inv_virt(vm, bar, "getPaddingRight", "()I", &[]).unwrap(),
            I(3)
        );
    });
}
