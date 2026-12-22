use super::*;
use serde_json::json;

use std::{cell::RefCell, rc::Rc};

#[test]
fn view_properties_apply_dependent_transitions() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let text = opaque_object(&mut vm, "Landroid/widget/TextView;").unwrap();
    view_init(&mut vm, &[text, JValue::Null]).unwrap();
    for (setter, value, getter) in [
        ("setFocusableInTouchMode", 1, "isFocusable"),
        ("setFocusable", 0, "isFocusableInTouchMode"),
    ] {
        vm.invoke_virtual_args(text, setter, "(Z)V", vec![JValue::Int(value)])
            .unwrap();
        assert_eq!(
            vm.invoke_virtual_args(text, getter, "()Z", vec![]).unwrap(),
            JValue::Int(value)
        );
    }
    let transform = opaque_object(&mut vm, "Ljava/lang/Object;").unwrap();
    vm.invoke_virtual_args(text, "setAllCaps", "(Z)V", vec![JValue::Int(1)])
        .unwrap();
    vm.invoke_virtual_args(
        text,
        "setTransformationMethod",
        "(Landroid/text/method/TransformationMethod;)V",
        vec![transform],
    )
    .unwrap();
    assert_eq!(properties(&mut vm, text).unwrap().all_caps, JValue::Int(0));
    vm.invoke_virtual_args(text, "setAllCaps", "(Z)V", vec![JValue::Int(1)])
        .unwrap();
    assert!(properties(&mut vm, text)
        .unwrap()
        .transformation
        .is_null_ref());
}

#[test]
fn text_view_keeps_layout_tag_and_content_across_gc() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let text = alloc(&mut vm, "Landroid/widget/TextView;", Native::Opaque).unwrap();
    view_init(&mut vm, &[text, JValue::Null]).unwrap();
    let params = alloc(
        &mut vm,
        "Landroid/widget/LinearLayout$LayoutParams;",
        Native::Opaque,
    )
    .unwrap();
    let tag = new_str(&mut vm, "key");
    let value = new_str(&mut vm, "label");
    text_set(&mut vm, &[text, value]).unwrap();
    vm.invoke_virtual_args(
        text,
        "setLayoutParams",
        "(Landroid/view/ViewGroup$LayoutParams;)V",
        vec![params],
    )
    .unwrap();
    vm.invoke_virtual_args(text, "setTag", "(Ljava/lang/Object;)V", vec![tag])
        .unwrap();
    let listener = alloc(&mut vm, "Ljava/lang/Object;", Native::Opaque).unwrap();
    vm.invoke_virtual_args(
        text,
        "setOnTouchListener",
        "(Landroid/view/View$OnTouchListener;)V",
        vec![listener],
    )
    .unwrap();
    vm.gc(&[text.as_obj()]);
    assert!(matches!(payload(&vm, listener), Some(Native::Opaque)));
    assert_eq!(text_get(&mut vm, &[text]).unwrap(), value);
    let saved = vm
        .invoke_virtual_args(text, "getTag", "()Ljava/lang/Object;", vec![])
        .unwrap();
    assert_eq!(jstr(&mut vm, saved).unwrap(), "key");
    assert_eq!(
        vm.invoke_virtual_args(
            text,
            "getLayoutParams",
            "()Landroid/view/ViewGroup$LayoutParams;",
            vec![]
        )
        .unwrap(),
        params
    );
}

#[test]
fn intent_round_trips_action_uri_and_flags_without_launching_an_activity() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let intent = alloc(&mut vm, "Landroid/content/Intent;", Native::Opaque).unwrap();
    let action = new_str(&mut vm, "android.intent.action.VIEW");
    let uri = alloc(
        &mut vm,
        "Landroid/net/Uri;",
        Native::URI("content://fixture/item".into()),
    )
    .unwrap();
    intent_init(&mut vm, &[intent, action, uri]).unwrap();
    let signature = "(I)Landroid/content/Intent;";
    for (method, mask) in [("addFlags", 1), ("setFlags", 4), ("addFlags", 2)] {
        assert_eq!(
            vm.invoke_virtual_args(intent, method, signature, vec![JValue::Int(mask)])
                .unwrap(),
            intent
        );
    }
    assert_eq!(
        vm.invoke_virtual_args(intent, "getFlags", "()I", vec![])
            .unwrap(),
        JValue::Int(6)
    );
    let action = vm
        .invoke_virtual_args(intent, "getAction", "()Ljava/lang/String;", vec![])
        .unwrap();
    assert_eq!(jstr(&mut vm, action).unwrap(), "android.intent.action.VIEW");
    let data = intent_get_data(&mut vm, &[intent]).unwrap();
    assert_eq!(
        uri_string_of(&mut vm, data).unwrap(),
        "content://fixture/item"
    );
    vm.invoke_virtual_args(
        intent,
        "setData",
        "(Landroid/net/Uri;)Landroid/content/Intent;",
        vec![JValue::Null],
    )
    .unwrap();
    assert!(intent_get_data(&mut vm, &[intent]).unwrap().is_null_ref());
}

