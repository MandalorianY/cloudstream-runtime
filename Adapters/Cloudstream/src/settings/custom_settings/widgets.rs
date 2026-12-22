use super::*;
mod drawables;
mod focus;
mod image_requests;
mod layout;
mod text_input;
mod accessibility;
mod observer;
mod view_bindings;
pub use text_input::set_text;
pub(super) use drawables::{install_colors, install_drawable_styles};
pub(super) use layout::install_layout_params;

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
fn call_on_click(vm: &mut Vm, a: &[JValue]) -> R {
    let callback = get(vm,a[0],"click");
    if callback.is_null_ref() { return Ok(JValue::Int(0)); }
    invoke(vm,callback,"onClick","(Landroid/view/View;)V",vec![a[0]])?;
    Ok(JValue::Int(1))
}

pub fn click(vm: &mut Vm, a: &[JValue]) -> R {
    if let Some(result) = menus::click(vm, a[0]) {
        return result;
    }
    if let Some(result) = spinner::click(vm, a[0]) {
        return result;
    }
    if !call_on_click(vm,a)?.is_zero() {
        return Ok(JValue::Int(1));
    }
    if spinner::has_autocomplete_choices(vm, a[0]) {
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
pub(super) fn remove_children(vm: &mut Vm, a: &[JValue]) -> R {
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
fn orientation(vm: &mut Vm, a: &[JValue]) -> R {
    set(vm, a[0], "orientation", a[1]);
    Ok(JValue::Null)
}
fn visibility(vm: &mut Vm, a: &[JValue]) -> R {
    set(vm, a[0], "visibility", a[1]);
    Ok(JValue::Null)
}
fn noop(_: &mut Vm, _: &[JValue]) -> R {
    Ok(JValue::Null)
}
fn post(vm: &mut Vm, a: &[JValue]) -> R {
    invoke(vm, a[1], "run", "()V", vec![])?;
    Ok(JValue::Int(1))
}
pub(super) fn view_dimension(vm: &Vm, view: JValue, field: &str) -> R {
    // Relative layout params have no pixel extent in the semantic renderer.
    let size = match get(vm, view, "params") {
        JValue::Obj(id) => vm.instance_field(id, field).map_or(0, |value| value.as_int().max(0)),
        _ => 0,
    };
    Ok(JValue::Int(size))
}

pub(super) fn scroll_to(vm: &mut Vm, a: &[JValue]) -> R {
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

pub fn install(vm: &mut Vm) -> Result<(), String> {
    text_input::install_transformation(vm)?;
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
    let button_bar = "Landroidx/appcompat/widget/ButtonBarLayout;";
    register(vm, button_bar, "<init>", "(Landroid/content/Context;)V", true, |vm,a|{
        init(vm,a)?;
        vm.instance_field_set(a[0].as_obj(), "allowStacking", JValue::Int(1));
        orientation(vm,&[a[0],JValue::Int(0)])
    })?;
    register(vm, button_bar, "setOrientation", "(I)V", true, |vm,a|{
        vm.instance_field_set(a[0].as_obj(), "barOrientation", a[1]);
        orientation(vm,a)
    })?;
    view_bindings::install(vm)?;
    text_input::install(vm)?;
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
    layout::install_containers(vm)?;
    drawables::install_background(vm)?;
    recycler::install(vm)?;
    drawables::install_images(vm)?;
    image_requests::install(vm)?;
    Ok(())
}

#[cfg(test)]
mod tests;
