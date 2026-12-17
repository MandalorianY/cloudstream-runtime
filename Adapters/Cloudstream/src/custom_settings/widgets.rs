use super::*;
pub(super) fn init(vm: &mut Vm, a: &[JValue]) -> R {
    retain(vm, a[0])?;
    set(vm, a[0], "context", a[1]);
    let class = vm
        .class_desc_str(vm.arena.objects[a[0].as_obj() as usize].class)
        .to_string();
    let kind = if class.contains("EditText") {
        "text"
    } else if class.contains("RadioButton")
        || class.contains("CheckBox")
        || class.contains("Switch")
    {
        "toggle"
    } else {
        "group"
    };
    string(vm, a[0], "kind", kind);
    Ok(JValue::Null)
}
fn editable(vm: &mut Vm, a: &[JValue]) -> R {
    let old = get(vm, a[0], "editable");
    if !old.is_null_ref() {
        return Ok(old);
    }
    let content = text(vm, get(vm, a[0], "text"));
    let buffer = vm
        .alloc_native(
            "Landroid/text/SpannableStringBuilder;",
            Native::StyledText {
                text: content,
                spans: Vec::new(),
            },
        )
        .map_err(NatErr::Fatal)?;
    vm.instance_field_set(buffer.as_obj(), "editor", a[0]);
    set(vm, a[0], "editable", buffer);
    Ok(buffer)
}

fn commit_text(vm: &mut Vm, view: JValue, value: JValue) {
    let buffer = get(vm, view, "editable");
    if !buffer.is_null_ref() {
        let content = text(vm, value);
        if let Some(Native::StyledText { text, spans }) =
            &mut vm.arena.objects[buffer.as_obj() as usize].native
        {
            if *text != content {
                *text = content;
                spans.clear();
            }
        }
    }
    let len = text(vm, value).encode_utf16().count() as i32;
    for key in ["selectionStart", "selectionEnd"] {
        if let JValue::Int(position) = get(vm, view, key) {
            set(vm, view, key, JValue::Int(position.min(len)));
        }
    }
    set(vm, view, "text", value);
}

fn select_text(vm: &mut Vm, a: &[JValue]) -> R {
    let len = text(vm, get(vm, a[0], "text")).encode_utf16().count() as i32;
    let end = a.get(2).copied().unwrap_or(a[1]);
    if [a[1], end].iter().any(|v| !(0..=len).contains(&v.as_int())) {
        return Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/IndexOutOfBoundsException;",
            "invalid selection",
        )));
    }
    set(vm, a[0], "selectionStart", a[1]);
    set(vm, a[0], "selectionEnd", end);
    Ok(JValue::Null)
}

pub fn set_text(vm: &mut Vm, a: &[JValue]) -> R {
    let value = resources::resolve_text(vm, a[1]);
    let value = if value.is_null_ref() {
        vm.alloc_string("")
    } else if get(vm, a[0], "editable") == value {
        vm.alloc_string(&text(vm, value))
    } else {
        value
    };
    let watchers = list(vm, get(vm, a[0], "watchers"));
    if watchers.is_empty() {
        commit_text(vm, a[0], value);
        return Ok(JValue::Null);
    }
    let old = get_text(vm, a)?;
    let before = JValue::Int(text(vm, old).encode_utf16().count() as i32);
    let after = JValue::Int(text(vm, value).encode_utf16().count() as i32);
    for &w in &watchers {
        invoke(
            vm,
            w,
            "beforeTextChanged",
            "(Ljava/lang/CharSequence;III)V",
            vec![old, JValue::Int(0), before, after],
        )?;
    }
    commit_text(vm, a[0], value);
    for &w in &watchers {
        invoke(
            vm,
            w,
            "onTextChanged",
            "(Ljava/lang/CharSequence;III)V",
            vec![value, JValue::Int(0), before, after],
        )?;
    }
    let buffer = editable(vm, a)?;
    for w in watchers {
        invoke(
            vm,
            w,
            "afterTextChanged",
            "(Landroid/text/Editable;)V",
            vec![buffer],
        )?;
    }
    Ok(JValue::Null)
}
fn get_text(vm: &mut Vm, a: &[JValue]) -> R {
    let v = get(vm, a[0], "text");
    Ok(if v.is_null_ref() {
        vm.alloc_string("")
    } else {
        v
    })
}
fn max_dimension(vm: &Vm, view: JValue, key: &str) -> JValue {
    match get(vm, view, key) {
        JValue::Int(value) => JValue::Int(value),
        _ => JValue::Int(i32::MAX),
    }
}
fn click_set(vm: &mut Vm, a: &[JValue]) -> R {
    set(vm, a[0], "click", a[1]);
    Ok(JValue::Null)
}
fn checked_listener(vm: &mut Vm, a: &[JValue]) -> R {
    set(vm, a[0], "checkedListener", a[1]);
    Ok(JValue::Null)
}
pub fn checked(vm: &mut Vm, a: &[JValue]) -> R {
    if let Some(result) = controls::select_radio(vm, a[0], a[1]) {
        return result;
    }
    update_checked(vm, a)
}
pub(super) fn update_checked(vm: &mut Vm, a: &[JValue]) -> R {
    if get(vm, a[0], "multi") == JValue::Int(1) {
        return dialogs::multi_checked(vm, a);
    }
    let old = get(vm, a[0], "checked");
    set(vm, a[0], "checked", a[1]);
    state_animator::refresh(vm, a[0])?;
    if old != a[1] {
        invoke(
            vm,
            get(vm, a[0], "checkedListener"),
            "onCheckedChanged",
            "(Landroid/widget/CompoundButton;Z)V",
            vec![a[0], a[1]],
        )?;
    }
    Ok(JValue::Null)
}
fn is_checked(vm: &mut Vm, a: &[JValue]) -> R {
    Ok(JValue::Int(i32::from(
        get(vm, a[0], "checked") == JValue::Int(1),
    )))
}
pub fn click(vm: &mut Vm, a: &[JValue]) -> R {
    if let Some(result) = spinner::click(vm, a[0]) {
        return result;
    }
    let callback = get(vm, a[0], "click");
    if !callback.is_null_ref() {
        invoke(
            vm,
            callback,
            "onClick",
            "(Landroid/view/View;)V",
            vec![a[0]],
        )?;
    } else if spinner::has_autocomplete_choices(vm, a[0]) {
        spinner::show_autocomplete(vm, a)?;
    } else if !get(vm, a[0], "dialog").is_null_ref() {
        dialogs::button_click(vm, a[0])?;
    }
    Ok(JValue::Int(1))
}
fn set_direction(vm: &mut Vm, a: &[JValue]) -> R {
    set(vm, a[0], "direction", JValue::Int(a[1].as_int() & 3));
    Ok(JValue::Null)
}

fn direction(vm: &mut Vm, a: &[JValue]) -> R {
    let mut view = a[0];
    for _ in 0..256 {
        match get(vm, view, "direction") {
            JValue::Int(value @ 0..=1) => return Ok(JValue::Int(value)),
            JValue::Int(3) => break,
            _ => {
                view = get(vm, view, "viewParent");
                if view.is_null_ref() {
                    break;
                }
            }
        }
    }
    Ok(JValue::Int(dexvm::vm::browser::locale_rtl(vm)?.into()))
}

fn add_indexed(vm: &mut Vm, a: &[JValue]) -> R {
    let mut children = list(vm, get(vm, a[0], "children"));
    let index = usize::try_from(a[2].as_int()).unwrap_or(children.len());
    if index > children.len()
        || children.len() >= 512
        || children.contains(&a[1])
        || a[0] == a[1]
        || a[1].is_null_ref()
    {
        return Err(NatErr::Throw(vm.err_iae("invalid child or index")));
    }
    children.insert(index, a[1]);
    let value = array(vm, children)?;
    set(vm, a[0], "children", value);
    set(vm, a[1], "viewParent", a[0]);
    controls::attach_radio(vm, a[0], a[1])
}