#[test]
fn display_uses_host_dimensions() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.environment = Some(std::sync::Arc::new(|_| {
        Ok(json!({"widthPixels": 780,"heightPixels": 1688}))
    }));
    let display = alloc(&mut vm, "Landroid/view/Display;", Native::Opaque).unwrap();
    let point = alloc(&mut vm, "Landroid/graphics/Point;", Native::Opaque).unwrap();
    vm.invoke_virtual_args(
        display,
        "getSize",
        "(Landroid/graphics/Point;)V",
        vec![point],
    )
    .unwrap();
    assert_eq!(
        vm.instance_field(point.as_obj(), "x"),
        Some(JValue::Int(780))
    );
    assert_eq!(
        vm.instance_field(point.as_obj(), "y"),
        Some(JValue::Int(1688))
    );
}

#[test]
fn activity_window_preserves_content_tree_across_gc() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.browser = Some(Rc::new(|_| {
        Ok(json!({"available":true,"session":"fixture"}))
    }));
    let activity = crate::vm::browser::activity(&mut vm).unwrap();
    let window = vm
        .invoke_virtual_args(activity, "getWindow", "()Landroid/view/Window;", vec![])
        .unwrap();
    vm.invoke_virtual_args(
        window,
        "setLayout",
        "(II)V",
        vec![JValue::Int(-1), JValue::Int(280)],
    )
    .unwrap();
    vm.invoke_virtual_args(window, "addFlags", "(I)V", vec![JValue::Int(7)])
        .unwrap();
    vm.invoke_virtual_args(
        window,
        "setFlags",
        "(II)V",
        vec![JValue::Int(8), JValue::Int(10)],
    )
    .unwrap();
    vm.invoke_virtual_args(window, "clearFlags", "(I)V", vec![JValue::Int(1)])
        .unwrap();
    vm.invoke_virtual_args(window, "setDimAmount", "(F)V", vec![JValue::Float(0.5)])
        .unwrap();
    vm.gc(&[activity.as_obj()]);
    let controller = insets_controller(&mut vm, &[window]).unwrap();
    vm.invoke_virtual_args(controller, "hide", "(I)V", vec![JValue::Int(3)])
        .unwrap();
    vm.invoke_virtual_args(controller, "show", "(I)V", vec![JValue::Int(1)])
        .unwrap();
    vm.gc(&[activity.as_obj()]);
    assert_eq!(insets_controller(&mut vm, &[window]).unwrap(), controller);
    assert_eq!(
        vm.instance_field(controller.as_obj(), "hiddenTypes"),
        Some(JValue::Int(2))
    );
    let attrs = window_attributes(&mut vm, &[window]).unwrap().as_obj();
    assert_eq!(vm.instance_field(attrs, "flags"), Some(JValue::Int(12)));
    assert_eq!(vm.instance_field(attrs, "width"), Some(JValue::Int(-1)));
    assert_eq!(vm.instance_field(attrs, "height"), Some(JValue::Int(280)));
    assert_eq!(
        vm.instance_field(attrs, "dimAmount"),
        Some(JValue::Float(0.5))
    );
    assert_eq!(activity_window(&mut vm, &[activity]).unwrap(), window);
    let decor = vm
        .invoke_virtual_args(window, "getDecorView", "()Landroid/view/View;", vec![])
        .unwrap();
    let content =
        activity_find_view(&mut vm, &[activity, JValue::Int(ANDROID_CONTENT_ID)]).unwrap();
    assert_eq!(parent_of(&vm, content), decor);
    assert_eq!(child_count(&mut vm, &[decor]).unwrap(), JValue::Int(1));
    assert_eq!(
        child_at(&mut vm, &[decor, JValue::Int(0)]).unwrap(),
        content
    );
    assert_eq!(
        child_at(&mut vm, &[decor, JValue::Int(-1)]).unwrap(),
        JValue::Null
    );
}

