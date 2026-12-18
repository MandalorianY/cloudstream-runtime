//! Guest view tree, layout, focus, and widget properties.

use super::*;

pub(super) fn view_init(vm: &mut Vm, args: &[JValue]) -> R {
    vm.arena.objects[args[0].as_obj() as usize].native = Some(Native::AndroidView {
        properties: Box::default(),
        context: args[1],
        parent: JValue::Null,
        children: vec![],
        text: JValue::Null,
        click: JValue::Null,
    });
    Ok(JValue::Null)
}
/// Reads the first pointer coordinate pair from an `obtain` payload array.
pub(super) fn first_pointer(vm: &Vm, coords: JValue) -> (f32, f32) {
    let Some(Native::Array(ArrayData::Obj(items))) = payload(vm, coords) else {
        return (0.0, 0.0);
    };
    let Some(&first) = items.first() else {
        return (0.0, 0.0);
    };
    let read = |field: &str| match vm.instance_field(first.as_obj(), field) {
        Some(JValue::Float(value)) => value,
        Some(JValue::Int(raw)) => f32::from_bits(raw as u32),
        _ => 0.0,
    };
    (read("x"), read("y"))
}

pub(super) fn properties(
    vm: &mut Vm,
    view: JValue,
) -> Result<&mut crate::vm::object::ViewProperties, NatErr> {
    if view.is_null_ref() {
        return Err(npe(vm));
    }
    if !matches!(
        payload(vm, view),
        Some(Native::AndroidView { .. } | Native::BrowserView(_))
    ) {
        return Err(iae(vm, "invalid view receiver"));
    }
    match payload_mut(vm, view) {
        Some(Native::AndroidView { properties, .. }) => Ok(properties),
        Some(Native::BrowserView(view)) => Ok(&mut view.properties),
        _ => unreachable!("checked view payload"),
    }
}

// Native views, browser sessions and property animators share one alpha.
pub(in super::super) fn set_alpha(vm: &mut Vm, args: &[JValue]) -> R {
    let alpha = match args[1] {
        JValue::Float(f) => f,
        JValue::Int(i) => f32::from_bits(i as u32),
        _ => return Err(iae(vm, "invalid view alpha")),
    };
    properties(vm, args[0])?.alpha = alpha;
    Ok(JValue::Null)
}

pub(in super::super) fn get_alpha(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Float(properties(vm, args[0])?.alpha))
}
pub(in super::super) fn child_count(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::AndroidView { children, .. }) => Ok(JValue::Int(children.len() as i32)),
        _ => Ok(JValue::Int(0)),
    }
}

pub(in super::super) fn child_at(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::AndroidView { children, .. }) => Ok(children
            .get(args[1].as_int() as usize)
            .copied()
            .unwrap_or(JValue::Null)),
        _ => Ok(JValue::Null),
    }
}

