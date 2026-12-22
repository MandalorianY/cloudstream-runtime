//! Shared Android widget behavior; the settings adapter can replace the
//! backing paint or drawable without bypassing the corresponding callbacks.
use super::super::widget_state::{read, store};
use super::*;
use JValue::{Float, Int, Null};

pub(super) fn set_size(vm: &mut Vm, a: &[JValue]) -> R {
    let (unit, value) = match a {
        [_, value] => (2, *value),
        [_, unit, value] => (unit.as_int(), *value),
        _ => return Err(iae(vm, "invalid text size")),
    };
    let size = match value {
        Float(f) => f,
        Int(bits) => f32::from_bits(bits as u32),
        _ => return Err(iae(vm, "invalid text size")),
    };
    let scale = if unit == 0 {
        1.0
    } else {
        let metrics = resources_display_metrics(vm, a)?;
        let metric = |key, default| match vm.instance_field(metrics.as_obj(), key) {
            Some(Float(value)) if value > 0.0 => value,
            _ => default,
        };
        match unit {
            1 => metric("density", 1.0),
            2 => metric("scaledDensity", 1.0),
            3 => metric("xdpi", 160.0) / 72.0,
            4 => metric("xdpi", 160.0),
            5 => metric("xdpi", 160.0) / 25.4,
            _ => 0.0,
        }
    };
    let paint = text_paint(vm, a)?;
    inv_virt(vm, paint, "setTextSize", "(F)V", &[Float(size * scale)])
}

pub(super) fn text_paint(vm: &mut Vm, a: &[JValue]) -> R {
    let paint = read(vm, a, "textPaint")?;
    if !paint.is_null_ref() {
        return Ok(paint);
    }
    let paint = opaque_object(vm, "Landroid/text/TextPaint;")?;
    inv_virt(vm, paint, "<init>", "()V", &[])?;
    store(vm, &[a[0], paint], "textPaint")?;
    Ok(paint)
}

pub(super) fn paint_flags(vm: &mut Vm, a: &[JValue]) -> R {
    let paint = inv_virt(vm, a[0], "getPaint", "()Landroid/text/TextPaint;", &[])?;
    if let Some(flags) = a.get(1) {
        store(vm, &[paint, *flags], "flags")
    } else {
        read(vm, &[paint], "flags")
    }
}

pub(super) fn scale_type(vm: &mut Vm, a: &[JValue]) -> R {
    let scale = read(vm, a, "scaleType")?;
    if !scale.is_null_ref() {
        return Ok(scale);
    }
    let ty = vm.intern("Landroid/widget/ImageView$ScaleType;");
    let name = vm.intern("FIT_CENTER");
    vm.static_field_get(crate::vm::FieldRef {
        class_desc: ty,
        name,
        ty,
    })
    .map_err(nat_fatal)
}

pub(super) fn adjust_bounds(vm: &mut Vm, a: &[JValue]) -> R {
    store(vm, a, "adjustBounds")?;
    if !a[1].is_zero() {
        store(vm, &[a[0], Null], "scaleType")?;
    }
    Ok(Null)
}

pub(super) fn image_limit(vm: &mut Vm, a: &[JValue], key: &str, flag: &str) -> R {
    if a.len() > 1 {
        store(vm, a, key)?;
        store(vm, &[a[0], Int(1)], flag)
    } else if read(vm, a, flag)?.is_zero() {
        Ok(Int(i32::MAX))
    } else {
        read(vm, a, key)
    }
}

pub(super) fn set_bitmap(vm: &mut Vm, a: &[JValue]) -> R {
    let drawable = if a[1].is_null_ref() {
        Null
    } else {
        let d = opaque_object(vm, "Landroid/graphics/drawable/BitmapDrawable;")?;
        inv_virt(vm, d, "<init>", "(Landroid/graphics/Bitmap;)V", &[a[1]])?;
        d
    };
    inv_virt(
        vm,
        a[0],
        "setImageDrawable",
        "(Landroid/graphics/drawable/Drawable;)V",
        &[drawable],
    )
}

pub(super) fn set_checked(vm: &mut Vm, a: &[JValue]) -> R {
    if read(vm, a, "checked")? == a[1] {
        return Ok(Null);
    }
    store(vm, a, "checked")?;
    let listener = read(vm, a, "checkedListener")?;
    if listener.is_null_ref() || !read(vm, a, "broadcasting")?.is_zero() {
        return Ok(Null);
    }
    store(vm, &[a[0], Int(1)], "broadcasting")?;
    let result = inv_virt(
        vm,
        listener,
        "onCheckedChanged",
        "(Landroid/widget/CompoundButton;Z)V",
        a,
    );
    store(vm, &[a[0], Int(0)], "broadcasting")?;
    result
}

pub(super) fn toggle(vm: &mut Vm, a: &[JValue]) -> R {
    let checked = inv_virt(vm, a[0], "isChecked", "()Z", &[])?;
    inv_virt(
        vm,
        a[0],
        "setChecked",
        "(Z)V",
        &[Int(checked.is_zero().into())],
    )
}

pub(super) fn perform_check(vm: &mut Vm, a: &[JValue]) -> R {
    inv_virt(vm, a[0], "toggle", "()V", &[])?;
    inv_virt(vm, a[0], "callOnClick", "()Z", &[])
}

pub(super) fn text_size(vm: &mut Vm, a: &[JValue]) -> R {
    let paint = text_paint(vm, a)?;
    inv_virt(vm, paint, "getTextSize", "()F", &[])
}