#[test]
fn appcompat_prompt_keeps_a_browser_and_handler_across_gc() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.browser = Some(Rc::new(|_| {
        Ok(json!({"available":true,"session":"fixture"}))
    }));
    let activity = crate::vm::browser::activity(&mut vm).unwrap();
    assert_eq!(
        vm.invoke_virtual_args(activity, "getRequestedOrientation", "()I", vec![])
            .unwrap(),
        JValue::Int(-1)
    );
    vm.invoke_virtual_args(
        activity,
        "setRequestedOrientation",
        "(I)V",
        vec![JValue::Int(6)],
    )
    .unwrap();
    assert_eq!(
        vm.invoke_virtual_args(activity, "getRequestedOrientation", "()I", vec![])
            .unwrap(),
        JValue::Int(6)
    );
    let frame = alloc(&mut vm, "Landroid/widget/FrameLayout;", Native::Opaque).unwrap();
    view_init(&mut vm, &[frame, activity]).unwrap();
    let progress = alloc(&mut vm, "Landroid/widget/ProgressBar;", Native::Opaque).unwrap();
    view_init(&mut vm, &[progress, activity]).unwrap();
    vm.invoke_virtual_args(progress, "setIndeterminate", "(Z)V", vec![JValue::Int(1)])
        .unwrap();
    add(&mut vm, &[frame, progress]).unwrap();
    let view = alloc(&mut vm, "Landroid/webkit/WebView;", Native::Opaque).unwrap();
    super::super::browser::webview_init(&mut vm, &[view, activity]).unwrap();
    add(&mut vm, &[frame, view]).unwrap();
    let handler = vm
        .invoke_virtual_args(view, "getHandler", "()Landroid/os/Handler;", vec![])
        .unwrap();
    let builder = alloc(
        &mut vm,
        "Landroidx/appcompat/app/AlertDialog$Builder;",
        Native::Opaque,
    )
    .unwrap();
    dialog_init(&mut vm, &[builder, activity]).unwrap();
    content(&mut vm, &[builder, frame]).unwrap();
    let dialog = vm
        .invoke_virtual_args(
            builder,
            "create",
            "()Landroidx/appcompat/app/AlertDialog;",
            vec![],
        )
        .unwrap();
    vm.invoke_virtual_args(dialog, "show", "()V", vec![])
        .unwrap();
    vm.gc(&[dialog.as_obj()]);
    assert!(vm.arena.is_allocated(handler.as_obj()));
    assert_eq!(
        vm.invoke_virtual_args(view, "getHandler", "()Landroid/os/Handler;", vec![])
            .unwrap(),
        handler
    );
    assert_eq!(
        vm.invoke_virtual_args(progress, "isIndeterminate", "()Z", vec![])
            .unwrap(),
        JValue::Int(1)
    );
    assert_eq!(browser_attached(&mut vm, &[view]).unwrap(), JValue::Int(1));
    dismiss(&mut vm, &[dialog]).unwrap();
    assert_eq!(browser_attached(&mut vm, &[view]).unwrap(), JValue::Int(0));
}