fn add_view(vm: &mut Vm, a: &[JValue]) -> R {
    add(vm, a[0], a[1])
}
fn clear(vm: &mut Vm, a: &[JValue]) -> R {
    controls::detach_radios(vm, a[0], &list(vm, get(vm, a[0], "children")));
    set(vm, a[0], "children", JValue::Null);
    Ok(JValue::Null)
}
fn child_count(vm: &mut Vm, a: &[JValue]) -> R {
    Ok(JValue::Int(list(vm, get(vm, a[0], "children")).len() as i32))
}
fn child_at(vm: &mut Vm, a: &[JValue]) -> R {
    Ok(list(vm, get(vm, a[0], "children"))
        .get(a[1].as_int() as usize)
        .copied()
        .unwrap_or(JValue::Null))
}
fn remove_children(vm: &mut Vm, a: &[JValue]) -> R {
    let mut children = list(vm, get(vm, a[0], "children"));
    let start = a[1].as_int() as usize;
    let count = a[2].as_int() as usize;
    let Some(end) = start
        .checked_add(count)
        .filter(|end| *end <= children.len())
    else {
        return Err(NatErr::Throw(vm.err_iae("invalid child range")));
    };
    controls::detach_radios(vm, a[0], &children[start..end]);
    children.drain(start..end);
    let value = array(vm, children)?;
    set(vm, a[0], "children", value);
    Ok(JValue::Null)
}
fn context(vm: &mut Vm, a: &[JValue]) -> R {
    let value = get(vm, a[0], "context");
    if value.is_null_ref() {
        activity(vm, a)
    } else {
        Ok(value)
    }
}
fn set_id(vm: &mut Vm, a: &[JValue]) -> R {
    set(vm, a[0], "viewId", a[1]);
    Ok(JValue::Null)
}
fn set_padding(vm: &mut Vm, a: &[JValue]) -> R {
    for (key, value) in ["paddingLeft", "paddingTop", "paddingRight", "paddingBottom"]
        .into_iter()
        .zip(&a[1..])
    {
        set(vm, a[0], key, *value);
    }
    Ok(JValue::Null)
}
fn get_id(vm: &mut Vm, a: &[JValue]) -> R {
    Ok(get(vm, a[0], "viewId"))
}
fn find_descendant(
    vm: &mut Vm,
    root: JValue,
    mut matches: impl FnMut(&mut Vm, JValue) -> Result<bool, NatErr>,
) -> R {
    let mut pending = vec![root];
    let mut seen = std::collections::HashSet::new();
    while let Some(view) = pending.pop() {
        if view.is_null_ref() || !seen.insert(view.as_obj()) {
            continue;
        }
        if seen.len() > 1024 {
            return Err(failure(vm, "view traversal limit exceeded"));
        }
        if matches(vm, view)? {
            return Ok(view);
        }
        let children = list(vm, get(vm, view, "children"));
        if pending.len() + children.len() > 1024 {
            return Err(failure(vm, "view traversal limit exceeded"));
        }
        pending.extend(children.into_iter().rev());
    }
    Ok(JValue::Null)
}

pub(super) fn find(vm: &mut Vm, a: &[JValue]) -> R {
    find_descendant(vm, a[0], |vm, view| Ok(get(vm, view, "viewId") == a[1]))
}

fn find_tag(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].is_null_ref() {
        return Ok(JValue::Null);
    }
    find_descendant(vm, a[0], |vm, view| {
        let tag = get(vm, view, "tag");
        Ok(invoke(vm, a[1], "equals", "(Ljava/lang/Object;)Z", vec![tag])?.as_int() != 0)
    })
}

fn child_index(vm: &mut Vm, a: &[JValue]) -> R {
    let children = list(vm, get(vm, a[0], "children"));
    Ok(JValue::Int(
        children
            .iter()
            .position(|v| *v == a[1])
            .map_or(-1, |i| i as i32),
    ))
}

fn remove_at(vm: &mut Vm, a: &[JValue]) -> R {
    let index = a[1].as_int();
    if index < 0 || index >= child_count(vm, a)?.as_int() {
        return Err(NatErr::Throw(vm.err_ioobe(index)));
    }
    remove_children(vm, &[a[0], a[1], JValue::Int(1)])
}

pub(super) fn generated_id(vm: &mut Vm, _: &[JValue]) -> R {
    let host = activity(vm, &[])?;
    let id = get(vm, host, "nextViewId").as_int().max(0x100000) + 1;
    set(vm, host, "nextViewId", JValue::Int(id));
    Ok(JValue::Int(id))
}
fn enabled(vm: &mut Vm, a: &[JValue]) -> R {
    set(vm, a[0], "enabled", a[1]);
    state_animator::refresh(vm, a[0])
}
fn is_enabled(vm: &mut Vm, a: &[JValue]) -> R {
    Ok(JValue::Int(i32::from(
        get(vm, a[0], "enabled") != JValue::Int(0),
    )))
}
fn error(vm: &mut Vm, a: &[JValue]) -> R {
    set(vm, a[0], "error", a[1]);
    Ok(JValue::Null)
}
fn params(vm: &mut Vm, a: &[JValue]) -> R {
    set(vm, a[0], "params", a[1]);
    Ok(JValue::Null)
}
fn init_layout_params(vm: &mut Vm, a: &[JValue]) -> R {
    let object = a[0].as_obj();
    vm.instance_field_set(object, "width", a[1]);
    vm.instance_field_set(object, "height", a[2]);
    match a.get(3) {
        Some(value @ JValue::Float(_)) => vm.instance_field_set(object, "weight", *value),
        Some(value @ JValue::Int(_)) => vm.instance_field_set(object, "gravity", *value),
        _ => false,
    };
    Ok(JValue::Null)
}
fn relative_rule(vm: &mut Vm, a: &[JValue]) -> R {
    let verb = a[1].as_int();
    if !(0..=21).contains(&verb) {
        return Err(failure(vm, "invalid relative layout rule"));
    }
    set(
        vm,
        a[0],
        &format!("rule:{verb}"),
        a.get(2).copied().unwrap_or(JValue::Int(-1)),
    );
    Ok(JValue::Null)
}

fn set_margins(vm: &mut Vm, a: &[JValue]) -> R {
    for (field, value) in ["leftMargin", "topMargin", "rightMargin", "bottomMargin"]
        .into_iter()
        .zip(&a[1..])
    {
        vm.instance_field_set(a[0].as_obj(), field, *value);
    }
    Ok(JValue::Null)
}
fn get_params(vm: &mut Vm, a: &[JValue]) -> R {
    let value = get(vm, a[0], "params");
    if value.is_null_ref() {
        let value = allocate(vm, "Landroid/widget/LinearLayout$LayoutParams;")?;
        set(vm, a[0], "params", value);
        Ok(value)
    } else {
        Ok(value)
    }
}
fn focused(_: &mut Vm, _: &[JValue]) -> R {
    Ok(JValue::Int(1))
}
fn color(vm: &mut Vm, a: &[JValue]) -> R {
    let hex = text(vm, a[0]);
    Ok(JValue::Int(
        u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0) as i32,
    ))
}
fn orientation(vm: &mut Vm, a: &[JValue]) -> R {
    set(vm, a[0], "orientation", a[1]);
    Ok(JValue::Null)
}
fn visibility(vm: &mut Vm, a: &[JValue]) -> R {
    set(vm, a[0], "visibility", a[1]);
    Ok(JValue::Null)
}
fn hint(vm: &mut Vm, a: &[JValue]) -> R {
    set(vm, a[0], "hint", a[1]);
    Ok(JValue::Null)
}
fn noop(_: &mut Vm, _: &[JValue]) -> R {
    Ok(JValue::Null)
}
fn post(vm: &mut Vm, a: &[JValue]) -> R {
    invoke(vm, a[1], "run", "()V", vec![])?;
    Ok(JValue::Int(1))
}
fn view_dimension(vm: &Vm, view: JValue, field: &str) -> R {
    // Relative layout params have no pixel extent in the semantic renderer.
    let size = match get(vm, view, "params") {
        JValue::Obj(id) => vm.instance_field(id, field).map_or(0, |value| value.as_int().max(0)),
        _ => 0,
    };
    Ok(JValue::Int(size))
}

