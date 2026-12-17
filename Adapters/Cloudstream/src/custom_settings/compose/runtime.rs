use super::*;

const CONTROL_PROPERTIES: [&str; 7] = [
    "orientation",
    "click",
    "composeCallback",
    "composeChange",
    "kind",
    "checked",
    "enabled",
];

pub(super) fn dispatch(vm: &mut Vm, class: &str, name: &str, signature: &str, a: &[JValue]) -> R {
    let (parameters, result) = parse_sig(signature);
    if let Some(result) = containers::dispatch(vm, class, name, &parameters, a) {
        return result;
    }
    if let Some(result) = text_fields::dispatch(vm, class, name, &parameters, a) {
        return result;
    }
    if class.ends_with("AnimatedVisibilityKt;") && name == "AnimatedVisibility" {
        if let Some(visible) = parameters.iter().position(|p| *p == "Z") {
            if a[visible].truthy() {
                if let Some(content) = parameters
                    .iter()
                    .position(|p| *p == "Lkotlin/jvm/functions/Function3;")
                {
                    let scope = opaque(vm, "Landroidx/compose/animation/AnimatedVisibilityScope;")?;
                    let c = composer(vm)?;
                    let changed = boxed_int(vm, 1)?;
                    return callback(vm, a[content], vec![scope, c, changed]);
                }
            }
            return Ok(JValue::Null);
        }
    }
    if let Some(result) = widgets::dispatch(vm, class, name, signature, a) {
        return result;
    }
    if class == "Landroidx/compose/runtime/EffectsKt;"
        && name == "createCompositionCoroutineScope"
        && signature == "(Lkotlin/coroutines/CoroutineContext;Landroidx/compose/runtime/Composer;)Lkotlinx/coroutines/CoroutineScope;"
    {
        let scope = vm.create_owned_coroutine_scope(a[0])?;
        slots::track_scope(vm, a[1], scope);
        return Ok(scope);
    }
    if name == "SideEffect" {
        let c = composer(vm)?;
        let mut effects = list(vm, get(vm, c, "effects"));
        effects.push(a[0]);
        let effects = slots::list_value(vm, effects)?;
        set(vm, c, "effects", effects);
        return Ok(JValue::Null);
    }
    if class == "Landroidx/compose/foundation/interaction/InteractionSourceKt;"
        && name == "MutableInteractionSource"
        && result.ends_with("/MutableInteractionSource;")
    {
        // Identity is remembered by the Compose slot table, not a global.
        return opaque(vm, result);
    }
    if class.ends_with("/layout/PaddingKt;")
        && name.starts_with("PaddingValues-")
        && parameters.as_slice() == ["F", "F"]
    {
        let padding = opaque(vm, result)?;
        set(vm, padding, "horizontal", a[0]);
        set(vm, padding, "vertical", a[1]);
        return Ok(padding);
    }
    if name == "rememberScrollState" {
        return opaque(vm, result);
    }
    if class.ends_with("ComposedModifierKt;") && name == "materializeModifier" {
        return Ok(a[1]);
    }
    if class.ends_with("AndroidCompositionLocals_androidKt;") && name == "getLocalContext" {
        let local = opaque(vm, result)?;
        let context = activity(vm, &[])?;
        set(vm, local, "provided", context);
        return Ok(local);
    }
    if class.ends_with("BoxKt;")
        && name == "Box"
        && !parameters
            .iter()
            .any(|p| p.starts_with("Lkotlin/jvm/functions/"))
    {
        return Ok(JValue::Null);
    }
    if name.ends_with("MeasurePolicy") || name == "maybeCachedBoxMeasurePolicy" {
        let value = opaque(vm, result)?;
        set(
            vm,
            value,
            "orientation",
            JValue::Int(if name.starts_with("row") { 0 } else { 1 }),
        );
        return Ok(value);
    }
    if class.ends_with("Updater;") && name.starts_with("set-") {
        let c = composer(vm)?;
        let parent = get(vm, c, "parent");
        for key in CONTROL_PROPERTIES {
            let value = get(vm, a[1], key);
            if value != JValue::Null {
                set(vm, parent, key, value);
            }
        }
        return Ok(JValue::Null);
    }
    if class.ends_with("ColorKt;") && name == "Color" {
        let value = match a[0] {
            JValue::Long(v) => v,
            JValue::Int(v) => i64::from(v as u32),
            _ => 0,
        };
        return Ok(JValue::Long(value << 32));
    }
    if name == "MaterialTheme" {
        if let Some(index) = parameters
            .iter()
            .position(|p| *p == "Lkotlin/jvm/functions/Function2;")
        {
            return compose_callback(vm, a[index]);
        }
    }
    if class.ends_with("ComposableLambdaKt;") {
        return Ok(a[2]);
    }
    if class == VIEW {
        match name {
            "<init>" => {
                retain(vm, a[0])?;
                string(vm, a[0], "kind", "group");
                return Ok(JValue::Null);
            }
            "setContent" => {
                set(vm, a[0], "composeContent", a[1]);
                return render(vm, a[0]);
            }
            "setViewCompositionStrategy" => return Ok(JValue::Null),
            _ => {}
        }
    }
    if class == COMPOSER {
        let c = a[0];
        match name {
            "getSkipping" | "getDefaultsInvalid" => return Ok(JValue::Int(0)),
            "changed" | "changedInstance" => {
                return slots::changed(vm, c, a[1], name == "changedInstance")
            }
            "shouldExecute" | "getInserting" => return Ok(JValue::Int(1)),
            "rememberedValue" => {
                return slots::read(vm, c);
            }
            "updateRememberedValue" => {
                return slots::write(vm, c, a[1]);
            }
            "consume" => {
                let value = get(vm, a[1], "provided");
                if !value.is_null_ref() {
                    return Ok(value);
                }
                return callback(vm, get(vm, a[1], "default"), vec![]);
            }
            "startNode" | "startReusableNode" => {
                let group = new(vm, "Landroid/view/View;")?;
                string(vm, group, "kind", "group");
                set(vm, group, "composeView", get(vm, c, "view"));
                set(vm, group, "orientation", JValue::Int(1));
                let parent = get(vm, c, "parent");
                add(vm, parent, group)?;
                set(vm, group, "composeParent", parent);
                set(vm, c, "parent", group);
                return Ok(JValue::Null);
            }
            "endNode" => {
                let parent = get(vm, c, "parent");
                set(vm, c, "parent", get(vm, parent, "composeParent"));
                return Ok(JValue::Null);
            }
            "createNode" | "useNode" | "apply" | "skipToGroupEnd" | "skipCurrentGroup" => {
                return Ok(JValue::Null)
            }
            _ if name.starts_with("start") => {
                slots::start(vm, c, a.get(1).copied().unwrap_or(JValue::Int(0)).as_int())?;
                return if result == COMPOSER {
                    Ok(c)
                } else {
                    Ok(JValue::Null)
                };
            }
            _ if name.starts_with("end") => {
                slots::end(vm, c)?;
                return Ok(JValue::Null);
            }
            _ => {}
        }
    }
    if class.ends_with("Composer$Companion;") && name == "getEmpty" {
        return empty(vm);
    }
    if class.ends_with("SnapshotStateKt;") && name.starts_with("mutableStateOf") {
        let state = opaque(vm, "Landroidx/compose/runtime/MutableState;")?;
        set(vm, state, "value", a[0]);
        return Ok(state);
    }
    if class.ends_with("SnapshotStateKt;") && name == "mutableStateListOf" {
        let state = opaque(vm, "Landroidx/compose/runtime/snapshots/SnapshotStateList;")?;
        vm.arena.objects[state.as_obj() as usize].native = Some(Native::List(vec![]));
        return Ok(state);
    }
    if class.ends_with("State;") {
        match name {
            "getValue" => return Ok(get(vm, a[0], "value")),
            "setValue" => {
                let old = get(vm, a[0], "value");
                let equal = vm
                    .invoke_static(
                        "Lkotlin/jvm/internal/Intrinsics;",
                        "areEqual",
                        "(Ljava/lang/Object;Ljava/lang/Object;)Z",
                        vec![old, a[1]],
                    )
                    .map_err(NatErr::Fatal)?
                    .truthy();
                if !equal {
                    let c = composer(vm)?;
                    set(vm, c, "dirty", JValue::Int(1));
                }
                set(vm, a[0], "value", a[1]);
                return Ok(JValue::Null);
            }
            _ => {}
        }
    }
    if class.ends_with("CompositionLocalKt;") && name.starts_with("compositionLocalOf") {
        let local = opaque(vm, "Landroidx/compose/runtime/ProvidableCompositionLocal;")?;
        set(vm, local, "default", a[1]);
        return Ok(local);
    }
    if name == "provides" {
        let value = opaque(vm, "Landroidx/compose/runtime/ProvidedValue;")?;
        set(vm, value, "local", a[0]);
        set(vm, value, "value", a[1]);
        return Ok(value);
    }
    if name == "CompositionLocalProvider" {
        let values = if parameters[0].starts_with('[') {
            list(vm, a[0])
        } else {
            vec![a[0]]
        };
        let mut previous = vec![];
        for value in values {
            let local = get(vm, value, "local");
            previous.push((local, get(vm, local, "provided")));
            set(vm, local, "provided", get(vm, value, "value"));
        }
        let result = compose_callback(vm, a[1]);
        for (local, previous) in previous {
            set(vm, local, "provided", previous);
        }
        return result;
    }
    if class.ends_with("ComposerKt;")
        || class.ends_with("ComposablesKt;")
        || class.ends_with("RecomposeScopeImplKt;")
    {
        return neutral(vm, result);
    }
    if name.starts_with("constructor-impl") {
        return Ok(a[0]);
    }
    if name == "box-impl" {
        let value = opaque(vm, result)?;
        set(vm, value, "value", a[0]);
        return Ok(value);
    }
    if name == "unbox-impl" {
        return Ok(get(vm, a[0], "value"));
    }
    if name == "<init>" {
        return Ok(JValue::Null);
    }
    // Non-rendering style objects still need identity for guest comparisons.
    if name.starts_with("get")
        || name.contains("Colors")
        || name.contains("colors")
        || name.contains("Shape")
        || name == "structuralEqualityPolicy"
    {
        return neutral(vm, result);
    }
    if result == "Landroidx/compose/ui/Modifier;" {
        let value = opaque(vm, result)?;
        let instance =
            !(class.ends_with("Kt;") || name.ends_with("-impl") || name.ends_with("$default"));
        let offset = usize::from(instance);
        let inputs = if name == "then" {
            vec![a[0], a[1]]
        } else {
            parameters
                .iter()
                .enumerate()
                .filter(|(_, ty)| **ty == result)
                .map(|(index, _)| a[index + offset])
                .collect()
        };
        for input in inputs {
            for key in CONTROL_PROPERTIES {
                let data = get(vm, input, key);
                if !data.is_null_ref() {
                    set(vm, value, key, data);
                }
            }
        }
        if class.ends_with("ClickableKt;") {
            if let Some(index) = parameters
                .iter()
                .position(|p| *p == "Lkotlin/jvm/functions/Function0;")
            {
                set(vm, value, "click", a[index]);
                set(vm, value, "composeCallback", JValue::Int(1));
            }
        }
        if matches!(
            class,
            "Landroidx/compose/foundation/selection/SelectableKt;"
                | "Landroidx/compose/foundation/selection/ToggleableKt;"
        ) {
            let toggle = class.ends_with("ToggleableKt;");
            let listener = if toggle {
                "Lkotlin/jvm/functions/Function1;"
            } else {
                "Lkotlin/jvm/functions/Function0;"
            };
            if let Some(index) = parameters.iter().position(|p| *p == listener) {
                let Some(checked) = parameters.iter().position(|p| *p == "Z") else {
                    return Err(failure(vm, "missing selection state"));
                };
                let default_enabled = name.ends_with("$default")
                    && a.get(a.len().saturating_sub(2))
                        .is_some_and(|mask| mask.as_int() & 2 != 0);
                let enabled =
                    default_enabled || a.get(checked + 1).is_some_and(|value| value.truthy());
                string(vm, value, "kind", if toggle { "toggle" } else { "choice" });
                set(vm, value, "checked", a[checked]);
                set(vm, value, "enabled", JValue::Int(i32::from(enabled)));
                set(
                    vm,
                    value,
                    if toggle { "composeChange" } else { "click" },
                    a[index],
                );
                set(vm, value, "composeCallback", JValue::Int(1));
            }
        }
        return Ok(value);
    }
    if class.ends_with("Updater;")
        || name == "BackHandler"
        || name == "Spacer"
        || name == "LaunchedEffect"
        || name == "updateScope"
        || name == "setViewCompositionStrategy"
    {
        return Ok(JValue::Null);
    }
    if class.starts_with("Landroidx/compose/ui/graphics/")
        || class.starts_with("Landroidx/compose/ui/unit/")
        || class.starts_with("Landroidx/compose/ui/text/")
        || class.starts_with("Landroidx/compose/foundation/shape/")
        || class.ends_with("ColorSchemeKt;")
        || class.ends_with("Arrangement;")
        || class.ends_with("TopAppBarDefaults;")
        || class.ends_with("WindowInsetsKt;")
        || matches!(
            class,
            "Landroidx/compose/material3/ColorScheme;" | "Landroidx/compose/material3/Typography;"
        )
    {
        return neutral(vm, result);
    }
    Err(failure(
        vm,
        &format!("Compose platform method {class}.{name}{signature}"),
    ))
}
fn neutral(vm: &mut Vm, result: &str) -> R {
    Ok(match result {
        "V" => JValue::Null,
        "Z" | "I" => JValue::Int(0),
        "J" => JValue::Long(0),
        "F" => JValue::Float(0.0),
        "D" => JValue::Double(0.0),
        class if class.starts_with('L') => return opaque(vm, class),
        _ => JValue::Null,
    })
}
pub(super) fn empty(vm: &mut Vm) -> R {
    let c = composer(vm)?;
    let value = get(vm, c, "empty");
    if !value.is_null_ref() {
        return Ok(value);
    }
    let value = new(vm, "Ljava/lang/Object;")?;
    set(vm, c, "empty", value);
    Ok(value)
}
pub(super) fn render(vm: &mut Vm, view: JValue) -> R {
    let c = composer(vm)?;
    set(vm, c, "view", view);
    set(vm, c, "completedEffects", JValue::Null);
    for _ in 0..8 {
        let root = roots(vm)?;
        let obsolete: Vec<_> = vm.classes[root as usize]
            .statics
            .iter()
            .enumerate()
            .skip(2)
            .filter(|(_, value)| get(vm, **value, "composeView") == view)
            .map(|(index, _)| index)
            .collect();
        for index in obsolete {
            vm.classes[root as usize].statics[index] = JValue::Null;
        }
        slots::reset(vm, c)?;
        set(vm, c, "effects", JValue::Null);
        set(vm, c, "parent", view);
        set(vm, view, "children", JValue::Null);
        set(vm, view, "composeDialog", JValue::Null);
        set(vm, view, "screenTitle", JValue::Null);
        compose_callback(vm, get(vm, view, "composeContent"))?;
        for effect in list(vm, get(vm, c, "effects")) {
            let mut completed = list(vm, get(vm, c, "completedEffects"));
            if !completed.contains(&effect) {
                completed.push(effect);
                let completed = slots::list_value(vm, completed)?;
                set(vm, c, "completedEffects", completed);
                callback(vm, effect, vec![])?;
            }
        }
        if get(vm, c, "dirty") != JValue::Int(1) {
            slots::remove_inactive(vm, c)?;
            semantics::finish(vm, view);
            let dialog = get(vm, view, "composeDialog");
            if !dialog.is_null_ref() {
                semantics::finish_dialog(vm, dialog);
            }
            return Ok(JValue::Null);
        }
    }
    Err(failure(vm, "settings composition did not settle"))
}
