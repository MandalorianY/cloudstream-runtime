//! Material sheet state is owned by the dialog, not by the VM or provider.
//! The injected browser renderer owns presentation and physical dimensions.
use super::*;

const SHEET: &str = "Lcom/google/android/material/bottomsheet/BottomSheetDialog;";
const BEHAVIOR: &str = "Lcom/google/android/material/bottomsheet/BottomSheetBehavior;";
const FRAGMENT: &str = "Lcom/google/android/material/bottomsheet/BottomSheetDialogFragment;";

fn behavior(vm: &mut Vm, a: &[JValue]) -> R {
    let dialog = a[0];
    let id = dialog.as_obj() as usize;
    let existing = match &vm.arena.objects[id].native {
        Some(Native::AndroidDialog(d)) => d.sheet_behavior,
        Some(Native::Map(_)) => get(vm, dialog, "behavior"),
        _ => return Err(failure(vm, "uninitialized sheet")),
    };
    if !existing.is_null_ref() {
        return Ok(existing);
    }
    let value = allocate(vm, BEHAVIOR)?;
    set(vm, value, "dialog", dialog);
    set(vm, value, "state", JValue::Int(4));
    set(vm, value, "peek", JValue::Int(-1));
    set(vm, value, "skip", JValue::Int(0));
    if let Some(Native::AndroidDialog(d)) = &mut vm.arena.objects[id].native {
        d.sheet_behavior = value;
    } else {
        set(vm, dialog, "behavior", value);
    }
    Ok(value)
}

fn state(vm: &mut Vm, a: &[JValue]) -> R {
    let value = a[1].as_int();
    if !(3..=6).contains(&value) {
        return Err(failure(vm, "expected a stable bottom sheet state"));
    }
    let dialog = get(vm, a[0], "dialog");
    if dialog.is_null_ref() {
        return Err(failure(vm, "uninitialized behavior"));
    }
    if value == 5 {
        if get(vm, a[0], "hideable") == JValue::Int(0) {
            return Ok(JValue::Null);
        }
        if let Some(Native::AndroidDialog(d)) = &vm.arena.objects[dialog.as_obj() as usize].native {
            if !d.cancelable {
                return Ok(JValue::Null);
            }
        }
        invoke(vm, dialog, "dismiss", "()V", vec![])?;
    }
    set(vm, a[0], "state", a[1]);
    Ok(JValue::Null)
}

pub(super) fn is_sheet(vm: &mut Vm, value: JValue) -> Result<bool, NatErr> {
    let Some(class) = vm.object_class(value) else {
        return Ok(false);
    };
    let base = vm.ensure_class_by_desc(SHEET).map_err(NatErr::Fatal)?;
    vm.is_assignable(class, base).map_err(NatErr::Fatal)
}

fn from(vm: &mut Vm, a: &[JValue]) -> R {
    if a[0].is_null_ref() {
        return Err(failure(vm, "missing sheet view"));
    }
    let dialog = match &vm.arena.objects[a[0].as_obj() as usize].native {
        Some(Native::AndroidView { properties, .. }) => properties.sheet_owner,
        Some(Native::BrowserView(view)) if !view.properties.sheet_owner.is_null_ref() => {
            view.properties.sheet_owner
        }
        _ => get(vm, a[0], "viewParent"),
    };
    if !is_sheet(vm, dialog)? {
        return Err(failure(vm, "view does not belong to a bottom sheet"));
    }
    behavior(vm, &[dialog])
}

fn attachment<const ATTACHED: bool>(vm: &mut Vm, a: &[JValue]) -> R {
    let owner = behavior(vm, a)?;
    set(vm, owner, "attached", JValue::Int(ATTACHED.into()));
    if ATTACHED && get(vm, owner, "state") == JValue::Int(5) {
        set(vm, owner, "state", JValue::Int(4));
    }
    Ok(JValue::Null)
}

pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    for (child, parent) in [
        (SHEET, "Landroid/app/Dialog;"),
        (FRAGMENT, "Landroidx/fragment/app/DialogFragment;"),
    ] {
        let base = vm.ensure_class_by_desc(parent).map_err(|e| e.to_string())?;
        let class = vm.define_host_class(child).map_err(|e| e.to_string())?;
        vm.classes[class as usize].superclass = Some(base);
    }
    vm.define_host_class(BEHAVIOR).map_err(|e| e.to_string())?;
    register(
        vm,
        BEHAVIOR,
        "from",
        "(Landroid/view/View;)Lcom/google/android/material/bottomsheet/BottomSheetBehavior;",
        false,
        from,
    )?;
    register(
        vm,
        SHEET,
        "onAttachedToWindow",
        "()V",
        true,
        attachment::<true>,
    )?;
    register(
        vm,
        SHEET,
        "onDetachedFromWindow",
        "()V",
        true,
        attachment::<false>,
    )?;
    register(vm, FRAGMENT, "<init>", "()V", true, |_, _| Ok(JValue::Null))?;
    register(
        vm,
        FRAGMENT,
        "onCreateDialog",
        "(Landroid/os/Bundle;)Landroid/app/Dialog;",
        true,
        |vm, a| prompt_fragments::create_dialog(vm, a, SHEET),
    )?;
    register(
        vm,
        SHEET,
        "getBehavior",
        "()Lcom/google/android/material/bottomsheet/BottomSheetBehavior;",
        true,
        behavior,
    )?;
    register(
        vm,
        SHEET,
        "setDismissWithAnimation",
        "(Z)V",
        true,
        |vm, a| {
            let owner = behavior(vm, a)?;
            set(vm, owner, "animateDismiss", a[1]);
            Ok(JValue::Null)
        },
    )?;
    register(
        vm,
        SHEET,
        "getDismissWithAnimation",
        "()Z",
        true,
        |vm, a| {
            let owner = behavior(vm, a)?;
            Ok(JValue::Int(get(vm, owner, "animateDismiss").as_int()))
        },
    )?;
    register(vm, BEHAVIOR, "setDraggable", "(Z)V", true, |vm, a| {
        set(vm, a[0], "draggable", a[1]);
        Ok(JValue::Null)
    })?;
    register(vm, BEHAVIOR, "isDraggable", "()Z", true, |vm, a| {
        Ok(JValue::Int(i32::from(
            get(vm, a[0], "draggable") != JValue::Int(0),
        )))
    })?;
    register(vm, BEHAVIOR, "setHideable", "(Z)V", true, |vm, a| {
        set(vm, a[0], "hideable", a[1]);
        Ok(JValue::Null)
    })?;
    register(vm, BEHAVIOR, "isHideable", "()Z", true, |vm, a| {
        Ok(JValue::Int(i32::from(
            get(vm, a[0], "hideable") != JValue::Int(0),
        )))
    })?;
    register(vm, BEHAVIOR, "setMaxWidth", "(I)V", true, |vm, a| {
        set(vm, a[0], "maxWidth", a[1]);
        Ok(JValue::Null)
    })?;
    register(vm, BEHAVIOR, "getMaxWidth", "()I", true, |vm, a| {
        Ok(match get(vm, a[0], "maxWidth") {
            JValue::Null => JValue::Int(-1),
            v => v,
        })
    })?;
    register(vm, BEHAVIOR, "setState", "(I)V", true, state)?;
    register(vm, BEHAVIOR, "getState", "()I", true, |vm, a| {
        Ok(get(vm, a[0], "state"))
    })?;
    register(vm, BEHAVIOR, "setPeekHeight", "(I)V", true, |vm, a| {
        set(vm, a[0], "peek", JValue::Int(a[1].as_int().max(-1)));
        Ok(JValue::Null)
    })?;
    register(vm, BEHAVIOR, "getPeekHeight", "()I", true, |vm, a| {
        Ok(get(vm, a[0], "peek"))
    })?;
    register(vm, BEHAVIOR, "setSkipCollapsed", "(Z)V", true, |vm, a| {
        set(vm, a[0], "skip", a[1]);
        Ok(JValue::Null)
    })?;
    register(vm, BEHAVIOR, "getSkipCollapsed", "()Z", true, |vm, a| {
        Ok(get(vm, a[0], "skip"))
    })
}

#[test]
fn sheet_content_owns_behavior_and_inflater_context() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::install(&mut vm).unwrap();
    let owner = activity(&mut vm, &[]).unwrap();
    let sheet = allocate(&mut vm, SHEET).unwrap();
    invoke(
        &mut vm,
        sheet,
        "<init>",
        "(Landroid/content/Context;)V",
        vec![owner],
    )
    .unwrap();
    let inflater = invoke(
        &mut vm,
        sheet,
        "getLayoutInflater",
        "()Landroid/view/LayoutInflater;",
        vec![],
    )
    .unwrap();
    assert_eq!(
        invoke(
            &mut vm,
            inflater,
            "getContext",
            "()Landroid/content/Context;",
            vec![]
        )
        .unwrap(),
        owner
    );
    let view = allocate(&mut vm, "Landroid/widget/FrameLayout;").unwrap();
    invoke(
        &mut vm,
        sheet,
        "setContentView",
        "(Landroid/view/View;)V",
        vec![view],
    )
    .unwrap();
    let behavior = behavior(&mut vm, &[sheet]).unwrap();
    assert_eq!(from(&mut vm, &[view]).unwrap(), behavior);
    invoke(&mut vm, sheet, "show", "()V", vec![]).unwrap();
    assert_eq!(get(&vm, behavior, "attached"), JValue::Int(1));
    invoke(&mut vm, sheet, "dismiss", "()V", vec![]).unwrap();
    assert_eq!(get(&vm, behavior, "attached"), JValue::Int(0));
    let other = allocate(&mut vm, "Landroid/widget/FrameLayout;").unwrap();
    invoke(
        &mut vm,
        sheet,
        "setContentView",
        "(Landroid/view/View;)V",
        vec![other],
    )
    .unwrap();
    assert!(from(&mut vm, &[view]).is_err());
}