fn scroll_to(vm: &mut Vm, a: &[JValue]) -> R {
    let old_x = JValue::Int(get(vm, a[0], "scrollX").as_int());
    let old_y = JValue::Int(get(vm, a[0], "scrollY").as_int());
    if [old_x, old_y] != [a[1], a[2]] {
        set(vm, a[0], "scrollX", a[1]);
        set(vm, a[0], "scrollY", a[2]);
        invoke(
            vm,
            get(vm, a[0], "scrollChange"),
            "onScrollChange",
            "(Landroid/view/View;IIII)V",
            vec![a[0], a[1], a[2], old_x, old_y],
        )?;
    }
    Ok(JValue::Null)
}

const PASSWORD_METHOD: &str = "Landroid/text/method/PasswordTransformationMethod;";

fn refresh_text_input_kind(vm: &mut Vm, view: JValue) -> R {
    let input = get(vm, view, "inputType").as_int();
    let method = get(vm, view, "transformationMethod");
    let masks = vm.object_class(method)
        .is_some_and(|class| vm.str_of(vm.classes[class as usize].descriptor) == PASSWORD_METHOD);
    // A guest can toggle Android's visibility; the host never republishes
    // an existing credential through a plain text control.
    let hidden = masks || matches!(input & 0xFFF, 0x81 | 0x91 | 0xE1 | 0x12);
    if hidden {
        set(vm, view, "credentialInput", JValue::Int(1));
    }
    if get(vm, view, "credentialInput").truthy() {
        string(vm, view, "kind", "password");
        spinner::dismiss_autocomplete(vm, view)?;
    } else {
        string(vm, view, "kind", "text");
    }
    Ok(JValue::Null)
}

