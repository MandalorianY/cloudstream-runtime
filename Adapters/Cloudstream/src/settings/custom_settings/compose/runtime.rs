use super::*;

pub(super) const CONTROL_PROPERTIES: [&str; 18] = [
    "weight",
    "fill",
    "alignment",
    "matchParentSize",
    "arrangement",
    "propagateMinConstraints",
    "verticalScroll",
    "horizontalScroll",
    "interactionSource",
    "onPreviewKeyEvent",
    "onFocusChanged",
    "orientation",
    "click",
    "composeCallback",
    "composeChange",
    "kind",
    "checked",
    "enabled",
];

pub(super) fn dispatch(vm: &mut Vm, class: &str, name: &str, signature: &str, a: &[JValue]) -> R {
    if class == "Landroidx/compose/material3/SliderKt;"
        && name == "Slider"
        && signature == slider::SIGNATURE
    {
        return slider::render(vm, a);
    }
    let (parameters, result) = parse_sig(signature);
    if let Some(value) = typography::dispatch(vm, class, name, &parameters, result, a) {
        return value;
    }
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
                    slots::start(vm, c, -347513)?;
                    let result = callback(vm, a[content], vec![scope, c, changed]);
                    slots::end(vm, c)?;
                    return result;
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
    if class=="Landroidx/compose/runtime/EffectsKt;" && name=="DisposableEffect" && signature=="(Ljava/lang/Object;Lkotlin/jvm/functions/Function1;Landroidx/compose/runtime/Composer;I)V" {
        return effects::schedule(vm,a);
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
    if class.ends_with("CompositionLocalsKt;")
        && matches!(
            name,
            "getLocalFocusManager" | "getLocalSoftwareKeyboardController"
        )
        || class.ends_with("AndroidCompositionLocals_androidKt;") && name == "getLocalContext"
    {
        return portable::controls::local(vm, name);
    }
    if class == "Landroidx/compose/ui/focus/FocusManager;" && name == "moveFocus-3ESFkO8" {
        return portable::controls::focus(vm, a[1].as_int());
    }
    if class == "Landroidx/compose/ui/platform/SoftwareKeyboardController;" && name == "show" {
        return portable::controls::keyboard(vm, true);
    }
    if class.ends_with("RecomposeScopeImplKt;") && name == "updateChangedFlags" {
        let flags = a[0].as_int();
        let low = flags & 0x12492492;
        let high = flags & 0x24924924;
        return Ok(JValue::Int(
            (flags & !0x36db6db6) | low | (high >> 1) | ((low << 1) & high),
        ));
    }
    if class=="Landroidx/compose/runtime/EffectsKt;" && name=="LaunchedEffect" && signature=="(Ljava/lang/Object;Lkotlin/jvm/functions/Function2;Landroidx/compose/runtime/Composer;I)V"{
       return effects::launched(vm,a);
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
        nodes::apply(vm, parent, a[1]);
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
                if installed_activity(vm).is_some() {
                    retain(vm, a[0])?;
                }
                set(vm, a[0], "context", a[1]);
                string(vm, a[0], "kind", "group");
                return Ok(JValue::Null);
            }
            "disposeComposition" if signature == "()V" => {
                let view = a[0];
                set(vm, view, "pendingDisposables", JValue::Null);
                effects::commit(vm, view)?;
                effects::finish(vm, view)?;
                let c = composer(vm)?;
                if get(vm, c, "view") == view {
                    slots::reset(vm, c)?;
                    slots::remove_inactive(vm, c)?;
                    set(vm, c, "parent", JValue::Null);
                    set(vm, c, "view", JValue::Null);
                }
                for key in [
                    "children",
                    "composeDialog",
                    "focused",
                    "backHandler",
                    "keyboardTarget",
                    "composeContent",
                ] {
                    set(vm, view, key, JValue::Null);
                }
                return Ok(JValue::Null);
            }
            "setContent" => {
                set(vm, a[0], "composeContent", a[1]);
                return render(vm, a[0]);
            }
            "setViewCompositionStrategy" => {
                set(vm, a[0], "strategy", a[1]);
                return Ok(JValue::Null);
            }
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
            "shouldExecute" => return Ok(JValue::Int(1)),
            "getInserting" => {
                let slot = get(vm, get(vm, c, "parent"), "nodeSlot");
                return Ok(JValue::Int(i32::from(get(vm, slot, "node").is_null_ref())));
            }
            "endRestartGroup" => return nodes::restart(vm, c),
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
            "startNode" | "startReusableNode" => return nodes::start(vm, c),
            "createNode" | "useNode" => return nodes::attach(vm, a),
            "skipToGroupEnd" => return slots::skip(vm, c),
            "endNode" => {
                let parent = get(vm, c, "parent");
                set(vm, c, "parent", get(vm, parent, "composeParent"));
                return Ok(JValue::Null);
            }
            "apply" | "skipCurrentGroup" => return Ok(JValue::Null),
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
    if class == "Landroidx/compose/runtime/SnapshotIntStateKt;"
        && name == "mutableIntStateOf"
        && signature == "(I)Landroidx/compose/runtime/MutableIntState;"
    {
        let state = opaque(vm, result)?;
        let value = boxed_int(vm, a[0].as_int())?;
        set(vm, state, "value", value);
        return Ok(state);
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
    if class=="Landroidx/compose/runtime/SnapshotStateKt;" && name=="produceState" && signature=="(Ljava/lang/Object;Lkotlin/jvm/functions/Function2;Landroidx/compose/runtime/Composer;I)Landroidx/compose/runtime/State;" {
        return effects::produce(vm,a)
    }
    if class.ends_with("State;") || class == "Landroidx/compose/runtime/ProduceStateScope;" {
        match name {
            "getValue" => return Ok(get(vm, a[0], "value")),
            "getIntValue" if signature == "()I" => {
                return invoke(vm, get(vm, a[0], "value"), "intValue", "()I", vec![]);
            }
            "setValue" | "setIntValue" => {
                let value = if name == "setIntValue" {
                    boxed_int(vm, a[1].as_int())?
                } else {
                    a[1]
                };
                let old = get(vm, a[0], "value");
                let equal = vm
                    .invoke_static(
                        "Lkotlin/jvm/internal/Intrinsics;",
                        "areEqual",
                        "(Ljava/lang/Object;Ljava/lang/Object;)Z",
                        vec![old, value],
                    )
                    .map_err(NatErr::Fatal)?
                    .truthy();
                if !equal && (installed_activity(vm).is_some() || has_detached_composition(vm)) {
                    let c = composer(vm)?;
                    set(vm, c, "dirty", JValue::Int(1));
                }
                set(vm, a[0], "value", value);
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
        let c = composer(vm)?;
        let saved = get(vm, c, "locals");
        let mut locals = list(vm, saved);
        locals.extend_from_slice(&values);
        let all = slots::list_value(vm, locals)?;
        set(vm, c, "locals", all);
        let mut previous = vec![];
        for value in values {
            let local = get(vm, value, "local");
            previous.push((local, get(vm, local, "provided")));
            set(vm, local, "provided", get(vm, value, "value"));
        }
        let result = if parameters.get(2) == Some(&COMPOSER) && !a[2].is_null_ref() {
            let changed = boxed_int(vm, 1)?;
            callback(vm, a[1], vec![a[2], changed])
        } else {
            compose_callback(vm, a[1])
        };
        set(vm, c, "locals", saved);
        for (local, previous) in previous.into_iter().rev() {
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
        if matches!(name, "onPreviewKeyEvent" | "onFocusChanged") && a.len() == 2 {
            set(vm, value, name, a[1]);
        }
        if class.ends_with("ScrollKt;") && a.len() == 7 {
            let axis = if name.starts_with("vertical") {
                "verticalScroll"
            } else {
                "horizontalScroll"
            };
            let config = opaque(vm, "Ljava/lang/Object;")?;
            let mask = a[5].as_int();
            set(vm, config, "state", a[1]);
            set(
                vm,
                config,
                "enabled",
                JValue::Int(i32::from(mask & 2 != 0 || a[2].truthy())),
            );
            if mask & 4 == 0 {
                set(vm, config, "flingBehavior", a[3]);
            }
            set(
                vm,
                config,
                "reverse",
                JValue::Int(i32::from(mask & 8 == 0 && a[4].truthy())),
            );
            set(vm, value, axis, config);
        }
        if class.ends_with("ClickableKt;") {
            if name == "clickable-oSLSa3U$default" && a.len() == 8 {
                let mask = a[6].as_int();
                set(
                    vm,
                    value,
                    "enabled",
                    JValue::Int(i32::from(mask & 1 != 0 || a[1].truthy())),
                );
                if mask & 8 == 0 {
                    set(vm, value, "interactionSource", a[4]);
                }
            }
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
    let value = node_value(vm, "Ljava/lang/Object;")?;
    set(vm, c, "empty", value);
    Ok(value)
}
pub(super) fn render(vm: &mut Vm, view: JValue) -> R {
    let c = composer(vm)?;
    set(vm, c, "view", view);
    set(vm, c, "completedEffects", JValue::Null);
    for _ in 0..8 {
        if installed_activity(vm).is_some() {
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
        }
        slots::reset(vm, c)?;
        set(vm, c, "effects", JValue::Null);
        set(vm, c, "parent", view);
        set(vm, view, "backHandler", JValue::Null);
        set(vm, view, "children", JValue::Null);
        set(vm, view, "composeDialog", JValue::Null);
        set(vm, view, "screenTitle", JValue::Null);
        set(vm, view, "pendingProducers", JValue::Null);
        set(vm, view, "pendingDisposables", JValue::Null);
        compose_callback(vm, get(vm, view, "composeContent"))?;
        effects::commit(vm, view)?;
        effects::launch(vm, view)?;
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
            effects::finish(vm, view)?;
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
