use super::*;

const LAZY_SCOPE: &str = "Landroidx/compose/foundation/lazy/LazyListScope;";
const ITEM_SCOPE: &str = "Landroidx/compose/foundation/lazy/LazyItemScope;";

pub(super) fn dispatch(
    vm: &mut Vm,
    class: &str,
    name: &str,
    parameters: &[&str],
    args: &[JValue],
) -> Option<R> {
    Some(match (class, name) {
        ("Landroidx/compose/material3/AndroidAlertDialog_androidKt;", "AlertDialog-Oix01E0")
            if args.len() == 18 =>
        {
            // Icon, title, body, dismiss and confirm each own a composable slot.
            dialog(
                vm,
                args[0],
                args[13],
                &[args[4], args[5], args[6], args[3], args[1]],
            )
        }
        ("Landroidx/compose/material3/SurfaceKt;", name) if name.starts_with("Surface-") => {
            content(vm, parameters, args)
        }
        ("Landroidx/compose/material3/AppBarKt;", name) if name.starts_with("TopAppBar-") => {
            app_bar(vm, parameters, args)
        }
        ("Landroidx/compose/foundation/lazy/LazyDslKt;", "LazyColumn") => {
            lazy_column(vm, parameters, args)
        }
        ("Landroidx/compose/foundation/lazy/LazyListScope$-CC;", "item$default")
            if args.len() == 6 =>
        {
            item(vm, args)
        }
        (LAZY_SCOPE, "items") if args.len() == 5 => items(vm, args),
        ("Landroidx/compose/foundation/layout/FlowLayoutKt;", "FlowRow") => {
            flow_row(vm, parameters, args)
        }
        ("Landroidx/compose/ui/window/AndroidDialog_androidKt;", "Dialog") if args.len() >= 3 => {
            dialog(vm, args[0], args[1], &args[2..3])
        }
        _ => return None,
    })
}

fn content(vm: &mut Vm, parameters: &[&str], args: &[JValue]) -> R {
    let index = parameters
        .iter()
        .position(|p| *p == "Lkotlin/jvm/functions/Function2;")
        .ok_or_else(|| failure(vm, "missing Compose content"))?;
    compose_callback(vm, args[index])
}

fn app_bar(vm: &mut Vm, parameters: &[&str], args: &[JValue]) -> R {
    let c = composer(vm)?;
    let surround = get(vm, c, "parent");
    let view = get(vm, c, "view");
    let title = opaque(vm, "Ljava/lang/Object;")?;
    set(vm, c, "parent", title);
    let rendered = content(vm, parameters, args);
    set(vm, c, "parent", surround);
    rendered?;
    if let Some(label) = semantics::first_label(vm, title, 0) {
        set(vm, view, "screenTitle", get(vm, label, "text"));
    }
    Ok(JValue::Null)
}

fn lazy_column(vm: &mut Vm, parameters: &[&str], args: &[JValue]) -> R {
    let index = parameters
        .iter()
        .position(|p| *p == "Lkotlin/jvm/functions/Function1;")
        .ok_or_else(|| failure(vm, "missing list content"))?;
    let scope = opaque(vm, LAZY_SCOPE)?;
    callback(vm, args[index], vec![scope])
}

fn item(vm: &mut Vm, args: &[JValue]) -> R {
    let scope = opaque(vm, ITEM_SCOPE)?;
    let composer = composer(vm)?;
    let changed = boxed_int(vm, 1)?;
    callback(vm, args[3], vec![scope, composer, changed])
}

fn items(vm: &mut Vm, args: &[JValue]) -> R {
    let count = args[1].as_int();
    if !(0..=512).contains(&count) {
        return Err(failure(vm, "settings item limit"));
    }
    let scope = opaque(vm, ITEM_SCOPE)?;
    let composer = composer(vm)?;
    let changed = boxed_int(vm, 1)?;
    for index in 0..count {
        let index = boxed_int(vm, index)?;
        callback(vm, args[4], vec![scope, index, composer, changed])?;
    }
    Ok(JValue::Null)
}

fn flow_row(vm: &mut Vm, parameters: &[&str], args: &[JValue]) -> R {
    let index = parameters
        .iter()
        .position(|p| *p == "Lkotlin/jvm/functions/Function3;")
        .ok_or_else(|| failure(vm, "missing row content"))?;
    let scope = opaque(vm, "Landroidx/compose/foundation/layout/FlowRowScope;")?;
    let composer = composer(vm)?;
    let changed = boxed_int(vm, 1)?;
    callback(vm, args[index], vec![scope, composer, changed])
}

fn dialog(vm: &mut Vm, dismiss: JValue, properties: JValue, content: &[JValue]) -> R {
    let composer = composer(vm)?;
    let view = get(vm, composer, "view");
    let parent = get(vm, composer, "parent");
    let previous = get(vm, view, "composeDialog");
    let dialog = node_value(vm, "Landroid/view/View;")?;
    string(vm, dialog, "kind", "group");
    set(vm, dialog, "composeView", view);
    set(
        vm,
        dialog,
        "previous",
        if get(vm, properties, "getDismissOnBackPress") == JValue::Int(0) {
            JValue::Null
        } else if previous.is_null_ref() {
            view
        } else {
            previous
        },
    );
    set(vm, dialog, "composeCallback", JValue::Int(1));
    set(vm, dialog, "properties", properties);
    set(vm, dialog, "onDismiss", dismiss);
    set(vm, view, "composeDialog", dialog);
    set(vm, composer, "parent", dialog);
    let result = content
        .iter()
        .try_fold(JValue::Null, |_, &slot| compose_callback(vm, slot));
    if result.is_err() {
        set(vm, view, "composeDialog", previous);
    }
    set(vm, composer, "parent", parent);
    result
}