pub fn install(vm: &mut Vm) -> Result<(), String> {
    let transformation = vm.define_host_class("Landroid/text/method/TransformationMethod;")
        .map_err(|error| error.to_string())?;
    let password = vm.define_host_class(PASSWORD_METHOD).map_err(|error| error.to_string())?;
    if !vm.classes[password as usize].interfaces.contains(&transformation) {
        vm.classes[password as usize].interfaces.push(transformation);
    }
    register(vm, PASSWORD_METHOD, "getInstance", "()Landroid/text/method/PasswordTransformationMethod;", false, |vm, _| {
        let id = vm.ensure_class_by_desc(PASSWORD_METHOD).map_err(NatErr::Fatal)?;
        if let Some(value) = vm.classes[id as usize].statics.first() {
            return Ok(*value);
        }
        let value = allocate(vm, PASSWORD_METHOD)?;
        vm.classes[id as usize].statics.push(value);
        Ok(value)
    })?;
    for listener in [
        "Landroid/view/View$OnLongClickListener;",
        "Landroid/view/View$OnLayoutChangeListener;",
        "Landroid/view/View$OnScrollChangeListener;",
        "Landroid/view/View$OnApplyWindowInsetsListener;",
    ] {
        vm.define_host_class(listener)
            .map_err(|error| error.to_string())?;
    }
    vm.define_host_class("Lcom/google/android/material/materialswitch/MaterialSwitch;")
        .map_err(|e| e.to_string())?;
    vm.define_host_class("Landroidx/appcompat/widget/SwitchCompat;")
        .map_err(|e| e.to_string())?;
    for class in [
        "Lcom/google/android/material/button/MaterialButton;",
        "Landroid/widget/Space;",
        "Landroid/widget/Switch;",
        "Landroid/text/TextWatcher;",
        "Landroid/graphics/drawable/RippleDrawable;",
        "Landroid/graphics/drawable/StateListDrawable;",
        "Landroidx/core/content/res/ResourcesCompat;",
        "Landroidx/fragment/app/FragmentTransaction;",
    ] {
        vm.define_host_class(class).map_err(|e| e.to_string())?;
    }
    for (class, parent) in [
        (
            "Lcom/google/android/material/button/MaterialButton;",
            "Landroid/widget/Button;",
        ),
        ("Landroid/widget/Space;", "Landroid/view/View;"),
        (
            "Lcom/google/android/material/materialswitch/MaterialSwitch;",
            "Landroidx/appcompat/widget/SwitchCompat;",
        ),
        (
            "Landroidx/appcompat/widget/SwitchCompat;",
            "Landroid/widget/CompoundButton;",
        ),
        ("Landroid/widget/Switch;", "Landroid/widget/CompoundButton;"),
        (
            "Landroid/graphics/drawable/RippleDrawable;",
            "Landroid/graphics/drawable/LayerDrawable;",
        ),
        (
            "Landroid/graphics/drawable/StateListDrawable;",
            "Landroid/graphics/drawable/Drawable;",
        ),
        (
            "Landroid/widget/CompoundButton;",
            "Landroid/widget/TextView;",
        ),
        (
            "Landroid/widget/CheckBox;",
            "Landroid/widget/CompoundButton;",
        ),
        ("Landroid/widget/EditText;", "Landroid/widget/TextView;"),
        (
            "Landroid/graphics/drawable/LayerDrawable;",
            "Landroid/graphics/drawable/Drawable;",
        ),
        (
            "Landroid/graphics/drawable/ColorDrawable;",
            "Landroid/graphics/drawable/Drawable;",
        ),
    ] {
        let p = vm.ensure_class_by_desc(parent).map_err(|e| e.to_string())?;
        let c = vm.ensure_class_by_desc(class).map_err(|e| e.to_string())?;
        vm.classes[c as usize].superclass = Some(p);
    }
    for class in [
        "Landroid/view/View;",
        "Landroid/view/ViewGroup;",
        "Landroid/widget/TextView;",
        "Landroid/widget/EditText;",
        "Landroid/widget/Button;",
        "Lcom/google/android/material/button/MaterialButton;",
        "Landroid/widget/CompoundButton;",
        "Landroid/widget/CheckBox;",
        "Landroid/widget/LinearLayout;",
        "Landroid/widget/FrameLayout;",
        "Landroid/widget/RelativeLayout;",
        "Landroidx/core/widget/NestedScrollView;",
        "Landroidx/fragment/app/FragmentContainerView;",
        "Landroid/widget/ScrollView;",
        "Landroid/widget/HorizontalScrollView;",
        "Lcom/google/android/material/materialswitch/MaterialSwitch;",
        "Landroidx/appcompat/widget/SwitchCompat;",
        "Landroid/widget/Space;",
        "Landroid/widget/Switch;",
        "Landroid/widget/ImageButton;",
        "Landroid/widget/RadioButton;",
        "Landroid/widget/RadioGroup;",
        "Landroid/widget/ImageView;",
    ] {
        register(
            vm,
            class,
            "<init>",
            "(Landroid/content/Context;)V",
            true,
            init,
        )?;
    }
    let view = "Landroid/view/View;";
    register_methods(vm, view, true, &[
        ("setId", "(I)V", set_id),
        ("getId", "()I", get_id),
        ("getContext", "()Landroid/content/Context;", context),
        (
            "findViewWithTag",
            "(Ljava/lang/Object;)Landroid/view/View;",
            find_tag,
        ),
        ("findViewById", "(I)Landroid/view/View;", find),
        (
            "setOnClickListener",
            "(Landroid/view/View$OnClickListener;)V",
            click_set,
        ),
        ("performClick", "()Z", click),
        (
            "setOnLongClickListener",
            "(Landroid/view/View$OnLongClickListener;)V",
            |vm, a| {
                set(vm, a[0], "longClick", a[1]);
                if !a[1].is_null_ref() {
                    set(vm, a[0], "longClickable", JValue::Int(1));
                }
                Ok(JValue::Null)
            },
        ),
        ("performLongClick", "()Z", |vm, a| {
            let handler = get(vm, a[0], "longClick");
            if handler.is_null_ref() {
                return Ok(JValue::Int(0));
            }
            invoke(
                vm,
                handler,
                "onLongClick",
                "(Landroid/view/View;)Z",
                vec![a[0]],
            )
        }),
        ("setPressed", "(Z)V", |vm, a| {
            set(vm, a[0], "pressed", a[1]);
            Ok(JValue::Null)
        }),
        ("isPressed", "()Z", |vm, a| {
            Ok(JValue::Int(get(vm, a[0], "pressed").as_int()))
        }),
        ("setEnabled", "(Z)V", enabled),
        ("isEnabled", "()Z", is_enabled),
        (
            "setLayoutParams",
            "(Landroid/view/ViewGroup$LayoutParams;)V",
            params,
        ),
        (
            "getLayoutParams",
            "()Landroid/view/ViewGroup$LayoutParams;",
            get_params,
        ),
        ("post", "(Ljava/lang/Runnable;)Z", post),
        ("setPadding", "(IIII)V", set_padding),
        ("getPaddingLeft", "()I", |vm, a| {
            Ok(JValue::Int(get(vm, a[0], "paddingLeft").as_int()))
        }),
        ("getPaddingTop", "()I", |vm, a| {
            Ok(JValue::Int(get(vm, a[0], "paddingTop").as_int()))
        }),
        ("getPaddingRight", "()I", |vm, a| {
            Ok(JValue::Int(get(vm, a[0], "paddingRight").as_int()))
        }),
        ("getPaddingBottom", "()I", |vm, a| {
            Ok(JValue::Int(get(vm, a[0], "paddingBottom").as_int()))
        }),
    ])?;
    macro_rules! focus_id {
        ($setter:literal, $getter:literal, $key:literal) => {
            register_methods(vm, view, true, &[
                ($setter, "(I)V", |vm, a| {
                    set(vm, a[0], $key, a[1]);
                    Ok(JValue::Null)
                }),
                ($getter, "()I", |vm, a| {
                    Ok(match get(vm, a[0], $key) {
                        JValue::Null => JValue::Int(-1),
                        value => value,
                    })
                }),
            ])?;
        };
    }
    focus_id!("setNextFocusForwardId", "getNextFocusForwardId", "nextForward");
    focus_id!("setNextFocusUpId", "getNextFocusUpId", "nextUp");
    focus_id!("setNextFocusDownId", "getNextFocusDownId", "nextDown");
    focus_id!("setNextFocusLeftId", "getNextFocusLeftId", "nextLeft");
    focus_id!("setNextFocusRightId", "getNextFocusRightId", "nextRight");
    register_methods(vm, view, true, &[
        ("setLongClickable", "(Z)V", |vm, a| {
            set(vm, a[0], "longClickable", a[1]);
            Ok(JValue::Null)
        }),
        ("isLongClickable", "()Z", |vm, a| {
            Ok(JValue::Int(get(vm, a[0], "longClickable").as_int()))
        }),
        ("setSaveEnabled", "(Z)V", |vm, a| {
            set(vm, a[0], "saveEnabled", a[1]);
            Ok(JValue::Null)
        }),
        ("isSaveEnabled", "()Z", |vm, a| {
            Ok(JValue::Int(i32::from(
                get(vm, a[0], "saveEnabled") != JValue::Int(0),
            )))
        }),
        ("setFocusable", "(Z)V", noop),
        // The native renderer owns focus. Projected Android views have no input focus.
        ("hasFocus", "()Z", |_, _| Ok(JValue::Int(0))),
        // Layout is deferred to the host. A view has zero measured size until measure().
        ("getWidth", "()I", |vm, a| view_dimension(vm, a[0], "width")),
        ("getHeight", "()I", |vm, a| view_dimension(vm, a[0], "height")),
        ("getMeasuredWidth", "()I", |vm, a| {
            Ok(JValue::Int(get(vm, a[0], "measuredWidth").as_int()))
        }),
        ("getMeasuredHeight", "()I", |vm, a| {
            Ok(JValue::Int(get(vm, a[0], "measuredHeight").as_int()))
        }),
        ("measure", "(II)V", |vm, a| {
            for (spec, key, min) in [
                (a[1], "measuredWidth", "minimumWidth"),
                (a[2], "measuredHeight", "minimumHeight"),
            ] {
                let mode = (spec.as_int() as u32) >> 30;
                let bound = spec.as_int() & 0x3fffffff;
                let max = if key == "measuredWidth" {
                    "maximumWidth"
                } else {
                    "maximumHeight"
                };
                let desired = get(vm, a[0], min)
                    .as_int()
                    .min(max_dimension(vm, a[0], max).as_int())
                    .max(0);
                let size = match mode {
                    1 => bound,
                    2 => desired.min(bound),
                    _ => desired,
                };
                set(vm, a[0], key, JValue::Int(size));
            }
            Ok(JValue::Null)
        }),
        ("setMinimumHeight", "(I)V", |vm, a| {
            set(vm, a[0], "minimumHeight", a[1]);
            Ok(JValue::Null)
        }),
        ("setMinimumWidth", "(I)V", |vm, a| {
            set(vm, a[0], "minimumWidth", a[1]);
            Ok(JValue::Null)
        }),
        (
            "setForeground",
            "(Landroid/graphics/drawable/Drawable;)V",
            |vm, a| {
                set(vm, a[0], "foreground", a[1]);
                Ok(JValue::Null)
            },
        ),
        (
            "getForeground",
            "()Landroid/graphics/drawable/Drawable;",
            |vm, a| Ok(get(vm, a[0], "foreground")),
        ),
        ("setWillNotDraw", "(Z)V", |vm, a| {
            set(vm, a[0], "willNotDraw", a[1]);
            Ok(JValue::Null)
        }),
        ("willNotDraw", "()Z", |vm, a| {
            Ok(JValue::Int(i32::from(get(vm, a[0], "willNotDraw").truthy())))
        }),
        ("setBackgroundTintList", "(Landroid/content/res/ColorStateList;)V", |vm, a| {
            set(vm, a[0], "backgroundTint", a[1]);
            Ok(JValue::Null)
        }),
        ("getBackgroundTintList", "()Landroid/content/res/ColorStateList;", |vm, a| {
            Ok(get(vm, a[0], "backgroundTint"))
        }),
        ("setClickable", "(Z)V", noop),
        ("getVisibility", "()I", |vm, a| {
            Ok(JValue::Int(get(vm, a[0], "visibility").as_int()))
        }),
        ("isInTouchMode", "()Z", |vm, _| {
            Ok(JValue::Int(i32::from(vm.device.touchscreen)))
        }),
        ("setElevation", "(F)V", noop),
        ("setClipToOutline", "(Z)V", noop),
        (
            "setOutlineProvider",
            "(Landroid/view/ViewOutlineProvider;)V",
            noop,
        ),
        ("setVerticalScrollBarEnabled", "(Z)V", noop),
        ("setHorizontalScrollBarEnabled", "(Z)V", noop),
        ("setContentDescription", "(Ljava/lang/CharSequence;)V", noop),
        ("setTag", "(Ljava/lang/Object;)V", |vm, a| {
            set(vm, a[0], "tag", a[1]);
            Ok(JValue::Null)
        }),
        ("getTag", "()Ljava/lang/Object;", |vm, a| {
            Ok(get(vm, a[0], "tag"))
        }),
        (
            "setOnTouchListener",
            "(Landroid/view/View$OnTouchListener;)V",
            noop,
        ),
        (
            "addOnAttachStateChangeListener",
            "(Landroid/view/View$OnAttachStateChangeListener;)V",
            noop,
        ),
        (
            "removeOnAttachStateChangeListener",
            "(Landroid/view/View$OnAttachStateChangeListener;)V",
            noop,
        ),
        // Layout is owned by the renderer. The guest has no Android pixel bounds.
        (
            "addOnLayoutChangeListener",
            "(Landroid/view/View$OnLayoutChangeListener;)V",
            noop,
        ),
        (
            "removeOnLayoutChangeListener",
            "(Landroid/view/View$OnLayoutChangeListener;)V",
            noop,
        ),
        (
            "setOnApplyWindowInsetsListener",
            "(Landroid/view/View$OnApplyWindowInsetsListener;)V",
            noop,
        ),
        ("invalidate", "()V", noop),
        ("setFocusableInTouchMode", "(Z)V", noop),
        ("setBackgroundColor", "(I)V", |vm, a| {
            let drawable = allocate(vm, "Landroid/graphics/drawable/ColorDrawable;")?;
            set(vm, drawable, "color", a[1]);
            set(vm, a[0], "background", drawable);
            Ok(JValue::Null)
        }),
        (
            "setBackground",
            "(Landroid/graphics/drawable/Drawable;)V",
            |vm, a| {
                set(vm, a[0], "background", a[1]);
                Ok(JValue::Null)
            },
        ),
        (
            "getBackground",
            "()Landroid/graphics/drawable/Drawable;",
            |vm, a| Ok(get(vm, a[0], "background")),
        ),
        ("setHorizontalFadingEdgeEnabled", "(Z)V", |vm, a| {
            set(vm, a[0], "horizontalFade", a[1]);
            Ok(JValue::Null)
        }),
        ("isHorizontalFadingEdgeEnabled", "()Z", |vm, a| {
            Ok(JValue::Int(get(vm, a[0], "horizontalFade").as_int()))
        }),
        ("setVerticalFadingEdgeEnabled", "(Z)V", |vm, a| {
            set(vm, a[0], "verticalFade", a[1]);
            Ok(JValue::Null)
        }),
        ("isVerticalFadingEdgeEnabled", "()Z", |vm, a| {
            Ok(JValue::Int(get(vm, a[0], "verticalFade").as_int()))
        }),
        ("scrollTo", "(II)V", scroll_to),
        ("setOnScrollChangeListener", "(Landroid/view/View$OnScrollChangeListener;)V", |vm, a| {
            set(vm, a[0], "scrollChange", a[1]);
            Ok(JValue::Null)
        }),
        ("getScrollX", "()I", |vm, a| {
            Ok(JValue::Int(get(vm, a[0], "scrollX").as_int()))
        }),
        ("getScrollY", "()I", |vm, a| {
            Ok(JValue::Int(get(vm, a[0], "scrollY").as_int()))
        }),
        (
            "setOnFocusChangeListener",
            "(Landroid/view/View$OnFocusChangeListener;)V",
            noop,
        ),
        ("setVisibility", "(I)V", visibility),
    ])?;
    register(
        vm,
        "Landroid/view/View;",
        "generateViewId",
        "()I",
        false,
        generated_id,
    )?;
    for (name, sig, f) in [
        (
            "setText",
            "(Ljava/lang/CharSequence;)V",
            set_text as fn(&mut Vm, &[JValue]) -> R,
        ),
        ("setText", "(I)V", set_text),
        ("setCompoundDrawablesWithIntrinsicBounds", "(Landroid/graphics/drawable/Drawable;Landroid/graphics/drawable/Drawable;Landroid/graphics/drawable/Drawable;Landroid/graphics/drawable/Drawable;)V", |vm,a| {
            for (position,value) in ["leftDrawable","topDrawable","rightDrawable","bottomDrawable"].iter().zip(&a[1..]) {
                set(vm,a[0],position,*value);
            }
            Ok(JValue::Null)
        }),
        ("setCompoundDrawablePadding", "(I)V", |vm,a| {set(vm,a[0],"drawablePadding",a[1]);Ok(JValue::Null)}),
        ("getCompoundDrawablePadding", "()I", |vm,a| Ok(JValue::Int(get(vm,a[0],"drawablePadding").as_int()))),
        ("getText", "()Ljava/lang/CharSequence;", get_text),
        ("setTextIsSelectable", "(Z)V", |vm, a| {
            set(vm, a[0], "textSelectable", a[1]);
            Ok(JValue::Null)
        }),
        ("isTextSelectable", "()Z", |vm, a| {
            Ok(JValue::Int(i32::from(get(vm, a[0], "textSelectable").truthy())))
        }),
        ("setTextColor", "(I)V", |vm, a| { set(vm, a[0], "textColor", a[1]); Ok(JValue::Null) }),
        ("getCurrentTextColor", "()I", |vm, a| Ok(JValue::Int(get(vm, a[0], "textColor").as_int()))),
        ("setGravity", "(I)V", noop),
        ("setIncludeFontPadding", "(Z)V", noop),
        ("setMaxLines", "(I)V", noop),
        ("setMinWidth", "(I)V", |vm,a| {set(vm,a[0],"minimumWidth",a[1]); Ok(JValue::Null)}),
        ("setMinHeight", "(I)V", |vm,a| {set(vm,a[0],"minimumHeight",a[1]); Ok(JValue::Null)}),
        ("setMaxWidth", "(I)V", |vm,a| {set(vm,a[0],"maximumWidth",a[1]); Ok(JValue::Null)}),
        ("setMaxHeight", "(I)V", |vm,a| {set(vm,a[0],"maximumHeight",a[1]); Ok(JValue::Null)}),
        ("getMaxWidth", "()I", |vm,a| Ok(max_dimension(vm,a[0],"maximumWidth"))),
        ("getMaxHeight", "()I", |vm,a| Ok(max_dimension(vm,a[0],"maximumHeight"))),
        ("setHintTextColor", "(I)V", noop),
        ("setLetterSpacing", "(F)V", noop),
        ("setLineSpacing", "(FF)V", noop),
        ("setHint", "(Ljava/lang/CharSequence;)V", hint),
        ("setError", "(Ljava/lang/CharSequence;)V", error),
        ("setInputType", "(I)V", |vm, a| {
            set(vm, a[0], "inputType", a[1]);
            refresh_text_input_kind(vm, a[0])
        }),
        ("getInputType", "()I", |vm,a| Ok(JValue::Int(get(vm,a[0],"inputType").as_int()))),
        ("setOnEditorActionListener", "(Landroid/widget/TextView$OnEditorActionListener;)V", |vm,a| {
            set(vm,a[0],"editorActionListener",a[1]); Ok(JValue::Null)
        }),
        ("onEditorAction", "(I)V", |vm,a| {
            invoke(vm,get(vm,a[0],"editorActionListener"),"onEditorAction", "(Landroid/widget/TextView;ILandroid/view/KeyEvent;)Z", vec![a[0],a[1],JValue::Null])?;
            Ok(JValue::Null)
        }),
        ("setImeOptions", "(I)V", |vm, a| { set(vm, a[0], "imeOptions", a[1]); Ok(JValue::Null) }),
        ("getImeOptions", "()I", |vm, a| Ok(JValue::Int(get(vm, a[0], "imeOptions").as_int()))),
        ("setEllipsize", "(Landroid/text/TextUtils$TruncateAt;)V", |vm,a| {set(vm,a[0],"truncate",a[1]); Ok(JValue::Null)}),
        ("getEllipsize", "()Landroid/text/TextUtils$TruncateAt;", |vm,a| Ok(get(vm,a[0],"truncate"))),
        ("setSingleLine", "()V", |vm,a| {set(vm,a[0],"singleLine",JValue::Int(1)); Ok(JValue::Null)}),
        ("setSingleLine", "(Z)V", |vm,a| {set(vm,a[0],"singleLine",a[1]); Ok(JValue::Null)}),
        ("setAllCaps", "(Z)V", |vm,a| {set(vm,a[0],"allCaps",a[1]); Ok(JValue::Null)}),
        ("isAllCaps", "()Z", |vm,a| Ok(JValue::Int(get(vm,a[0],"allCaps").as_int()))),
        ("setTransformationMethod", "(Landroid/text/method/TransformationMethod;)V", |vm,a| {
            set(vm, a[0], "transformationMethod", a[1]);
            if matches!(text(vm, get(vm, a[0], "kind")).as_str(), "text" | "password") {
                refresh_text_input_kind(vm, a[0])?;
            }
            Ok(JValue::Null)
        }),
        ("addTextChangedListener", "(Landroid/text/TextWatcher;)V", |vm,a| {
            let mut watchers = list(vm,get(vm,a[0],"watchers"));
            if watchers.len() >= 64 { return Err(failure(vm,"text listener limit")); }
            watchers.push(a[1]);
            let items = array(vm,watchers)?;
            set(vm,a[0],"watchers",items);
            Ok(JValue::Null)
        }),
        ("removeTextChangedListener", "(Landroid/text/TextWatcher;)V", |vm,a| {
            let mut watchers = list(vm,get(vm,a[0],"watchers"));
            watchers.retain(|v| *v != a[1]);
            let items = array(vm,watchers)?;
            set(vm,a[0],"watchers",items);
            Ok(JValue::Null)
        }),
    ] {
        register(vm, "Landroid/widget/TextView;", name, sig, true, f)?;
    }
    register(
        vm,
        "Landroid/widget/EditText;",
        "getText",
        "()Landroid/text/Editable;",
        true,
        editable,
    )?;
    for signature in ["(I)V", "(II)V"] {
        register(
            vm,
            "Landroid/widget/EditText;",
            "setSelection",
            signature,
            true,
            select_text,
        )?;
    }
    register_methods(vm, "Landroid/widget/TextView;", true, &[
        (
            "getSelectionStart",
            "()I",
            |vm, a| Ok(JValue::Int(get(vm, a[0], "selectionStart").as_int())),
        ),
        ("getSelectionEnd", "()I", |vm, a| Ok(JValue::Int(get(vm, a[0], "selectionEnd").as_int()))),
    ])?;
    register(
        vm,
        "Landroid/widget/CompoundButton;",
        "toggle",
        "()V",
        true,
        |vm, a| {
            let next = JValue::Int(i32::from(is_checked(vm, a)?.is_zero()));
            checked(vm, &[a[0], next])
        },
    )?;
    for sig in [
        "(Landroid/view/View;I)V",
        "(Landroid/view/View;ILandroid/view/ViewGroup$LayoutParams;)V",
    ] {
        register(
            vm,
            "Landroid/view/ViewGroup;",
            "addView",
            sig,
            true,
            add_indexed,
        )?;
    }
    for sig in [
        "(Landroid/view/View;)V",
        "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V",
        "(Landroid/view/View;II)V",
    ] {
        register(
            vm,
            "Landroid/view/ViewGroup;",
            "addView",
            sig,
            true,
            add_view,
        )?;
    }
    for (name, sig, f) in [
        (
            "getChildCount",
            "()I",
            child_count as fn(&mut Vm, &[JValue]) -> R,
        ),
        ("getChildAt", "(I)Landroid/view/View;", child_at),
        ("indexOfChild", "(Landroid/view/View;)I", child_index),
        ("removeViewAt", "(I)V", remove_at),
        ("removeViews", "(II)V", remove_children),
        ("setClipChildren", "(Z)V", |vm, a| {
            set(
                vm,
                a[0],
                "clipChildren",
                JValue::Int(i32::from(a[1].as_int() != 0)),
            );
            Ok(JValue::Null)
        }),
        ("getClipChildren", "()Z", |vm, a| {
            Ok(JValue::Int(i32::from(
                get(vm, a[0], "clipChildren") != JValue::Int(0),
            )))
        }),
    ] {
        register(vm, "Landroid/view/ViewGroup;", name, sig, true, f)?;
    }
    let params = "Landroid/widget/RelativeLayout$LayoutParams;";
    for signature in ["(I)V", "(II)V"] {
        register(vm, params, "addRule", signature, true, relative_rule)?;
    }
    register(vm, params, "removeRule", "(I)V", true, |vm, a| {
        relative_rule(vm, &[a[0], a[1], JValue::Int(0)])
    })?;
    register(vm, params, "getRule", "(I)I", true, |vm, a| {
        Ok(match get(vm, a[0], &format!("rule:{}", a[1].as_int())) {
            value @ JValue::Int(_) => value,
            _ => JValue::Int(0),
        })
    })?;
    let nested = "Landroidx/core/widget/NestedScrollView;";
    register(vm, nested, "setFillViewport", "(Z)V", true, |vm, a| {
        set(vm, a[0], "fillViewport", a[1]);
        Ok(JValue::Null)
    })?;
    register(vm, nested, "isFillViewport", "()Z", true, |vm, a| {
        Ok(JValue::Int(i32::from(
            get(vm, a[0], "fillViewport") == JValue::Int(1),
        )))
    })?;
    for class in [
        "Landroid/widget/ScrollView;",
        "Landroid/widget/HorizontalScrollView;",
    ] {
        register(vm, class, "setFillViewport", "(Z)V", true, noop)?;
    }
    register(
        vm,
        "Landroid/view/ViewGroup;",
        "removeAllViews",
        "()V",
        true,
        clear,
    )?;
    register_methods(vm, "Landroid/view/View;", true, &[
        ("setLayoutDirection", "(I)V", set_direction),
        ("getLayoutDirection", "()I", direction),
    ])?;
    for name in ["setOrientation", "setGravity"] {
        register(
            vm,
            "Landroid/widget/LinearLayout;",
            name,
            "(I)V",
            true,
            noop,
        )?;
    }
    register_methods(vm, "Landroid/widget/LinearLayout;", true, &[
        ("setWeightSum", "(F)V", noop),
        ("setOrientation", "(I)V", orientation),
    ])?;
    register_methods(vm, "Landroid/widget/CompoundButton;", true, &[
        ("setChecked", "(Z)V", checked),
        ("isChecked", "()Z", is_checked),
        (
            "setOnCheckedChangeListener",
            "(Landroid/widget/CompoundButton$OnCheckedChangeListener;)V",
            checked_listener,
        ),
        ("setButtonTintList", "(Landroid/content/res/ColorStateList;)V", noop),
    ])?;
    install_layout_params(vm)?;
    register(
        vm,
        "Landroid/view/ViewGroup;",
        "setDescendantFocusability",
        "(I)V",
        true,
        |vm, a| {
            set(vm, a[0], "descendantFocusability", a[1]);
            Ok(JValue::Null)
        },
    )?;
    register_methods(vm, "Landroid/view/View;", true, &[
        ("setBackgroundResource", "(I)V", |vm, a| {
            set(vm, a[0], "backgroundResource", a[1]);
            set(vm, a[0], "background", JValue::Null);
            Ok(JValue::Null)
        }),
        ("setRotation", "(F)V", |vm, a| {
            set(vm, a[0], "rotation", a[1]);
            Ok(JValue::Null)
        }),
        ("getRotation", "()F", |vm, a| {
            let value = get(vm, a[0], "rotation");
            Ok(if value.is_null_ref() {
                JValue::Float(0.0)
            } else {
                value
            })
        }),
    ])?;
    for class in [
        "Landroid/widget/Switch;",
        "Landroidx/appcompat/widget/SwitchCompat;",
    ] {
        register_methods(vm, class, true, &[
            ("setShowText", "(Z)V", |vm, a| {
                set(vm, a[0], "showText", a[1]);
                Ok(JValue::Null)
            }),
            ("getShowText", "()Z", |vm, a| {
                let value = get(vm, a[0], "showText");
                Ok(if value.is_null_ref() {
                    JValue::Int(1)
                } else {
                    value
                })
            }),
            ("setSwitchMinWidth", "(I)V", |vm, a| {
                set(vm, a[0], "switchMinWidth", a[1]);
                Ok(JValue::Null)
            }),
            ("getSwitchMinWidth", "()I", |vm, a| {
                Ok(JValue::Int(get(vm, a[0], "switchMinWidth").as_int()))
            }),
            ("setTrackTintList", "(Landroid/content/res/ColorStateList;)V", |vm, a| {
                set(vm, a[0], "trackTint", a[1]);
                Ok(JValue::Null)
            }),
            ("setThumbTintList", "(Landroid/content/res/ColorStateList;)V", |vm, a| {
                set(vm, a[0], "thumbTint", a[1]);
                Ok(JValue::Null)
            }),
        ])?;
    }
    install_colors(vm)?;
    register(
        vm,
        "Landroid/view/View;",
        "requestFocus",
        "()Z",
        true,
        focused,
    )?;
    recycler::install(vm)?;
    install_layers(vm)?;
    for (class, name, sig) in [
        (
            "Landroid/widget/ImageView;",
            "setScaleType",
            "(Landroid/widget/ImageView$ScaleType;)V",
        ),
        (
            "Landroid/widget/ImageView;",
            "setImageBitmap",
            "(Landroid/graphics/Bitmap;)V",
        ),
        (
            "Landroid/widget/ImageView;",
            "setImageDrawable",
            "(Landroid/graphics/drawable/Drawable;)V",
        ),
        ("Landroid/view/ViewOutlineProvider;", "<init>", "()V"),
    ] {
        register(vm, class, name, sig, true, noop)?;
    }
    install_drawable_styles(vm)?;
    Ok(())
}

