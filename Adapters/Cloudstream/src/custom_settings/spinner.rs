//! Render an Android Spinner with the settings tree's existing single-choice controls.
use super::*;
use dexvm::vm::object::ArrayData;

const SPINNER: &str = "Landroid/widget/Spinner;";
const ABS_SPINNER: &str = "Landroid/widget/AbsSpinner;";
const ADAPTER_VIEW: &str = "Landroid/widget/AdapterView;";
const ARRAY_ADAPTER: &str = "Landroid/widget/ArrayAdapter;";
const VIEW_ARGS: &str = "(ILandroid/view/View;Landroid/view/ViewGroup;)Landroid/view/View;";

fn init(vm: &mut Vm, args: &[JValue]) -> R {
    retain(vm, args[0])?;
    set(vm, args[0], "context", args[1]);
    Ok(JValue::Null)
}

fn array_adapter_init(vm: &mut Vm, args: &[JValue]) -> R {
    set(vm, args[0], "items", args[3]);
    Ok(JValue::Null)
}

fn adapter_items(vm: &Vm, adapter: JValue) -> &[JValue] {
    match get(vm, adapter, "items") {
        JValue::Obj(id) => match &vm.arena.objects[id as usize].native {
            Some(Native::List(items) | Native::Array(ArrayData::Obj(items))) => items,
            _ => &[],
        },
        _ => &[],
    }
}

fn adapter_count(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(adapter_items(vm, args[0]).len() as i32))
}

fn adapter_item(vm: &mut Vm, args: &[JValue]) -> R {
    adapter_items(vm, args[0])
        .get(args[1].as_int() as usize)
        .copied()
        .ok_or_else(|| NatErr::Throw(vm.err_ioobe(args[1].as_int())))
}

fn item_text(vm: &mut Vm, item: JValue) -> R {
    if item.is_null_ref() {
        return Ok(vm.alloc_string("null"));
    }
    invoke(vm, item, "toString", "()Ljava/lang/String;", vec![])
}

fn adapter_view(vm: &mut Vm, args: &[JValue]) -> R {
    let item = adapter_item(vm, args)?;
    let label = item_text(vm, item)?;
    let view = if args[2].is_null_ref() {
        allocate(vm, "Landroid/widget/TextView;")?
    } else {
        args[2]
    };
    set(vm, view, "text", label);
    Ok(view)
}

fn adapter_clear(vm: &mut Vm, args: &[JValue]) -> R {
    update_items(vm, args[0], Vec::new())
}

fn adapter_add_all(vm: &mut Vm, args: &[JValue]) -> R {
    let mut items = adapter_items(vm, args[0]).to_vec();
    items.extend(list(vm, args[1]));
    update_items(vm, args[0], items)
}

fn update_items(vm: &mut Vm, adapter: JValue, items: Vec<JValue>) -> R {
    let data = get(vm, adapter, "items");
    if let JValue::Obj(id) = data {
        if let Some(Native::List(current)) = &mut vm.arena.objects[id as usize].native {
            *current = items;
            return Ok(JValue::Null);
        }
    }
    Err(NatErr::Throw(vm.err_uoe("fixed-size adapter data")))
}

fn adapter(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(get(vm, args[0], "spinnerAdapter"))
}

fn set_adapter(vm: &mut Vm, args: &[JValue]) -> R {
    set(vm, args[0], "spinnerAdapter", args[1]);
    set(vm, args[0], "selection", JValue::Int(0));
    string(vm, args[0], "kind", "button");
    Ok(JValue::Null)
}

fn set_selection(vm: &mut Vm, args: &[JValue]) -> R {
    set(vm, args[0], "selection", args[1]);
    Ok(JValue::Null)
}

fn count(vm: &mut Vm, adapter: JValue) -> Result<i32, NatErr> {
    Ok(invoke(vm, adapter, "getCount", "()I", vec![])?.as_int())
}

fn position(vm: &mut Vm, args: &[JValue]) -> R {
    let adapter = get(vm, args[0], "spinnerAdapter");
    let requested = get(vm, args[0], "selection").as_int();
    Ok(JValue::Int(
        if (0..count(vm, adapter)?).contains(&requested) {
            requested
        } else {
            -1
        },
    ))
}

