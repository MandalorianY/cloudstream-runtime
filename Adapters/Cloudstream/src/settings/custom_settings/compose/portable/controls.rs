//! Explicit semantic controls shared by settings and detached composition.
//! These bindings never grant discovery access to a settings host.
use super::*;
const PLUS_SIG:&str="(Landroidx/compose/ui/text/style/TextDecoration;)Landroidx/compose/ui/text/style/TextDecoration;";
const LOCAL: &str = "()Landroidx/compose/runtime/ProvidableCompositionLocal;";
const ANIMATEDVISIBILITY_SIG:&str="(Landroidx/compose/foundation/layout/RowScope;ZLandroidx/compose/ui/Modifier;Landroidx/compose/animation/EnterTransition;Landroidx/compose/animation/ExitTransition;Ljava/lang/String;Lkotlin/jvm/functions/Function3;Landroidx/compose/runtime/Composer;II)V";
const ALERTDIALOG_SIG:&str="(Lkotlin/jvm/functions/Function0;Lkotlin/jvm/functions/Function2;Landroidx/compose/ui/Modifier;Lkotlin/jvm/functions/Function2;Lkotlin/jvm/functions/Function2;Lkotlin/jvm/functions/Function2;Lkotlin/jvm/functions/Function2;Landroidx/compose/ui/graphics/Shape;JJJJFLandroidx/compose/ui/window/DialogProperties;Landroidx/compose/runtime/Composer;III)V";
const BUTTON_SIG:&str="(Lkotlin/jvm/functions/Function0;Landroidx/compose/ui/Modifier;ZLandroidx/compose/ui/graphics/Shape;Landroidx/compose/material3/ButtonColors;Landroidx/compose/material3/ButtonElevation;Landroidx/compose/foundation/BorderStroke;Landroidx/compose/foundation/layout/PaddingValues;Landroidx/compose/foundation/interaction/MutableInteractionSource;Lkotlin/jvm/functions/Function3;Landroidx/compose/runtime/Composer;II)V";
const CHECKBOX_SIG:&str="(ZLkotlin/jvm/functions/Function1;Landroidx/compose/ui/Modifier;ZLandroidx/compose/material3/CheckboxColors;Landroidx/compose/foundation/interaction/MutableInteractionSource;Landroidx/compose/runtime/Composer;II)V";
const ICON_SIG:&str="(Landroidx/compose/ui/graphics/vector/ImageVector;Ljava/lang/String;Landroidx/compose/ui/Modifier;JLandroidx/compose/runtime/Composer;II)V";
const OUTLINEDTEXTFIELD_SIG:&str="(Ljava/lang/String;Lkotlin/jvm/functions/Function1;Landroidx/compose/ui/Modifier;ZZLandroidx/compose/ui/text/TextStyle;Lkotlin/jvm/functions/Function2;Lkotlin/jvm/functions/Function2;Lkotlin/jvm/functions/Function2;Lkotlin/jvm/functions/Function2;Lkotlin/jvm/functions/Function2;Lkotlin/jvm/functions/Function2;Lkotlin/jvm/functions/Function2;ZLandroidx/compose/ui/text/input/VisualTransformation;Landroidx/compose/foundation/text/KeyboardOptions;Landroidx/compose/foundation/text/KeyboardActions;ZIILandroidx/compose/foundation/interaction/MutableInteractionSource;Landroidx/compose/ui/graphics/Shape;Landroidx/compose/material3/TextFieldColors;Landroidx/compose/runtime/Composer;IIII)V";
const SWITCH_SIG:&str="(ZLkotlin/jvm/functions/Function1;Landroidx/compose/ui/Modifier;Lkotlin/jvm/functions/Function2;ZLandroidx/compose/material3/SwitchColors;Landroidx/compose/foundation/interaction/MutableInteractionSource;Landroidx/compose/runtime/Composer;II)V";
const TEXT_SIG:&str="(Ljava/lang/String;Landroidx/compose/ui/Modifier;JLandroidx/compose/foundation/text/TextAutoSize;JLandroidx/compose/ui/text/font/FontStyle;Landroidx/compose/ui/text/font/FontWeight;Landroidx/compose/ui/text/font/FontFamily;JLandroidx/compose/ui/text/style/TextDecoration;Landroidx/compose/ui/text/style/TextAlign;JIZIILkotlin/jvm/functions/Function1;Landroidx/compose/ui/text/TextStyle;Landroidx/compose/runtime/Composer;III)V";
const DISPOSABLEEFFECT_SIG: &str =
    "(Ljava/lang/Object;Lkotlin/jvm/functions/Function1;Landroidx/compose/runtime/Composer;I)V";