pub(super) fn parent_of(vm: &Vm, view: JValue) -> JValue {
    match payload(vm, view) {
        Some(Native::AndroidView { parent, .. }) => *parent,
        Some(Native::BrowserView(view)) => view.parent,
        _ => JValue::Null,
    }
}
fn set_parent(vm: &mut Vm, view: JValue, value: JValue) {
    match payload_mut(vm, view) {
        Some(Native::AndroidView { parent, .. }) => *parent = value,
        Some(Native::BrowserView(view)) => view.parent = value,
        _ => {}
    }
}
pub(super) fn browser_attached(vm: &mut Vm, args: &[JValue]) -> R {
    let attached = matches!(payload(vm, args[0]), Some(Native::BrowserView(view)) if !view.dialog.is_null_ref());
    Ok(JValue::Int(i32::from(attached)))
}
pub(super) fn text_set(vm: &mut Vm, args: &[JValue]) -> R {
    match payload_mut(vm, args[0]) {
        Some(Native::AndroidView { text, .. }) => {
            *text = args[1];
            Ok(JValue::Null)
        }
        _ => Err(npe(vm)),
    }
}
pub(super) fn text_get(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::AndroidView { text, .. }) => {
            let value = *text;
            Ok(if value.is_null_ref() {
                new_str(vm, "")
            } else {
                value
            })
        }
        _ => Err(npe(vm)),
    }
}
pub(super) fn click_set(vm: &mut Vm, args: &[JValue]) -> R {
    match payload_mut(vm, args[0]) {
        Some(Native::AndroidView {
            click, properties, ..
        }) => {
            *click = args[1];
            properties.clickable = JValue::Int(1);
            Ok(JValue::Null)
        }
        _ => Err(npe(vm)),
    }
}
pub(super) fn click(vm: &mut Vm, args: &[JValue]) -> R {
    let callback = require_payload!(vm, args[0] => Native::AndroidView { click, .. } => *click);
    if callback.is_null_ref() {
        return Ok(JValue::Int(0));
    }
    inv_virt(
        vm,
        callback,
        "onClick",
        "(Landroid/view/View;)V",
        &[args[0]],
    )?;
    Ok(JValue::Int(1))
}
pub(super) fn add_indexed(vm: &mut Vm, args: &[JValue]) -> R {
    add(vm, &[args[0], args[1], args[2], JValue::Null])
}

pub(super) fn set_direction(vm: &mut Vm, args: &[JValue]) -> R {
    properties(vm, args[0])?.layout_direction = (args[1].as_int() & 3) as u8;
    Ok(JValue::Null)
}

pub(super) fn direction(vm: &mut Vm, args: &[JValue]) -> R {
    let mut current = args[0];
    for _ in 0..256 {
        match properties(vm, current)?.layout_direction {
            2 => {
                current = parent_of(vm, current);
                if current.is_null_ref() {
                    break;
                }
            }
            3 => break,
            value => return Ok(JValue::Int(value.into())),
        }
    }
    Ok(JValue::Int(crate::vm::browser::locale_rtl(vm)?.into()))
}

pub(super) fn bring_to_front(vm: &mut Vm, args: &[JValue]) -> R {
    let parent = parent_of(vm, args[0]);
    if !parent.is_null_ref() {
        if let Some(Native::AndroidView { children, .. }) = payload_mut(vm, parent) {
            if let Some(index) = children.iter().position(|v| *v == args[0]) {
                children[index..].rotate_left(1);
            }
        }
    }
    Ok(JValue::Null)
}

pub(super) fn add(vm: &mut Vm, args: &[JValue]) -> R {
    let index = if args.len() == 4 {
        args[2].as_int()
    } else {
        -1
    };
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    if !parent_of(vm, args[1]).is_null_ref() {
        return Err(iae(vm, "view already has a parent"));
    }
    // Reject cycles and duplicate children before retaining a callback graph.
    let mut current = vec![args[1]];
    let mut visited = std::collections::HashSet::new();
    while let Some(value) = current.pop() {
        if value == args[0] || visited.len() >= 256 {
            return Err(iae(vm, "invalid view tree"));
        }
        if visited.insert(value.as_obj()) {
            if let Some(Native::AndroidView { children, .. }) = payload(vm, value) {
                current.extend(children);
            }
        }
    }
    match payload_mut(vm, args[0]) {
        Some(Native::AndroidView { children, .. })
            if children.len() < 128 && !children.contains(&args[1]) =>
        {
            let index = usize::try_from(index).unwrap_or(children.len());
            if index > children.len() {
                return Err(iae(vm, "invalid view index"));
            }
            children.insert(index, args[1]);
            if args.len() >= 3 && !args[args.len() - 1].is_null_ref() {
                if let Ok(state) = properties(vm, args[1]) {
                    state.layout = args[args.len() - 1];
                }
            }
            set_parent(vm, args[1], args[0]);
            Ok(JValue::Null)
        }
        _ => Err(iae(vm, "invalid view group")),
    }
}
pub(super) fn clear(vm: &mut Vm, args: &[JValue]) -> R {
    let removed = match payload_mut(vm, args[0]) {
        Some(Native::AndroidView { children, .. }) => std::mem::take(children),
        Some(Native::BrowserView(_)) => return Ok(JValue::Null),
        _ => return Err(npe(vm)),
    };
    for view in removed {
        set_parent(vm, view, JValue::Null);
    }
    Ok(JValue::Null)
}
pub(super) fn remove(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::AndroidView { children, .. });
    if let Some(index) = children.iter().position(|&child| child == args[1]) {
        children.remove(index);
        set_parent(vm, args[1], JValue::Null);
    }
    Ok(JValue::Null)
}
pub(super) fn context(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::AndroidView { context, .. }) => Ok(*context),
        Some(Native::BrowserView(view)) => Ok(view.context),
        _ => Err(npe(vm)),
    }
}
pub(super) fn view_handler(vm: &mut Vm, args: &[JValue]) -> R {
    let handler = properties(vm, args[0])?.handler;
    if !handler.is_null_ref() {
        return Ok(handler);
    }
    let handler = opaque_object(vm, "Landroid/os/Handler;")?;
    properties(vm, args[0])?.handler = handler;
    Ok(handler)
}

