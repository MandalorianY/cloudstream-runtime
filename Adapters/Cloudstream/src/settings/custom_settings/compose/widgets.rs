use super::*;

pub(super) fn control(vm: &mut Vm, kind: &str) -> R {
    let c = composer(vm)?;
    let value = node_value(vm, "Landroid/view/View;")?;
    string(vm, value, "kind", kind);
    set(vm, value, "orientation", JValue::Int(1));
    set(vm, value, "composeView", get(vm, c, "view"));
    add(vm, get(vm, c, "parent"), value)?;
    Ok(value)
}
fn enabled(a: &[JValue], parameters: &[&str], start: usize) -> bool {
    let Some(index) = parameters
        .iter()
        .enumerate()
        .skip(start)
        .find_map(|(i, p)| (*p == "Z").then_some(i))
    else {
        return true;
    };
    let defaults = a.last().copied().unwrap_or(JValue::Int(0)).as_int();
    (defaults & (1 << index)) != 0 || a[index].as_int() != 0
}
pub(super) fn dispatch(
    vm: &mut Vm,
    class: &str,
    name: &str,
    signature: &str,
    a: &[JValue],
) -> Option<R> {
    if !(class.starts_with("Landroidx/compose/material") || class.ends_with("BasicTextKt;")) {
        return None;
    }
    if !(name.starts_with("Text-")
        || name == "Text"
        || name.starts_with("BasicText")
        || name.starts_with("Icon-")
        || name == "Icon"
        || name.starts_with("HorizontalDivider")
        || [
            "Checkbox",
            "Switch",
            "RadioButton",
            "Button",
            "OutlinedButton",
            "TextButton",
            "IconButton",
        ]
        .contains(&name))
    {
        return None;
    }
    let (parameters, _) = parse_sig(signature);
    let result = (|| {
        if name.starts_with("Text-") || name == "Text" || name.starts_with("BasicText") {
            let value = control(vm, "label")?;
            set(vm, value, "text", a[0]);
            if let Some(index) = parameters
                .iter()
                .position(|p| *p == "Landroidx/compose/ui/Modifier;")
            {
                for key in ["click", "composeCallback"] {
                    set(vm, value, key, get(vm, a[index], key));
                }
            }
            return Ok(JValue::Null);
        }
        if name == "Icon-ww6aTOc" && a.len() == 7 && !a[1].is_null_ref() {
            let icon = control(vm, "label")?;
            set(vm, icon, "text", a[1]);
            set(vm, icon, "imageVector", a[0]);
            for key in ["click", "composeCallback"] {
                set(vm, icon, key, get(vm, a[2], key));
            }
            return Ok(JValue::Null);
        }
        if name.starts_with("Icon-") || name == "Icon" || name.starts_with("HorizontalDivider") {
            return Ok(JValue::Null);
        }
        if ["Checkbox", "Switch", "RadioButton"].contains(&name) {
            if a[1].is_null_ref() {
                return Ok(JValue::Null);
            }
            let radio = name == "RadioButton";
            let value = control(vm, if radio { "choice" } else { "toggle" })?;
            if let Some(i) = parameters.iter().position(|&p| {
                p == "Landroidx/compose/foundation/interaction/MutableInteractionSource;"
            }) {
                set(vm, value, "interactionSource", a[i]);
            }
            set(vm, value, "checked", a[0]);
            set(
                vm,
                value,
                "enabled",
                JValue::Int(i32::from(enabled(a, &parameters, 1))),
            );
            set(
                vm,
                value,
                if radio { "click" } else { "composeChange" },
                a[1],
            );
            set(vm, value, "composeCallback", JValue::Int(1));
            return Ok(JValue::Null);
        }
        if ["Button", "OutlinedButton", "TextButton", "IconButton"].contains(&name) {
            let value = control(vm, "button")?;
            if let Some(i) = parameters
                .iter()
                .position(|&p| p == "Landroidx/compose/material3/ButtonElevation;")
            {
                set(vm, value, "buttonElevation", a[i]);
            }
            set(vm, value, "click", a[0]);
            set(vm, value, "composeCallback", JValue::Int(1));
            set(
                vm,
                value,
                "enabled",
                JValue::Int(i32::from(enabled(a, &parameters, 1))),
            );
            let c = composer(vm)?;
            let parent = get(vm, c, "parent");
            set(vm, c, "parent", value);
            let rendered = if let Some(index) = parameters
                .iter()
                .position(|p| *p == "Lkotlin/jvm/functions/Function3;")
            {
                let scope = opaque(vm, "Landroidx/compose/foundation/layout/RowScope;")?;
                let changed = boxed_int(vm, 1)?;
                callback(vm, a[index], vec![scope, c, changed])
            } else if let Some(index) = parameters
                .iter()
                .position(|p| *p == "Lkotlin/jvm/functions/Function2;")
            {
                compose_callback(vm, a[index])
            } else {
                Ok(JValue::Null)
            };
            set(vm, c, "parent", parent);
            rendered?;
            return Ok(JValue::Null);
        }
        Err(failure(vm, "unmatched Compose control"))
    })();
    if name.starts_with("Text-")
        || name == "Text"
        || name.starts_with("BasicText")
        || name.starts_with("Icon-")
        || name == "Icon"
        || name.starts_with("HorizontalDivider")
        || [
            "Checkbox",
            "Switch",
            "RadioButton",
            "Button",
            "OutlinedButton",
            "TextButton",
            "IconButton",
        ]
        .contains(&name)
    {
        Some(result)
    } else {
        None
    }
}