pub(super) fn install_layout_params(vm: &mut Vm) -> Result<(), String> {
    for (class, sig) in [
        ("Landroid/view/ViewGroup$LayoutParams;", "(II)V"),
        ("Landroid/widget/LinearLayout$LayoutParams;", "(IIF)V"),
        ("Landroid/widget/LinearLayout$LayoutParams;", "(II)V"),
        ("Landroid/widget/FrameLayout$LayoutParams;", "(II)V"),
        ("Landroid/widget/RelativeLayout$LayoutParams;", "(II)V"),
        ("Landroid/widget/FrameLayout$LayoutParams;", "(III)V"),
    ] {
        register(vm, class, "<init>", sig, true, init_layout_params)?;
    }
    let margin = "Landroid/view/ViewGroup$MarginLayoutParams;";
    register(vm, margin, "setMarginStart", "(I)V", true, |vm, a| {
        set(vm, a[0], "start", a[1]);
        Ok(JValue::Null)
    })?;
    register(vm, margin, "setMarginEnd", "(I)V", true, |vm, a| {
        set(vm, a[0], "end", a[1]);
        Ok(JValue::Null)
    })?;
    register(vm, margin, "getMarginStart", "()I", true, |vm, a| {
        Ok(JValue::Int(get(vm, a[0], "start").as_int()))
    })?;
    register(vm, margin, "getMarginEnd", "()I", true, |vm, a| {
        Ok(JValue::Int(get(vm, a[0], "end").as_int()))
    })?;
    register(
        vm,
        "Landroid/view/ViewGroup$MarginLayoutParams;",
        "setMargins",
        "(IIII)V",
        true,
        set_margins,
    )?;
    Ok(())
}