const LAUNCHEDEFFECT_SIG: &str =
    "(Ljava/lang/Object;Lkotlin/jvm/functions/Function2;Landroidx/compose/runtime/Composer;I)V";
const CREATECOMPOSITIONCOROUTINESCOPE_SIG:&str="(Lkotlin/coroutines/CoroutineContext;Landroidx/compose/runtime/Composer;)Lkotlinx/coroutines/CoroutineScope;";
const MATERIALIZEMODIFIER_SIG:&str="(Landroidx/compose/runtime/Composer;Landroidx/compose/ui/Modifier;)Landroidx/compose/ui/Modifier;";
const _INIT__SIG:&str="(Landroid/content/Context;Landroid/util/AttributeSet;IILkotlin/jvm/internal/DefaultConstructorMarker;)V";

pub(super) fn available(class: &str) -> bool {
    matches!(
        class,
        "ui/text/font/FontStyle;"
            | "ui/text/style/TextDecoration;"
            | "material3/AndroidAlertDialog_androidKt;"
            | "animation/AnimatedVisibilityKt;"
            | "material3/ButtonKt;"
            | "material3/CheckboxKt;"
            | "material3/SwitchKt;"
            | "material3/OutlinedTextFieldKt;"
            | "material3/TextKt;"
            | "material3/IconKt;"
            | "ui/focus/FocusManager;"
            | "ui/platform/CompositionLocalsKt;"
            | "ui/platform/SoftwareKeyboardController;"
            | "ui/platform/AndroidCompositionLocals_androidKt;"
            | "ui/platform/ComposeView;"
            | "runtime/Composer;"
            | "runtime/Composer$Companion;"
            | "runtime/EffectsKt;"
            | "runtime/RecomposeScopeImplKt;"
            | "ui/ComposedModifierKt;"
            | "material3/SliderKt;"
            | "ui/window/DialogProperties;"
            | "ui/platform/ViewCompositionStrategy;"
            | "ui/platform/ViewCompositionStrategy$DisposeOnViewTreeLifecycleDestroyed;"
            | "animation/AnimatedVisibilityScope;"
            | "runtime/DisposableEffectScope;"
            | "runtime/DisposableEffectResult;"
    )
}
pub(super) fn binding(class: &str, name: &str, sig: &str) -> Option<Binding> {
    if !available(class) {
        return None;
    }
    match (class, name, sig) {
        ("ui/text/font/FontStyle;", "constructor-impl", "(I)I") => Some((false, |_, a| Ok(a[0]))),
        ("ui/text/font/FontStyle;", "toString-impl", "(I)Ljava/lang/String;") => {
            Some((false, |vm, a| {
                Ok(vm.alloc_string(match a[0].as_int() {
                    0 => "Normal",
                    1 => "Italic",
                    _ => "Invalid",
                }))
            }))
        }
        ("ui/text/style/TextDecoration;", "<init>", "(I)V") => Some((true, |vm, a| {
            set(vm, a[0], "mask", a[1]);
            Ok(JValue::Null)
        })),
        ("ui/text/style/TextDecoration;", "getMask" | "hashCode", "()I") => {
            Some((true, |vm, a| Ok(get(vm, a[0], "mask"))))
        }
        (
            "ui/text/style/TextDecoration;",
            "contains",
            "(Landroidx/compose/ui/text/style/TextDecoration;)Z",
        ) => Some((true, |vm, a| {
            let other = get(vm, a[1], "mask").as_int();
            Ok(JValue::Int(i32::from(
                get(vm, a[0], "mask").as_int() & other == other,
            )))
        })),
        ("ui/text/style/TextDecoration;", "plus", PLUS_SIG) => Some((true, |vm, a| {
            let mask = get(vm, a[0], "mask").as_int() | get(vm, a[1], "mask").as_int();
            let out = opaque(vm, "Landroidx/compose/ui/text/style/TextDecoration;")?;
            set(vm, out, "mask", JValue::Int(mask));
            Ok(out)
        })),
        ("ui/focus/FocusManager;", "clearFocus", "(Z)V") => Some((true, |vm, _| focus(vm, 0))),
        ("ui/platform/SoftwareKeyboardController;", "hide", "()V") => {
            Some((true, |vm, _| keyboard(vm, false)))
        }
        (
            "ui/window/DialogProperties;",
            "<init>",
            "(ZZZ)V" | "(ZZZILkotlin/jvm/internal/DefaultConstructorMarker;)V",
        ) => Some((true, properties)),
        (
            "ui/window/DialogProperties;",
            "getDismissOnBackPress" | "getDismissOnClickOutside" | "getUsePlatformDefaultWidth",
            "()Z",
        ) => Some((true, |vm, a| {
            let (_, name, _) = vm
                .native_method()
                .ok_or_else(|| failure(vm, "missing dialog property"))?;
            Ok(get(vm, a[0], vm.str_of(name)))
        })),
        ("ui/platform/ComposeView;", "disposeComposition", "()V")
        | ("material3/SliderKt;", "Slider", slider::SIGNATURE)
        | ("animation/AnimatedVisibilityKt;", "AnimatedVisibility", ANIMATEDVISIBILITY_SIG)
        | ("material3/AndroidAlertDialog_androidKt;", "AlertDialog-Oix01E0", ALERTDIALOG_SIG)
        | ("material3/ButtonKt;", "Button" | "TextButton" | "OutlinedButton", BUTTON_SIG)
        | ("material3/CheckboxKt;", "Checkbox", CHECKBOX_SIG)
        | ("material3/IconKt;", "Icon-ww6aTOc", ICON_SIG)
        | ("material3/OutlinedTextFieldKt;", "OutlinedTextField", OUTLINEDTEXTFIELD_SIG)
        | ("material3/SwitchKt;", "Switch", SWITCH_SIG)
        | ("material3/TextKt;", "Text-Nvy7gAk", TEXT_SIG)
        | ("runtime/Composer$Companion;", "getEmpty", "()Ljava/lang/Object;")
        | ("runtime/Composer;", "changed", "(F)Z")
        | ("runtime/Composer;", "changed", "(I)Z")
        | ("runtime/Composer;", "changed", "(J)Z")
        | ("runtime/Composer;", "changed", "(Ljava/lang/Object;)Z")
        | ("runtime/Composer;", "changed", "(Z)Z")
        | ("runtime/Composer;", "changedInstance", "(Ljava/lang/Object;)Z")
        | (
            "runtime/Composer;",
            "consume",
            "(Landroidx/compose/runtime/CompositionLocal;)Ljava/lang/Object;",
        )
        | ("runtime/Composer;", "endDefaults", "()V")
        | ("runtime/Composer;", "endNode", "()V")
        | ("runtime/Composer;", "endReplaceGroup", "()V")
        | (
            "runtime/Composer;",
            "endRestartGroup",
            "()Landroidx/compose/runtime/ScopeUpdateScope;",
        )
        | ("runtime/Composer;", "getDefaultsInvalid", "()Z")
        | ("runtime/Composer;", "getInserting", "()Z")
        | ("runtime/Composer;", "rememberedValue", "()Ljava/lang/Object;")
        | ("runtime/Composer;", "shouldExecute", "(ZI)Z")
        | ("runtime/Composer;", "startDefaults", "()V")
        | ("runtime/Composer;", "startReplaceGroup", "(I)V")
        | ("runtime/Composer;", "startRestartGroup", "(I)Landroidx/compose/runtime/Composer;")
        | ("runtime/Composer;", "startReusableNode", "()V")
        | ("runtime/Composer;", "updateRememberedValue", "(Ljava/lang/Object;)V")
        | ("runtime/EffectsKt;", "DisposableEffect", DISPOSABLEEFFECT_SIG)
        | ("runtime/EffectsKt;", "LaunchedEffect", LAUNCHEDEFFECT_SIG)
        | (
            "runtime/EffectsKt;",
            "SideEffect",
            "(Lkotlin/jvm/functions/Function0;Landroidx/compose/runtime/Composer;I)V",
        )
        | (
            "runtime/EffectsKt;",
            "createCompositionCoroutineScope",
            CREATECOMPOSITIONCOROUTINESCOPE_SIG,
        )
        | ("runtime/RecomposeScopeImplKt;", "updateChangedFlags", "(I)I")
        | ("ui/ComposedModifierKt;", "materializeModifier", MATERIALIZEMODIFIER_SIG)
        | ("ui/focus/FocusManager;", "moveFocus-3ESFkO8", "(I)Z")
        | ("ui/platform/AndroidCompositionLocals_androidKt;", "getLocalContext", LOCAL)
        | ("ui/platform/ComposeView;", "<init>", _INIT__SIG)
        | ("ui/platform/ComposeView;", "setContent", "(Lkotlin/jvm/functions/Function2;)V")
        | (
            "ui/platform/ComposeView;",
            "setViewCompositionStrategy",
            "(Landroidx/compose/ui/platform/ViewCompositionStrategy;)V",
        )
        | ("ui/platform/CompositionLocalsKt;", "getLocalFocusManager", LOCAL)
        | ("ui/platform/CompositionLocalsKt;", "getLocalSoftwareKeyboardController", LOCAL)
        | ("ui/platform/SoftwareKeyboardController;", "show", "()V") => {
            Some((!class.ends_with("Kt;"), dispatch))
        }
        _ => None,
    }
}