#[test]
fn activity_can_move_its_browser_content_into_a_native_alert() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let commands = Rc::new(RefCell::new(Vec::new()));
    let captured = commands.clone();
    vm.browser = Some(Rc::new(move |message| {
        captured.borrow_mut().push(message["command"].clone());
        Ok(json!({"available":true,"session":"fixture"}))
    }));
    let activity = crate::vm::browser::activity(&mut vm).unwrap();
    let resources = vm
        .invoke_virtual_args(
            activity,
            "getResources",
            "()Landroid/content/res/Resources;",
            vec![],
        )
        .unwrap();
    assert!(!resources.is_null_ref());
    let root = vm
        .invoke_virtual_args(
            activity,
            "findViewById",
            "(I)Landroid/view/View;",
            vec![JValue::Int(ANDROID_CONTENT_ID)],
        )
        .unwrap();
    assert_eq!(
        activity_find_view(&mut vm, &[activity, JValue::Int(ANDROID_CONTENT_ID)]).unwrap(),
        root
    );
    let view = alloc(&mut vm, "Landroid/webkit/WebView;", Native::Opaque).unwrap();
    super::super::browser::webview_init(&mut vm, &[view, activity]).unwrap();
    let frame = alloc(&mut vm, "Landroid/widget/FrameLayout;", Native::Opaque).unwrap();
    view_init(&mut vm, &[frame, activity]).unwrap();
    add(&mut vm, &[frame, view]).unwrap();
    vm.invoke_virtual_args(
        root,
        "addView",
        "(Landroid/view/View;ILandroid/view/ViewGroup$LayoutParams;)V",
        vec![frame, JValue::Int(0), JValue::Null],
    )
    .unwrap();
    assert_eq!(parent_of(&vm, frame), root);
    assert_eq!(parent_of(&vm, view), frame);
    let other = alloc(&mut vm, "Landroid/widget/FrameLayout;", Native::Opaque).unwrap();
    view_init(&mut vm, &[other, activity]).unwrap();
    assert!(add_indexed(&mut vm, &[frame, other, JValue::Int(2)]).is_err());
    assert!(parent_of(&vm, other).is_null_ref());
    vm.invoke_virtual_args(
        frame,
        "addView",
        "(Landroid/view/View;I)V",
        vec![other, JValue::Int(0)],
    )
    .unwrap();
    assert_eq!(child_at(&mut vm, &[frame, JValue::Int(0)]).unwrap(), other);
    vm.invoke_virtual_args(other, "bringToFront", "()V", vec![])
        .unwrap();
    assert_eq!(child_at(&mut vm, &[frame, JValue::Int(0)]).unwrap(), view);
    vm.invoke_virtual_args(view, "bringToFront", "()V", vec![])
        .unwrap();
    assert_eq!(child_at(&mut vm, &[frame, JValue::Int(1)]).unwrap(), view);
    remove(&mut vm, &[frame, other]).unwrap();
    vm.invoke_virtual_args(frame, "setLayoutDirection", "(I)V", vec![JValue::Int(1)])
        .unwrap();
    assert_eq!(direction(&mut vm, &[view]).unwrap(), JValue::Int(1));
    set_direction(&mut vm, &[view, JValue::Int(0)]).unwrap();
    assert_eq!(direction(&mut vm, &[view]).unwrap(), JValue::Int(0));
    assert_eq!(browser_attached(&mut vm, &[view]).unwrap(), JValue::Int(0));
    remove(&mut vm, &[root, frame]).unwrap();
    assert!(parent_of(&vm, frame).is_null_ref());

    let builder = alloc(&mut vm, "Landroid/app/AlertDialog$Builder;", Native::Opaque).unwrap();
    dialog_init(&mut vm, &[builder, activity]).unwrap();
    content(&mut vm, &[builder, frame]).unwrap();
    builder_negative_button(&mut vm, &[builder, JValue::Int(0), JValue::Null]).unwrap();
    let dialog = vm
        .invoke_virtual_args(builder, "create", "()Landroid/app/AlertDialog;", vec![])
        .unwrap();
    vm.invoke_virtual_args(dialog, "show", "()V", vec![])
        .unwrap();
    assert_eq!(is_showing(&mut vm, &[dialog]).unwrap(), JValue::Int(1));
    assert_eq!(browser_attached(&mut vm, &[view]).unwrap(), JValue::Int(1));
    assert!(
        !dialog_button(&mut vm, &[dialog, JValue::Int(BUTTON_NEGATIVE)])
            .unwrap()
            .is_null_ref()
    );
    dismiss(&mut vm, &[dialog]).unwrap();
    assert_eq!(browser_attached(&mut vm, &[view]).unwrap(), JValue::Int(0));
    let visibility: Vec<_> = commands
        .borrow()
        .iter()
        .filter(|command| command["op"] == "dialog")
        .map(|command| command["visible"].clone())
        .collect();
    assert_eq!(visibility, vec![json!(true), json!(false)]);
}