pub(super) fn install_drawable_styles(vm: &mut Vm) -> Result<(), String> {
    install_gradients(vm)?;
    for (class, name, sig) in [
        (
            "Landroid/graphics/drawable/ColorDrawable;",
            "<init>",
            "(I)V",
        ),
        (
            "Landroid/graphics/drawable/GradientDrawable;",
            "<init>",
            "()V",
        ),
        (
            "Landroid/graphics/drawable/GradientDrawable;",
            "setShape",
            "(I)V",
        ),
        (
            "Landroid/graphics/drawable/GradientDrawable;",
            "setColor",
            "(I)V",
        ),
        (
            "Landroid/graphics/drawable/GradientDrawable;",
            "setCornerRadius",
            "(F)V",
        ),
        (
            "Landroid/graphics/drawable/GradientDrawable;",
            "setStroke",
            "(II)V",
        ),
    ] {
        register(vm, class, name, sig, true, noop)?;
    }
    Ok(())
}

fn install_gradients(vm: &mut Vm) -> Result<(), String> {
    let class = "Landroid/graphics/drawable/GradientDrawable;";
    register(
        vm,
        class,
        "<init>",
        "(Landroid/graphics/drawable/GradientDrawable$Orientation;[I)V",
        true,
        |vm, a| {
            set(vm, a[0], "orientation", a[1]);
            set(vm, a[0], "colors", a[2]);
            Ok(JValue::Null)
        },
    )?;
    macro_rules! property {
        ($name:literal, $setter:literal, $getter:literal, $ty:literal) => {
            register_methods(vm, class, true, &[
                ($setter, concat!("(", $ty, ")V"), |vm, a| {
                    set(vm, a[0], $name, a[1]);
                    Ok(JValue::Null)
                }),
                ($getter, concat!("()", $ty), |vm, a| {
                    Ok(get(vm, a[0], $name))
                }),
            ])?;
        };
    }
    property!("colors", "setColors", "getColors", "[I");
    property!("radii", "setCornerRadii", "getCornerRadii", "[F");
    property!(
        "orientation",
        "setOrientation",
        "getOrientation",
        "Landroid/graphics/drawable/GradientDrawable$Orientation;"
    );
    register(vm, class, "setAlpha", "(I)V", true, |vm, a| {
        set(vm, a[0], "alpha", a[1]);
        Ok(JValue::Null)
    })?;
    register(vm, class, "getAlpha", "()I", true, |vm, a| {
        Ok(match get(vm, a[0], "alpha") {
            value @ JValue::Int(_) => value,
            _ => JValue::Int(255),
        })
    })
}