fn item(vm: &mut Vm, adapter: JValue, index: JValue) -> R {
    if index.as_int() < 0 {
        return Ok(JValue::Null);
    }
    invoke(vm, adapter, "getItem", "(I)Ljava/lang/Object;", vec![index])
}

fn selected_item(vm: &mut Vm, args: &[JValue]) -> R {
    let position = position(vm, args)?;
    let adapter = get(vm, args[0], "spinnerAdapter");
    item(vm, adapter, position)
}

fn item_id(vm: &mut Vm, adapter: JValue, position: JValue) -> R {
    if position.as_int() < 0 {
        return Ok(JValue::Long(i64::MIN));
    }
    invoke(vm, adapter, "getItemId", "(I)J", vec![position])
}

fn selected_id(vm: &mut Vm, args: &[JValue]) -> R {
    let index = position(vm, args)?;
    let adapter = get(vm, args[0], "spinnerAdapter");
    item_id(vm, adapter, index)
}

fn selected_view(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(get(vm, args[0], "selectedView"))
}

fn listener(vm: &mut Vm, args: &[JValue]) -> R {
    set(vm, args[0], "selectionListener", args[1]);
    Ok(JValue::Null)
}

fn prompt(vm: &mut Vm, args: &[JValue]) -> R {
    set(vm, args[0], "prompt", args[1]);
    Ok(JValue::Null)
}

pub(super) fn refresh(vm: &mut Vm, spinner: JValue) -> R {
    if !matches!(get(vm, spinner, "selection"), JValue::Int(_)) {
        return Ok(JValue::Null);
    }
    let adapter = get(vm, spinner, "spinnerAdapter");
    let position = position(vm, &[spinner])?;
    let item = item(vm, adapter, position)?;
    let last_position = get(vm, spinner, "displayedPosition");
    if last_position == position
        && get(vm, spinner, "displayedItem") == item
        && get(vm, spinner, "displayedAdapter") == adapter
    {
        return Ok(JValue::Null);
    }
    set(vm, spinner, "displayedPosition", position);
    set(vm, spinner, "displayedItem", item);
    set(vm, spinner, "displayedAdapter", adapter);
    let listener = get(vm, spinner, "selectionListener");
    if position.as_int() < 0 {
        set(vm, spinner, "selectedView", JValue::Null);
        let prompt = get(vm, spinner, "prompt");
        set(vm, spinner, "text", prompt);
        if matches!(last_position, JValue::Int(i) if i >= 0) {
            invoke(
                vm,
                listener,
                "onNothingSelected",
                "(Landroid/widget/AdapterView;)V",
                vec![spinner],
            )?;
        }
        return Ok(JValue::Null);
    }
    let view = invoke(
        vm,
        adapter,
        "getView",
        VIEW_ARGS,
        vec![position, JValue::Null, spinner],
    )?;
    set(vm, spinner, "selectedView", view);
    let mut label = get(vm, view, "text");
    if label.is_null_ref() {
        label = item_text(vm, item)?;
    }
    set(vm, spinner, "text", label);
    let id = item_id(vm, adapter, position)?;
    invoke(
        vm,
        listener,
        "onItemSelected",
        "(Landroid/widget/AdapterView;Landroid/view/View;IJ)V",
        vec![spinner, view, position, id],
    )
}

fn show_choices(vm: &mut Vm, spinner: JValue) -> R {
    let adapter = get(vm, spinner, "spinnerAdapter");
    let count = count(vm, adapter)?;
    if count <= 0 {
        return Ok(JValue::Int(0));
    }
    let dialog = new(vm, "Landroid/app/Dialog;")?;
    let prompt = get(vm, spinner, "prompt");
    set(vm, dialog, "text", prompt);
    let selected = position(vm, &[spinner])?;
    for index in 0..count {
        let index = JValue::Int(index);
        let button = new(vm, "Landroid/widget/Button;")?;
        string(vm, button, "kind", "choice");
        let view = invoke(
            vm,
            adapter,
            "getDropDownView",
            VIEW_ARGS,
            vec![index, JValue::Null, spinner],
        )?;
        let mut label = get(vm, view, "text");
        if label.is_null_ref() {
            let item = item(vm, adapter, index)?;
            label = item_text(vm, item)?;
        }
        set(vm, button, "text", label);
        set(
            vm,
            button,
            "checked",
            JValue::Int(i32::from(index == selected)),
        );
        set(vm, button, "spinnerOwner", spinner);
        set(vm, button, "spinnerDialog", dialog);
        set(vm, button, "spinnerPosition", index);
        add(vm, dialog, button)?;
    }
    screen(vm, dialog)?;
    Ok(JValue::Int(1))
}