fn properties(vm: &mut Vm, a: &[JValue]) -> R {
    let mask = a.get(4).map_or(0, |v| v.as_int());
    for (i, key) in [
        "getDismissOnBackPress",
        "getDismissOnClickOutside",
        "getUsePlatformDefaultWidth",
    ]
    .into_iter()
    .enumerate()
    {
        set(
            vm,
            a[0],
            key,
            if mask & (1 << i) != 0 {
                JValue::Int(1)
            } else {
                a[i + 1]
            },
        );
    }
    Ok(JValue::Null)
}

pub(in crate::custom_settings::compose) fn local(vm: &mut Vm, name: &str) -> R {
    let c = composer(vm)?;
    let current = get(vm, c, name);
    let local = if current.is_null_ref() {
        let v = opaque(vm, "Landroidx/compose/runtime/ProvidableCompositionLocal;")?;
        let value = match name {
            "getLocalFocusManager" => opaque(vm, "Landroidx/compose/ui/focus/FocusManager;")?,
            "getLocalSoftwareKeyboardController" => opaque(
                vm,
                "Landroidx/compose/ui/platform/SoftwareKeyboardController;",
            )?,
            _ => get(vm, get(vm, c, "view"), "context"),
        };
        set(vm, v, "provided", value);
        set(vm, c, name, v);
        v
    } else {
        current
    };
    if name == "getLocalContext" && get(vm, local, "provided").is_null_ref() {
        let context =
            installed_activity(vm).unwrap_or_else(|| get(vm, get(vm, c, "view"), "context"));
        set(vm, local, "provided", context);
    }
    Ok(local)
}