#[test]
fn guest_dialog_actions_follow_visible_controls_and_reject_stale_taps() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let commands = Rc::new(RefCell::new(Vec::new()));
    let recorded = commands.clone();
    vm.browser = Some(Rc::new(move |message| {
        recorded.borrow_mut().push(message["command"].clone());
        Ok(json!({"session":"fixture","events":[]}))
    }));
    let dialog = alloc(&mut vm, "Landroid/app/Dialog;", Native::Opaque).unwrap();
    dialog_init(&mut vm, &[dialog, JValue::Null]).unwrap();
    let mut widget = |class| {
        let item = alloc(&mut vm, class, Native::Opaque).unwrap();
        view_init(&mut vm, &[item, JValue::Null]).unwrap();
        item
    };
    let root = widget("Landroid/widget/LinearLayout;");
    let heading = widget("Landroid/widget/TextView;");
    let button = widget("Landroid/widget/Button;");
    let field = widget("Landroid/widget/EditText;");
    let page = alloc(&mut vm, "Landroid/webkit/WebView;", Native::Opaque).unwrap();
    super::super::browser::webview_init(&mut vm, &[page, JValue::Null]).unwrap();
    let ty = vm.intern("Landroid/graphics/Typeface;");
    let name = vm.intern("DEFAULT_BOLD");
    let face = vm
        .static_field_get(crate::vm::FieldRef {
            class_desc: ty,
            name,
            ty,
        })
        .unwrap();
    properties(&mut vm, heading).unwrap().typeface = face;
    properties(&mut vm, field).unwrap().typeface = face;
    let input = new_str(&mut vm, "private input");
    text_set(&mut vm, &[field, input]).unwrap();
    let title = new_str(&mut vm, "Open media");
    let label = new_str(&mut vm, "Select");
    text_set(&mut vm, &[heading, title]).unwrap();
    text_set(&mut vm, &[button, label]).unwrap();
    let class = "Lfixture/DialogAction;";
    vm.register_native(NativeEntry {
        class,
        name: "onClick",
        sig: "(Landroid/view/View;)V",
        instance: true,
        f: |vm, a| {
            let Some(Native::List(values)) = payload_mut(vm, a[0]) else {
                return Err(npe(vm));
            };
            values.push(a[1]);
            Ok(JValue::Null)
        },
    })
    .unwrap();
    let callback = alloc(&mut vm, class, Native::List(Vec::new())).unwrap();
    click_set(&mut vm, &[button, callback]).unwrap();
    for child in [field, heading, page, button] {
        add(&mut vm, &[root, child]).unwrap();
    }
    content(&mut vm, &[dialog, root]).unwrap();
    show(&mut vm, &[dialog]).unwrap();
    let message = commands
        .borrow()
        .iter()
        .find(|c| c["op"] == "dialog")
        .unwrap()
        .clone();
    assert_eq!(message["title"], "Open media");
    assert!(!message.to_string().contains("private input"));
    let event = &message["actions"][0];
    assert_eq!(event["label"], "Select");
    dialog_action(
        &mut vm,
        page,
        &json!({"id":button.as_obj(),"label":"Other"}),
    )
    .unwrap();
    properties(&mut vm, button).unwrap().enabled = false;
    dialog_action(&mut vm, page, event).unwrap();
    properties(&mut vm, button).unwrap().enabled = true;
    dialog_action(&mut vm, page, event).unwrap();
    dismiss(&mut vm, &[dialog]).unwrap();
    dialog_action(&mut vm, page, event).unwrap();
    assert!(matches!(payload(&vm,callback), Some(Native::List(v)) if v==&[button]));
}