fn choose(vm: &mut Vm, spinner: JValue, option: JValue) -> R {
    let dialog = get(vm, option, "spinnerDialog");
    let index = get(vm, option, "spinnerPosition");
    let adapter = get(vm, spinner, "spinnerAdapter");
    if !(0..count(vm, adapter)?).contains(&index.as_int()) {
        return Err(failure(vm, "settings options changed"));
    }
    dialogs::dismiss(vm, &[dialog])?;
    set_selection(vm, &[spinner, index])?;
    refresh(vm, spinner)?;
    Ok(JValue::Int(1))
}

pub(super) fn click(vm: &mut Vm, control: JValue) -> Option<R> {
    let spinner = get(vm, control, "spinnerOwner");
    if !spinner.is_null_ref() {
        return Some(choose(vm, spinner, control));
    }
    if matches!(get(vm, control, "selection"), JValue::Int(_)) {
        return Some(show_choices(vm, control));
    }
    None
}

pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    for signature in [
        "(Landroid/content/Context;)V",
        "(Landroid/content/Context;I)V",
        "(Landroid/content/Context;Landroid/util/AttributeSet;)V",
    ] {
        register(vm, SPINNER, "<init>", signature, true, init)?;
    }
    for signature in [
        "(Landroid/content/Context;I[Ljava/lang/Object;)V",
        "(Landroid/content/Context;ILjava/util/List;)V",
    ] {
        register(
            vm,
            ARRAY_ADAPTER,
            "<init>",
            signature,
            true,
            array_adapter_init,
        )?;
    }
    type Method = fn(&mut Vm, &[JValue]) -> R;
    let methods: &[(&str, &str, &str, Method)] = &[
        (ARRAY_ADAPTER, "getCount", "()I", adapter_count),
        (
            ARRAY_ADAPTER,
            "getItem",
            "(I)Ljava/lang/Object;",
            adapter_item,
        ),
        (ARRAY_ADAPTER, "getItemId", "(I)J", |_, args| {
            Ok(JValue::Long(i64::from(args[1].as_int())))
        }),
        (ARRAY_ADAPTER, "getView", VIEW_ARGS, adapter_view),
        (ARRAY_ADAPTER, "getDropDownView", VIEW_ARGS, adapter_view),
        (ARRAY_ADAPTER, "setDropDownViewResource", "(I)V", |_, _| {
            Ok(JValue::Null)
        }),
        (ARRAY_ADAPTER, "clear", "()V", adapter_clear),
        (
            ARRAY_ADAPTER,
            "addAll",
            "(Ljava/util/Collection;)V",
            adapter_add_all,
        ),
        (
            ABS_SPINNER,
            "getAdapter",
            "()Landroid/widget/SpinnerAdapter;",
            adapter,
        ),
        (
            ABS_SPINNER,
            "setAdapter",
            "(Landroid/widget/SpinnerAdapter;)V",
            set_adapter,
        ),
        (ABS_SPINNER, "setSelection", "(I)V", set_selection),
        (ABS_SPINNER, "setSelection", "(IZ)V", set_selection),
        (
            ABS_SPINNER,
            "getSelectedView",
            "()Landroid/view/View;",
            selected_view,
        ),
        (ADAPTER_VIEW, "getSelectedItemPosition", "()I", position),
        (
            ADAPTER_VIEW,
            "getSelectedItem",
            "()Ljava/lang/Object;",
            selected_item,
        ),
        (ADAPTER_VIEW, "getSelectedItemId", "()J", selected_id),
        (
            ADAPTER_VIEW,
            "setOnItemSelectedListener",
            "(Landroid/widget/AdapterView$OnItemSelectedListener;)V",
            listener,
        ),
        (SPINNER, "setPrompt", "(Ljava/lang/CharSequence;)V", prompt),
    ];
    for &(class, name, signature, implementation) in methods {
        register(vm, class, name, signature, true, implementation)?;
    }
    Ok(())
}