pub(super) fn tree_observer(vm: &mut Vm, args: &[JValue]) -> R {
    let observer = properties(vm, args[0])?.observer;
    if !observer.is_null_ref() {
        return Ok(observer);
    }
    let observer = alloc(
        vm,
        "Landroid/view/ViewTreeObserver;",
        Native::List(Vec::new()),
    )?;
    properties(vm, args[0])?.observer = observer;
    Ok(observer)
}

pub(super) fn dimension<const WIDTH: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    // Relative sizes have no pixel extent until measured by a renderer.
    let size = match properties(vm, args[0])?.layout {
        JValue::Obj(id) => vm
            .instance_field(id, if WIDTH { "width" } else { "height" })
            .map(|value| value.as_int().max(0))
            .unwrap_or(0),
        _ => 0,
    };
    Ok(JValue::Int(size))
}

pub(super) fn layout_listener<const ADD: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::List(listeners));
    if ADD {
        if listeners.len() >= 32 || args[1].is_null_ref() {
            return Err(iae(vm, "invalid layout listener"));
        }
        listeners.push(args[1]);
    } else {
        listeners.retain(|listener| *listener != args[1]);
    }
    Ok(JValue::Null)
}
pub(super) fn focus(vm: &mut Vm, args: &[JValue]) -> R {
    let activity = context(vm, args)?;
    if let Some(Native::Activity { focused_view, .. }) = payload_mut(vm, activity) {
        let old = std::mem::replace(focused_view, args[0]);
        if old != args[0] {
            vm.retain_native_values(&[old, args[0]]);
            for (view, focused) in [(old, 0), (args[0], 1)] {
                if view.is_null_ref() {
                    continue;
                }
                if focused == 1 && has_focus(vm, args)?.is_zero() {
                    break;
                }
                if let Some(listener) = vm
                    .instance_field(view.as_obj(), "focusListener")
                    .filter(|v| !v.is_null_ref())
                {
                    inv_virt(
                        vm,
                        listener,
                        "onFocusChange",
                        "(Landroid/view/View;Z)V",
                        &[view, JValue::Int(focused)],
                    )?;
                }
            }
        }
        return Ok(JValue::Int(1));
    }
    Ok(JValue::Int(0))
}
pub(super) fn has_focus(vm: &mut Vm, args: &[JValue]) -> R {
    let activity = context(vm, args)?;
    let focused = matches!(payload(vm, activity), Some(Native::Activity { focused_view, .. }) if *focused_view == args[0]);
    Ok(JValue::Int(i32::from(focused)))
}

// Android decoration is projected onto the host's standard browser presentation.