#[test]
fn dialog_title_survives_gc_and_updates_the_visible_dialog() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let dialog = alloc(&mut vm, "Landroid/app/Dialog;", Native::Opaque).unwrap();
    dialog_init(&mut vm, &[dialog, JValue::Null]).unwrap();
    assert!(vm
        .invoke_virtual_args(dialog, "getWindow", "()Landroid/view/Window;", vec![])
        .unwrap()
        .is_null_ref());
    let set = |vm: &mut Vm, title| {
        vm.invoke_virtual_args(
            dialog,
            "setTitle",
            "(Ljava/lang/CharSequence;)V",
            vec![title],
        )
        .unwrap();
    };
    let first = new_str(&mut vm, "Media settings");
    set(&mut vm, first);
    vm.gc(&[dialog.as_obj()]);
    assert!(vm.arena.is_allocated(first.as_obj()));

    let commands = Rc::new(RefCell::new(Vec::new()));
    let recorded = commands.clone();
    vm.browser = Some(Rc::new(move |message| {
        recorded.borrow_mut().push(message["command"].clone());
        Ok(json!({"session":"fixture","events":[]}))
    }));
    let page = alloc(&mut vm, "Landroid/webkit/WebView;", Native::Opaque).unwrap();
    super::super::browser::webview_init(&mut vm, &[page, JValue::Null]).unwrap();
    content(&mut vm, &[dialog, page]).unwrap();
    show(&mut vm, &[dialog]).unwrap();
    let second = alloc(
        &mut vm,
        "Ljava/lang/StringBuilder;",
        Native::StringBuilder("Audio".into()),
    )
    .unwrap();
    set(&mut vm, second);
    set(&mut vm, JValue::Null);
    dismiss(&mut vm, &[dialog]).unwrap();
    set(&mut vm, first);
    let commands = commands.borrow();
    let dialogs: Vec<_> = commands
        .iter()
        .filter(|command| matches!(command["op"].as_str(), Some("dialog" | "dialogTitle")))
        .collect();
    assert_eq!(dialogs.len(), 4);
    assert_eq!(dialogs[0]["title"], "Media settings");
    assert_eq!(dialogs[1]["op"], "dialogTitle");
    assert_eq!(dialogs[1]["title"], "Audio");
    assert!(dialogs[2]["title"].is_null());
    assert_eq!(dialogs[3]["visible"], false);
}

#[test]
fn image_and_accessibility_values_are_independent_gc_roots() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let view = opaque_object(&mut vm, "Landroid/widget/ImageView;").unwrap();
    vm.invoke_virtual_args(
        view,
        "<init>",
        "(Landroid/content/Context;)V",
        vec![JValue::Null],
    )
    .unwrap();
    let label = new_str(&mut vm, "cover");
    let drawable = opaque_object(&mut vm, "Landroid/graphics/drawable/ColorDrawable;").unwrap();
    vm.invoke_virtual_args(
        view,
        "setContentDescription",
        "(Ljava/lang/CharSequence;)V",
        vec![label],
    )
    .unwrap();
    vm.invoke_virtual_args(
        view,
        "setImageDrawable",
        "(Landroid/graphics/drawable/Drawable;)V",
        vec![drawable],
    )
    .unwrap();
    vm.gc(&[view.as_obj()]);
    let retained = vm
        .invoke_virtual_args(
            view,
            "getContentDescription",
            "()Ljava/lang/CharSequence;",
            vec![],
        )
        .unwrap();
    assert_eq!(peek_str(&vm, retained), Some("cover"));
    assert_eq!(
        vm.invoke_virtual_args(
            view,
            "getDrawable",
            "()Landroid/graphics/drawable/Drawable;",
            vec![]
        )
        .unwrap(),
        drawable
    );
    assert_eq!(
        vm.invoke_virtual_args(
            view,
            "getBackground",
            "()Landroid/graphics/drawable/Drawable;",
            vec![]
        )
        .unwrap(),
        JValue::Null
    );
}

#[test]
fn appcompat_title_survives_gc_and_create_does_not_show() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let b = opaque_object(&mut vm, "Landroidx/appcompat/app/AlertDialog$Builder;").unwrap();
    dialog_init(&mut vm, &[b, JValue::Null]).unwrap();
    let title = opaque_object(&mut vm, "Landroid/widget/TextView;").unwrap();
    view_init(&mut vm, &[title, JValue::Null]).unwrap();
    vm.invoke_virtual_args(title, "setId", "(I)V", vec![JValue::Int(44)])
        .unwrap();
    vm.invoke_virtual_args(
        b,
        "setCustomTitle",
        "(Landroid/view/View;)Landroidx/appcompat/app/AlertDialog$Builder;",
        vec![title],
    )
    .unwrap();
    let d = vm
        .invoke_virtual_args(
            b,
            "create",
            "()Landroidx/appcompat/app/AlertDialog;",
            vec![],
        )
        .unwrap();
    vm.gc(&[d.as_obj()]);
    for _ in 0..2 {
        vm.invoke_virtual_args(d, "create", "()V", vec![]).unwrap();
    }
    assert_eq!(is_showing(&mut vm, &[d]).unwrap(), JValue::Int(0));
    assert_eq!(
        vm.invoke_virtual_args(
            d,
            "findViewById",
            "(I)Landroid/view/View;",
            vec![JValue::Int(44)]
        )
        .unwrap(),
        title
    );
}