fn install_layers(vm: &mut Vm) -> Result<(), String> {
    const LAYER: &str = "Landroid/graphics/drawable/LayerDrawable;";
    register_methods(vm, LAYER, true, &[
        ("<init>", "([Landroid/graphics/drawable/Drawable;)V", |vm, a| {
            let values = list(vm, a[1]);
            if values.len() > 256 {
                return Err(failure(vm, "drawable layer limit"));
            }
            let items = array(vm, values)?;
            set(vm, a[0], "layers", items);
            Ok(JValue::Null)
        }),
        ("getNumberOfLayers", "()I", |vm, a| {
            Ok(JValue::Int(list(vm, get(vm, a[0], "layers")).len() as i32))
        }),
    ])?;
    fn index(vm: &mut Vm, a: &[JValue]) -> Result<usize, NatErr> {
        let i = a[1].as_int() as usize;
        if i >= list(vm, get(vm, a[0], "layers")).len() {
            return Err(failure(vm, "drawable layer index"));
        }
        Ok(i)
    }
    register_methods(vm, LAYER, true, &[
        ("getDrawable", "(I)Landroid/graphics/drawable/Drawable;", |vm, a| {
            let i = index(vm, a)?;
            Ok(list(vm, get(vm, a[0], "layers"))[i])
        }),
        ("setLayerInset", "(IIIII)V", |vm, a| {
            let i = index(vm, a)?;
            for (edge, value) in ["InsetLeft", "InsetTop", "InsetRight", "InsetBottom"]
                .iter()
                .zip(&a[2..])
            {
                set(vm, a[0], &format!("{i}:{edge}"), *value);
            }
            Ok(JValue::Null)
        }),
    ])?;
    macro_rules! field {
        ($name:literal,$default:expr) => {
            register_methods(vm, LAYER, true, &[
                (concat!("setLayer", $name), "(II)V", |vm, a| {
                    let i = index(vm, a)?;
                    set(vm, a[0], &format!("{i}:{}", $name), a[2]);
                    Ok(JValue::Null)
                }),
                (concat!("getLayer", $name), "(I)I", |vm, a| {
                    let i = index(vm, a)?;
                    Ok(match get(vm, a[0], &format!("{i}:{}", $name)) {
                        JValue::Null => JValue::Int($default),
                        v => v,
                    })
                }),
            ])?;
        };
    }
    field!("InsetLeft", 0);
    field!("InsetRight", 0);
    field!("InsetTop", 0);
    field!("InsetBottom", 0);
    field!("Width", -1);
    field!("Height", -1);
    field!("Gravity", 0);
    Ok(())
}

pub(super) fn install_colors(vm: &mut Vm) -> Result<(), String> {
    register_methods(vm, "Landroid/graphics/Color;", false, &[
        ("parseColor", "(Ljava/lang/String;)I", color),
        ("rgb", "(III)I", |_, a| {
            Ok(JValue::Int(
                -16777216 | a[0].as_int() << 16 | a[1].as_int() << 8 | a[2].as_int(),
            ))
        }),
        ("argb", "(IIII)I", |_, a| {
            Ok(JValue::Int(
                a[0].as_int() << 24 | a[1].as_int() << 16 | a[2].as_int() << 8 | a[3].as_int(),
            ))
        }),
    ])?;
    for (name, f) in [
        (
            "alpha",
            (|_, a: &[JValue]| Ok(JValue::Int(a[0].as_int() >> 24 & 0xff)))
                as fn(&mut Vm, &[JValue]) -> R,
        ),
        ("red", |_, a: &[JValue]| {
            Ok(JValue::Int(a[0].as_int() >> 16 & 0xff))
        }),
        ("green", |_, a: &[JValue]| {
            Ok(JValue::Int(a[0].as_int() >> 8 & 0xff))
        }),
        ("blue", |_, a: &[JValue]| {
            Ok(JValue::Int(a[0].as_int() & 0xff))
        }),
    ] {
        register(vm, "Landroid/graphics/Color;", name, "(I)I", false, f)?;
    }
    Ok(())
}

