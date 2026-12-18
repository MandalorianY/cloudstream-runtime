//! Guest window, decor, and insets state.

use super::*;

pub(super) const ANDROID_CONTENT_ID: i32 = 0x0102_0002;
pub(super) fn activity_find_view(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].as_int() != ANDROID_CONTENT_ID {
        return Ok(JValue::Null);
    }
    match payload(vm, args[0]) {
        Some(Native::Activity { content_view, .. }) if !content_view.is_null_ref() => {
            return Ok(*content_view);
        }
        Some(Native::Activity { .. }) => {}
        _ => return Err(npe(vm)),
    }
    let view = opaque_object(vm, "Landroid/widget/FrameLayout;")?;
    view_init(vm, &[view, args[0]])?;
    if let Some(Native::Activity { content_view, .. }) = payload_mut(vm, args[0]) {
        *content_view = view;
    }
    Ok(view)
}
// Keep each headless window scoped to its activity, not the browser session.
pub(super) fn activity_window(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(Native::Activity { window, .. }) = payload(vm, args[0]) {
        if !window.is_null_ref() {
            return Ok(*window);
        }
    }
    let content = activity_find_view(vm, &[args[0], JValue::Int(ANDROID_CONTENT_ID)])?;
    let decor = opaque_object(vm, "Landroid/widget/FrameLayout;")?;
    view_init(vm, &[decor, args[0]])?;
    let class = vm
        .ensure_class_by_desc("Landroid/view/WindowManager$LayoutParams;")
        .map_err(NatErr::Fatal)?;
    let attributes = JValue::Obj(vm.alloc_instance(class).map_err(NatErr::Fatal)?);
    let window = alloc(
        vm,
        "Landroid/view/Window;",
        Native::AndroidWindow {
            decor,
            attributes,
            bar_colors: [0; 2],
        },
    )?;
    add(vm, &[decor, content])?;
    if let Some(Native::Activity { window: target, .. }) = payload_mut(vm, args[0]) {
        *target = window;
    }
    Ok(window)
}

impl Vm {
    /// Settings renderers and native dialogs have different owners but share window state.
    pub fn new_dialog_window(&mut self, context: JValue) -> Result<JValue, NatErr> {
        let decor = opaque_object(self, "Landroid/widget/FrameLayout;")?;
        view_init(self, &[decor, context])?;
        let class = self
            .ensure_class_by_desc("Landroid/view/WindowManager$LayoutParams;")
            .map_err(NatErr::Fatal)?;
        let attributes = JValue::Obj(self.alloc_instance(class).map_err(NatErr::Fatal)?);
        alloc(
            self,
            "Landroid/view/Window;",
            Native::AndroidWindow {
                decor,
                attributes,
                bar_colors: [0; 2],
            },
        )
    }
}

pub(super) fn dialog_window(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::AndroidDialog(dialog)) = payload(vm, args[0]) else {
        return Err(npe(vm));
    };
    if !dialog.window.is_null_ref() || dialog.context.is_null_ref() {
        return Ok(dialog.window);
    }
    let window = vm.new_dialog_window(dialog.context)?;
    if let Some(Native::AndroidDialog(dialog)) = payload_mut(vm, args[0]) {
        dialog.window = window;
    }
    Ok(window)
}

pub(super) fn insets_controller(vm: &mut Vm, args: &[JValue]) -> R {
    let decor = window_decor(vm, args)?;
    let existing = properties(vm, decor)?.insets;
    if !existing.is_null_ref() {
        return Ok(existing);
    }
    let class = vm
        .ensure_class_by_desc("Landroid/view/WindowInsetsController;")
        .map_err(NatErr::Fatal)?;
    let controller = JValue::Obj(vm.alloc_instance(class).map_err(NatErr::Fatal)?);
    properties(vm, decor)?.insets = controller;
    Ok(controller)
}

pub(super) fn inset_mask(vm: &mut Vm, a: &[JValue], hide: bool) -> R {
    let id = a[0].as_obj();
    let old = vm
        .instance_field(id, "hiddenTypes")
        .ok_or_else(|| npe(vm))?
        .as_int();
    let mask = a[1].as_int();
    vm.instance_field_set(
        id,
        "hiddenTypes",
        JValue::Int(if hide { old | mask } else { old & !mask }),
    );
    Ok(JValue::Null)
}

pub(super) fn window_decor(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::AndroidWindow { decor, .. });
    Ok(*decor)
}

pub(super) fn window_attributes(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::AndroidWindow { attributes, .. });
    Ok(*attributes)
}

pub(super) fn set_pair(vm: &mut Vm, obj: JValue, fields: [&str; 2], values: [JValue; 2]) -> R {
    if obj.is_null_ref() {
        return Err(npe(vm));
    }
    for (field, value) in fields.into_iter().zip(values) {
        if !vm.instance_field_set(obj.as_obj(), field, value) {
            return Err(iae(vm, "missing dimension"));
        }
    }
    Ok(JValue::Null)
}

pub(super) fn update_window(vm: &mut Vm, args: &[JValue], fields: &[&str]) -> R {
    let attributes = window_attributes(vm, args)?.as_obj();
    for (field, value) in fields.iter().zip(&args[1..]) {
        if !vm.instance_field_set(attributes, field, *value) {
            return Err(iae(vm, "missing window attribute"));
        }
    }
    Ok(JValue::Null)
}

pub(super) fn window_flags(vm: &mut Vm, args: &[JValue], flags: i32, mask: i32) -> R {
    let attributes = window_attributes(vm, args)?.as_obj();
    let old = vm
        .instance_field(attributes, "flags")
        .unwrap_or(JValue::Int(0))
        .as_int();
    let value = JValue::Int((old & !mask) | (flags & mask));
    update_window(vm, &[args[0], value], &["flags"])
}
