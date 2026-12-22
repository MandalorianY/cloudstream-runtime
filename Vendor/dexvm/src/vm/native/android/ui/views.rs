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
// Adapter-owned semantic controls have no native layout or window. Reading
// window state must not require or replace their independent view storage.
pub(super) fn window_state(vm: &Vm, view: JValue) -> Option<&crate::vm::object::ViewProperties> {
    match payload(vm, view) {
        Some(Native::AndroidView { properties, .. }) => Some(properties),
        Some(Native::BrowserView(view)) => Some(&view.properties),
        _ => None,
    }
}

pub(super) fn browser_attached(vm: &mut Vm, args: &[JValue]) -> R {
    let mut view = args[0];
    for _ in 0..256 {
        if window_state(vm, view).is_some_and(|p| p.attached) {
            return Ok(JValue::Int(1));
        }
        view = parent_of(vm, view);
        if view.is_null_ref() {
            return Ok(JValue::Int(0));
        }
    }
    Err(iae(vm, "view tree limit"))
}
pub(super) fn text_set(vm: &mut Vm, args: &[JValue]) -> R {
    let value = vm.filter_android_text(args[0], args[1])?;
    match payload_mut(vm, args[0]) {
        Some(Native::AndroidView { text, .. }) => {
            *text = value;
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
            if browser_attached(vm, args)?.truthy() {
                geometry::attachment(vm, args[1], true)?;
            }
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
    for &view in &removed {
        set_parent(vm, view, JValue::Null);
    }
    vm.with_native_roots(&removed, |vm, children| {
        for &view in children {
            if window_state(vm, view).is_some_and(|p| p.attached)
                && parent_of(vm, view).is_null_ref()
            {
                geometry::attachment(vm, view, false)?;
            }
        }
        Ok(JValue::Null)
    })
}
pub(super) fn remove(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::AndroidView { children, .. });
    if let Some(index) = children.iter().position(|&child| child == args[1]) {
        children.remove(index);
        set_parent(vm, args[1], JValue::Null);
        if window_state(vm, args[1]).is_some_and(|p| p.attached) {
            geometry::attachment(vm, args[1], false)?;
        }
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
    if let Some(frame) = properties(vm, args[0])?.frame {
        let axis = usize::from(!WIDTH);
        return Ok(JValue::Int(frame[axis + 2].saturating_sub(frame[axis])));
    }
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
    if !geometry::alive(vm, args)?.truthy() {
        return Err(guest_exception(
            vm,
            "Ljava/lang/IllegalStateException;",
            "dead view observer",
        ));
    }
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
// Android decoration is projected onto the host's standard browser presentation.

pub(super) fn motion_event(vm: &mut Vm, a: &[JValue], x: JValue, y: JValue, meta: JValue) -> R {
    let event = opaque_object(vm, "Landroid/view/MotionEvent;")?;
    for (field, value) in [
        ("downTime", a[0]),
        ("eventTime", a[1]),
        ("action", a[2]),
        ("x", x),
        ("y", y),
        ("metaState", meta),
    ] {
        if !vm.instance_field_set(event.as_obj(), field, value) {
            return Err(iae(vm, "invalid motion event"));
        }
    }
    Ok(event)
}

const BEFORE_DESCENDANTS: i32 = 0x20000;
const AFTER_DESCENDANTS: i32 = 0x40000;
pub(super) const BLOCK_DESCENDANTS: i32 = 0x60000;

pub(super) fn set_descendant_focusability(vm: &mut Vm, a: &[JValue]) -> R {
    let mode = a[1].as_int();
    if !matches!(
        mode,
        BEFORE_DESCENDANTS | AFTER_DESCENDANTS | BLOCK_DESCENDANTS
    ) {
        return Err(iae(vm, "invalid descendant focusability"));
    }
    properties(vm, a[0])?.descendant_focusability = mode;
    Ok(JValue::Null)
}

pub(super) fn find_by_id(vm: &mut Vm, a: &[JValue]) -> R {
    let id = a[1].as_int();
    if id < 0 {
        return Ok(JValue::Null);
    }
    search(vm, a[0], |vm, view| Ok(properties(vm, view)?.id == id))
}

pub(super) fn find_tag(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].is_null_ref() {
        return Ok(JValue::Null);
    }
    search(vm, a[0], |vm, view| {
        let tag = properties(vm, view)?.tag;
        java_equals(vm, a[1], tag)
    })
}

fn search(
    vm: &mut Vm,
    root: JValue,
    mut matches: impl FnMut(&mut Vm, JValue) -> Result<bool, NatErr>,
) -> R {
    let mut pending = vec![root];
    for _ in 0..256 {
        let Some(view) = pending.pop() else {
            return Ok(JValue::Null);
        };
        if matches(vm, view)? {
            return Ok(view);
        }
        if let Some(Native::AndroidView { children, .. }) = payload(vm, view) {
            pending.extend(children.iter().rev().copied());
        }
    }
    if pending.is_empty() {
        Ok(JValue::Null)
    } else {
        Err(iae(vm, "view tree limit"))
    }
}

pub(super) fn dialog_find_view(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(vm, a[0] => Native::AndroidDialog(dialog));
    let content = dialog.content;
    let title = dialog.custom_title;
    if !title.is_null_ref() && a[1].as_int() != ANDROID_CONTENT_ID {
        let found = find_by_id(vm, &[title, a[1]])?;
        if !found.is_null_ref() {
            return Ok(found);
        }
    }
    if content.is_null_ref() || a[1].as_int() == ANDROID_CONTENT_ID {
        return Ok(content);
    }
    find_by_id(vm, &[content, a[1]])
}

pub(super) fn laid_out(vm: &mut Vm, a: &[JValue]) -> R {
    Ok(JValue::Int(
        window_state(vm, a[0]).is_some_and(|p| p.laid_out).into(),
    ))
}

pub(super) fn request_layout(vm: &mut Vm, a: &[JValue]) -> R {
    let mut view = a[0];
    for _ in 0..256 {
        properties(vm, view)?.layout_requested = true;
        view = parent_of(vm, view);
        if view.is_null_ref() {
            return Ok(JValue::Null);
        }
    }
    Err(iae(vm, "view tree limit"))
}

pub(super) fn root_insets(vm: &mut Vm, a: &[JValue]) -> R {
    let mut view = a[0];
    for _ in 0..256 {
        let parent = parent_of(vm, view);
        if parent.is_null_ref() {
            return Ok(window_state(vm, view).map_or(JValue::Null, |p| p.root_insets));
        }
        view = parent;
    }
    Err(iae(vm, "view tree limit"))
}

pub(super) fn apply_insets(vm: &mut Vm, a: &[JValue]) -> R {
    if parent_of(vm, a[0]).is_null_ref() {
        properties(vm, a[0])?.root_insets = a[1];
    }
    let listener = properties(vm, a[0])?.insets_listener;
    if listener.is_null_ref() {
        return Ok(a[1]);
    }
    inv_virt(vm,listener,"onApplyWindowInsets","(Landroid/view/View;Landroidx/core/view/WindowInsetsCompat;)Landroidx/core/view/WindowInsetsCompat;",a)
}