#[test]
fn indexed_children_inherit_direction_until_detached() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::install(&mut vm).unwrap();
    let parent = new(&mut vm, "Landroid/widget/LinearLayout;").unwrap();
    let last = new(&mut vm, "Landroid/view/View;").unwrap();
    let first = new(&mut vm, "Landroid/view/View;").unwrap();
    add(&mut vm, parent, last).unwrap();
    assert!(add_indexed(&mut vm, &[parent, first, JValue::Int(2)]).is_err());
    add_indexed(&mut vm, &[parent, first, JValue::Int(0)]).unwrap();
    set_direction(&mut vm, &[parent, JValue::Int(1)]).unwrap();
    assert_eq!(direction(&mut vm, &[first]).unwrap(), JValue::Int(1));
    set_direction(&mut vm, &[last, JValue::Int(0)]).unwrap();
    assert_eq!(
        vm.invoke_virtual_args(parent, "getClipChildren", "()Z", vec![])
            .unwrap(),
        JValue::Int(1)
    );
    vm.invoke_virtual_args(parent, "setClipChildren", "(Z)V", vec![JValue::Int(0)])
        .unwrap();
    assert_eq!(
        vm.invoke_virtual_args(parent, "getClipChildren", "()Z", vec![])
            .unwrap(),
        JValue::Int(0)
    );
    let tree = node(&mut vm, parent, 0, &mut Default::default(), &mut 0).unwrap();
    assert_eq!(tree["clipping"], "visible");
    assert_eq!(tree["direction"], 1);
    assert_eq!(tree["children"][0]["id"], id(&mut vm, first).unwrap());
    assert!(tree["children"][0].get("direction").is_none());
    assert_eq!(tree["children"][1]["direction"], 0);
    remove_children(&mut vm, &[parent, JValue::Int(0), JValue::Int(1)]).unwrap();
    assert_eq!(direction(&mut vm, &[first]).unwrap(), JValue::Int(0));
}

#[test]
fn editable_mutations_update_the_control_and_utf16_selection() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    register(
        &mut vm,
        "Landroid/widget/TextView;",
        "setText",
        "(Ljava/lang/CharSequence;)V",
        true,
        set_text,
    )
    .unwrap();
    let editor = allocate(&mut vm, "Landroid/widget/EditText;").unwrap();
    let initial = vm.alloc_string("a😀c");
    set_text(&mut vm, &[editor, initial]).unwrap();
    let buffer = editable(&mut vm, &[editor]).unwrap();
    select_text(&mut vm, &[editor, JValue::Int(4)]).unwrap();
    assert!(select_text(&mut vm, &[editor, JValue::Int(5)]).is_err());
    let insert = vm.alloc_string("b");
    let result = invoke(
        &mut vm,
        buffer,
        "replace",
        "(IILjava/lang/CharSequence;)Landroid/text/Editable;",
        vec![JValue::Int(1), JValue::Int(3), insert],
    )
    .unwrap();
    assert_eq!(result, buffer);
    assert_eq!(text(&vm, get(&vm, editor, "text")), "abc");
    assert_eq!(get(&vm, editor, "selectionEnd"), JValue::Int(3));
    invoke(&mut vm, buffer, "clear", "()V", vec![]).unwrap();
    assert_eq!(get(&vm, editor, "selectionStart"), JValue::Int(0));
    assert_eq!(text(&vm, get(&vm, editor, "text")), "");
}

#[test]
fn tag_lookup_follows_child_order_and_removal_detaches() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::install(&mut vm).unwrap();
    let parent = new(&mut vm, "Landroid/widget/LinearLayout;").unwrap();
    let first = new(&mut vm, "Landroid/view/View;").unwrap();
    let second = new(&mut vm, "Landroid/view/View;").unwrap();
    for child in [first, second] {
        let tag = vm.alloc_string("same");
        set(&mut vm, child, "tag", tag);
        add(&mut vm, parent, child).unwrap();
    }
    let key = vm.alloc_string("same");
    let lookup = |vm: &mut Vm| {
        invoke(
            vm,
            parent,
            "findViewWithTag",
            "(Ljava/lang/Object;)Landroid/view/View;",
            vec![key],
        )
        .unwrap()
    };
    assert_eq!(lookup(&mut vm), first);
    assert!(find_tag(&mut vm, &[parent, JValue::Null])
        .unwrap()
        .is_null_ref());
    assert!(remove_at(&mut vm, &[parent, JValue::Int(-1)]).is_err());
    invoke(
        &mut vm,
        parent,
        "removeViewAt",
        "(I)V",
        vec![JValue::Int(0)],
    )
    .unwrap();
    assert!(get(&vm, first, "viewParent").is_null_ref());
    assert_eq!(lookup(&mut vm), second);
    assert_eq!(
        child_index(&mut vm, &[parent, first]).unwrap(),
        JValue::Int(-1)
    );
    assert_eq!(
        child_index(&mut vm, &[parent, second]).unwrap(),
        JValue::Int(0)
    );
}


#[test]
fn settings_views_preserve_the_guest_draw_flag() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::install(&mut vm).unwrap();
    let view = new(&mut vm, "Landroid/view/View;").unwrap();
    assert_eq!(
        vm.invoke_virtual_args(view, "willNotDraw", "()Z", vec![])
            .unwrap(),
        JValue::Int(0),
    );
    for flag in [1, 0] {
        vm.invoke_virtual_args(view, "setWillNotDraw", "(Z)V", vec![JValue::Int(flag)])
            .unwrap();
        assert_eq!(
            vm.invoke_virtual_args(view, "willNotDraw", "()Z", vec![])
                .unwrap(),
            JValue::Int(flag),
        );
    }
}


#[test]
fn settings_text_selection_is_exposed_to_the_renderer() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::install(&mut vm).unwrap();
    let label = new(&mut vm, "Landroid/widget/TextView;").unwrap();
    screen(&mut vm, label).unwrap();
    assert!(snapshot(&mut vm).unwrap()["textSelectable"].is_null());
    vm.invoke_virtual_args(label, "setTextIsSelectable", "(Z)V", vec![JValue::Int(1)]).unwrap();
    assert_eq!(snapshot(&mut vm).unwrap()["textSelectable"], true);
    assert_eq!(vm.invoke_virtual_args(label, "isTextSelectable", "()Z", vec![]).unwrap(), JValue::Int(1));
    vm.invoke_virtual_args(label, "setTextIsSelectable", "(Z)V", vec![JValue::Int(0)]).unwrap();
    assert!(snapshot(&mut vm).unwrap()["textSelectable"].is_null());
}


#[test]
fn settings_programmatic_scroll_delivers_new_and_old_coordinates() {
    fn on_scroll(vm: &mut Vm, a: &[JValue]) -> R {
        assert_eq!(get(vm, a[1], "scrollY"), a[3]);
        set(vm, a[0], "newY", a[3]);
        set(vm, a[0], "oldY", a[5]);
        Ok(JValue::Null)
    }
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::install(&mut vm).unwrap();
    let class = "Lruntime/ScrollTestListener;";
    vm.define_host_class(class).unwrap();
    register(&mut vm, class, "onScrollChange", "(Landroid/view/View;IIII)V", true, on_scroll).unwrap();
    let listener = new(&mut vm, class).unwrap();
    let view = new(&mut vm, "Landroid/widget/ScrollView;").unwrap();
    vm.invoke_virtual_args(view, "setOnScrollChangeListener", "(Landroid/view/View$OnScrollChangeListener;)V", vec![listener]).unwrap();
    for y in [10, 30, 30] {
        vm.invoke_virtual_args(view, "scrollTo", "(II)V", vec![JValue::Int(0), JValue::Int(y)]).unwrap();
    }
    assert_eq!(get(&vm, listener, "newY"), JValue::Int(30));
    assert_eq!(get(&vm, listener, "oldY"), JValue::Int(10));
}