pub(in crate::custom_settings::compose) fn keyboard(vm: &mut Vm, show: bool) -> R {
    let c = composer(vm)?;
    let view = get(vm, c, "view");
    let target = get(vm, view, "focused");
    let editable = matches!(
        text(vm, get(vm, target, "kind")).as_str(),
        "text" | "password"
    );
    set(
        vm,
        view,
        "keyboardTarget",
        if show && editable {
            target
        } else {
            JValue::Null
        },
    );
    Ok(JValue::Null)
}

fn notify(vm: &mut Vm, view: JValue, gained: bool) -> R {
    let listener = get(vm, view, "onFocusChanged");
    if !listener.is_null_ref() {
        let state = opaque(vm, "Landroidx/compose/ui/focus/FocusState;")?;
        set(vm, state, "focused", JValue::Int(i32::from(gained)));
        callback(vm, listener, vec![state])?;
    }
    Ok(JValue::Null)
}

pub(in crate::custom_settings::compose) fn focus(vm: &mut Vm, direction: i32) -> R {
    let c = composer(vm)?;
    let root = get(vm, c, "view");
    let old = get(vm, root, "focused");
    let dialog = get(vm, root, "composeDialog");
    let mut pending = vec![if dialog.is_null_ref() { root } else { dialog }];
    let mut candidates = vec![];
    let mut seen = 0;
    while let Some(node) = pending.pop() {
        seen += 1;
        if seen > 4096 {
            return Err(failure(vm, "Compose focus tree limit"));
        }
        if matches!(get(vm, node, "visibility"), JValue::Int(4 | 8))
            || get(vm, node, "enabled") == JValue::Int(0)
        {
            continue;
        }
        if matches!(
            text(vm, get(vm, node, "kind")).as_str(),
            "text" | "password" | "choice" | "toggle" | "button" | "slider"
        ) || !get(vm, node, "click").is_null_ref()
        {
            candidates.push(node);
        }
        pending.extend(list(vm, get(vm, node, "children")).into_iter().rev());
    }
    let current = candidates.iter().position(|v| *v == old);
    let next = match direction {
        0 => JValue::Null,
        1 | 4 | 6 => candidates
            .get(current.map_or(0, |i| i + 1))
            .copied()
            .unwrap_or(JValue::Null),
        2 | 3 | 5 => current
            .unwrap_or(candidates.len())
            .checked_sub(1)
            .map_or(JValue::Null, |i| candidates[i]),
        _ => JValue::Null,
    };
    if direction != 0 && next.is_null_ref() {
        return Ok(JValue::Int(0));
    }
    set(vm, root, "focused", next);
    notify(vm, old, false)?;
    if get(vm, root, "focused") == next {
        notify(vm, next, true)?;
    }
    if !get(vm, root, "keyboardTarget").is_null_ref() {
        keyboard(vm, true)?;
    }
    Ok(if direction == 0 {
        JValue::Null
    } else {
        JValue::Int(1)
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use JValue::{Int, Null};
    #[test]
    fn detached_focus_skips_disabled_and_retargets_keyboard() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let c = composer(&mut vm).unwrap();
        let root = opaque(&mut vm, VIEW).unwrap();
        set(&mut vm, c, "parent", root);
        set(&mut vm, c, "view", root);
        let a = widgets::control(&mut vm, "text").unwrap();
        let b = widgets::control(&mut vm, "text").unwrap();
        let d = widgets::control(&mut vm, "password").unwrap();
        set(&mut vm, b, "enabled", Int(0));
        let l = local(&mut vm, "getLocalFocusManager").unwrap();
        assert_eq!(l, local(&mut vm, "getLocalFocusManager").unwrap());
        assert_eq!(focus(&mut vm, 1).unwrap(), Int(1));
        keyboard(&mut vm, true).unwrap();
        assert_eq!(get(&vm, root, "keyboardTarget"), a);
        assert_eq!(focus(&mut vm, 1).unwrap(), Int(1));
        assert_eq!(get(&vm, root, "keyboardTarget"), d);
        assert_eq!(focus(&mut vm, 1).unwrap(), Int(0));
        focus(&mut vm, 0).unwrap();
        assert_eq!(get(&vm, root, "keyboardTarget"), Null);
        assert!(installed_activity(&mut vm).is_none());
    }
    #[test]
    fn detached_composition_disposes_and_does_not_bind_unknown_overloads() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let root = opaque(&mut vm, VIEW).unwrap();
        let block = "Ldexvm/internal/DetachedComposeContent;";
        let content = opaque(&mut vm, block).unwrap();
        vm.register_platform_method(
            block,
            "invoke",
            "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
            true,
            |vm, _| {
                widgets::control(vm, "label")?;
                Ok(Null)
            },
        )
        .unwrap();
        runtime::dispatch(
            &mut vm,
            VIEW,
            "setContent",
            "(Lkotlin/jvm/functions/Function2;)V",
            &[root, content],
        )
        .unwrap();
        assert_eq!(list(&vm, get(&vm, root, "children")).len(), 1);
        runtime::dispatch(&mut vm, VIEW, "disposeComposition", "()V", &[root]).unwrap();
        assert!(list(&vm, get(&vm, root, "children")).is_empty());
        assert!(binding("ui/platform/ComposeView;", "setContent", "()V").is_none());
        assert!(installed_activity(&mut vm).is_none());
    }

    #[test]
    fn alert_uses_modal_parent_and_restores_it_when_slot_fails() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let c = composer(&mut vm).unwrap();
        let root = opaque(&mut vm, VIEW).unwrap();
        set(&mut vm, c, "parent", root);
        set(&mut vm, c, "view", root);
        let block = "Ldexvm/internal/ComposeDialogSlot;";
        let content = opaque(&mut vm, block).unwrap();
        vm.register_platform_method(
            block,
            "invoke",
            "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
            true,
            |vm, a| {
                if get(vm, a[0], "fail") == Int(1) {
                    return Err(failure(vm, "slot failed"));
                }
                widgets::control(vm, "label")?;
                Ok(Null)
            },
        )
        .unwrap();
        let mut args = [Null; 18];
        args[1] = content;
        args[5] = content;
        args[14] = c;
        let class = "Landroidx/compose/material3/AndroidAlertDialog_androidKt;";
        runtime::dispatch(
            &mut vm,
            class,
            "AlertDialog-Oix01E0",
            ALERTDIALOG_SIG,
            &args,
        )
        .unwrap();
        let modal = get(&vm, root, "composeDialog");
        assert_eq!(list(&vm, get(&vm, modal, "children")).len(), 2);
        assert_eq!(get(&vm, c, "parent"), root);
        set(&mut vm, content, "fail", Int(1));
        assert!(runtime::dispatch(
            &mut vm,
            class,
            "AlertDialog-Oix01E0",
            ALERTDIALOG_SIG,
            &args
        )
        .is_err());
        assert_eq!(get(&vm, root, "composeDialog"), modal);
        assert_eq!(get(&vm, c, "parent"), root);
    }
}
