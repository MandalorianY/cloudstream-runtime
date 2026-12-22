use super::*;

const STATE: &str = "Landroidx/compose/foundation/text/input/TextFieldState;";

pub(super) fn dispatch(
    vm: &mut Vm,
    class: &str,
    name: &str,
    parameters: &[&str],
    args: &[JValue],
) -> Option<R> {
    Some(match (class, name) {
        ("Landroidx/compose/foundation/text/input/TextFieldStateKt;", name)
            if name.starts_with("rememberTextFieldState-") =>
        {
            remember(vm, args[0])
        }
        (STATE, "getText") => Ok(get(vm, args[0], "value")),
        ("Landroidx/compose/material3/OutlinedTextFieldKt;", "OutlinedTextField")
            if parameters.first() == Some(&STATE) =>
        {
            field(vm, parameters, args)
        }
        (
            "Landroidx/compose/material3/OutlinedTextFieldKt;"
            | "Landroidx/compose/material3/TextFieldKt;",
            "OutlinedTextField" | "TextField",
        ) if parameters
            .starts_with(&["Ljava/lang/String;", "Lkotlin/jvm/functions/Function1;"]) =>
        {
            value_field(vm, parameters, args)
        }
        _ => return None,
    })
}

fn control(vm: &mut Vm, parameters: &[&str], args: &[JValue]) -> R {
    let param = |ty: &str| {
        parameters
            .iter()
            .position(|&p| p == ty)
            .and_then(|i| args.get(i))
            .copied()
            .unwrap_or(JValue::Null)
    };
    let visual = param("Landroidx/compose/ui/text/input/VisualTransformation;");
    let keyboard = param("Landroidx/compose/foundation/text/KeyboardOptions;");
    let secret = matches!(get(vm, keyboard, "keyboardType"), JValue::Int(7 | 8))
        || matches!(visual,JValue::Obj(id) if vm.class_desc_str(vm.arena.objects[id as usize].class) == "androidx.compose.ui.text.input.PasswordVisualTransformation");
    let control = widgets::control(vm, if secret { "password" } else { "text" })?;
    set(
        vm,
        control,
        "textFieldColors",
        param("Landroidx/compose/material3/TextFieldColors;"),
    );
    // Value and state overloads both put enabled and readOnly immediately
    // after the modifier. The trailing mask controls their default values.
    if let Some(i) = parameters
        .iter()
        .position(|&p| p == "Landroidx/compose/ui/Modifier;")
    {
        if parameters.get(i + 1..i + 3) == Some(&["Z", "Z"][..]) && i < 29 {
            let defaults = args.last().map_or(0, |v| v.as_int());
            let enabled = defaults & (1 << (i + 1)) != 0 || args[i + 1].truthy();
            let readonly = defaults & (1 << (i + 2)) == 0 && args[i + 2].truthy();
            set(
                vm,
                control,
                "enabled",
                JValue::Int(i32::from(enabled && !readonly)),
            );
        }
    }
    let modifier = param("Landroidx/compose/ui/Modifier;");
    for key in ["onPreviewKeyEvent", "onFocusChanged"] {
        set(vm, control, key, get(vm, modifier, key));
    }
    Ok(control)
}

fn value_field(vm: &mut Vm, parameters: &[&str], args: &[JValue]) -> R {
    let control = control(vm, parameters, args)?;
    set(vm, control, "text", args[0]);
    set(vm, control, "composeChange", args[1]);
    set(vm, control, "composeCallback", JValue::Int(1));
    if let Some(index) = parameters
        .iter()
        .position(|p| *p == "Lkotlin/jvm/functions/Function2;")
    {
        label(vm, control, "hint", args[index], None)?;
        if get(vm, control, "hint").is_null_ref()
            && parameters.get(index + 1) == Some(&"Lkotlin/jvm/functions/Function2;")
        {
            label(vm, control, "hint", args[index + 1], None)?;
        }
    }
    Ok(JValue::Null)
}

fn remember(vm: &mut Vm, initial: JValue) -> R {
    let c = composer(vm)?;
    slots::start(vm, c, -224_002)?;
    let mut state = slots::read(vm, c)?;
    if state == runtime::empty(vm)? {
        state = opaque(vm, STATE)?;
        set(vm, state, "value", initial);
        slots::write(vm, c, state)?;
    }
    slots::end(vm, c)?;
    Ok(state)
}

fn field(vm: &mut Vm, parameters: &[&str], args: &[JValue]) -> R {
    let control = control(vm, parameters, args)?;
    set(vm, control, "state", args[0]);
    set(vm, control, "text", get(vm, args[0], "value"));
    set(vm, control, "composeCallback", JValue::Int(1));
    if let Some(label_index) = parameters
        .iter()
        .position(|p| *p == "Lkotlin/jvm/functions/Function3;")
    {
        let scope = opaque(vm, "Landroidx/compose/material3/TextFieldLabelScope;")?;
        label(vm, control, "hint", args[label_index], Some(scope))?;
        // The state-based overload places supporting text after the prefix and suffix slots.
        let supporting = label_index + 6;
        if parameters.get(supporting) == Some(&"Lkotlin/jvm/functions/Function2;") {
            label(vm, control, "error", args[supporting], None)?;
        }
    }
    Ok(JValue::Null)
}

fn label(
    vm: &mut Vm,
    control: JValue,
    property: &str,
    content: JValue,
    scope: Option<JValue>,
) -> R {
    if content.is_null_ref() {
        return Ok(JValue::Null);
    }
    let c = composer(vm)?;
    let parent = get(vm, c, "parent");
    let container = opaque(vm, "Ljava/lang/Object;")?;
    set(vm, c, "parent", container);
    let rendered = if let Some(scope) = scope {
        let changed = boxed_int(vm, 1)?;
        callback(vm, content, vec![scope, c, changed])
    } else {
        compose_callback(vm, content)
    };
    set(vm, c, "parent", parent);
    rendered?;
    if let Some(label) = semantics::first_label(vm, container, 0) {
        set(vm, control, property, get(vm, label, "text"));
    }
    Ok(JValue::Null)
}

pub(super) fn edit(vm: &mut Vm, control: JValue, action: &Value) -> R {
    let text = action["text"]
        .as_str()
        .filter(|value| value.len() <= 8192)
        .ok_or_else(|| failure(vm, "invalid settings text"))?;
    if !get(vm, control, "sliderMin").is_null_ref() {
        return slider::edit(vm, control, text);
    }
    let value = vm.alloc_string(text);
    let on_change = get(vm, control, "composeChange");
    if !on_change.is_null_ref() {
        return callback(vm, on_change, vec![value]);
    }
    let state = get(vm, control, "state");
    set(vm, state, "value", value);
    Ok(JValue::Null)
}
