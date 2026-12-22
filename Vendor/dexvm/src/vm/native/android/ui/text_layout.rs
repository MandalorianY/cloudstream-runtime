//! Snapshot explicit UTF-16 line boundaries. Rendering-dependent soft wraps
//! are deliberately not inferred from arbitrary pixel-to-character ratios.
use super::*;
use JValue::Int;

pub(super) fn snapshot(vm: &mut Vm, a: &[JValue]) -> R {
    let text = inv_virt(vm, a[0], "getText", "()Ljava/lang/CharSequence;", &[])?;
    let size = match widgets::text_size(vm, a)? {
        JValue::Float(f) if f > 0.0 => f,
        _ => 16.0,
    };
    let mut height = size;
    if let Some(state) = window_state(vm, a[0]) {
        let float = |v| match v {
            JValue::Float(f) => f,
            JValue::Int(i) => f32::from_bits(i as u32),
            _ => 0.0,
        };
        height = size * float(state.line_spacing[1]) + float(state.line_spacing[0]);
    }
    let mut lines = vec![Int((height.round() as i32).max(1)), Int(0)];
    let mut index = 0i32;
    let value = if let Some(value) = peek_str(vm, text) {
        value.to_owned()
    } else {
        let s = inv_virt(vm, text, "toString", "()Ljava/lang/String;", &[])?;
        jstr(vm, s)?
    };
    for unit in value.encode_utf16() {
        index = index.saturating_add(1);
        if unit == 10 {
            if lines.len() > 65536 {
                return Err(iae(vm, "text line limit"));
            }
            lines.push(Int(index));
        }
    }
    alloc(vm, "Landroid/text/Layout;", Native::List(lines))
}

pub(super) fn offset(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(vm,a[0]=>Native::List(lines));
    let offset = a[1].as_int().max(0);
    Ok(Int(lines[1..].partition_point(|v| v.as_int() <= offset)
        as i32
        - 1))
}
pub(super) fn count(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(vm,a[0]=>Native::List(lines));
    Ok(Int(lines.len() as i32 - 1))
}
pub(super) fn top(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(vm,a[0]=>Native::List(lines));
    let line = a[1].as_int();
    if line < 0 || line as usize >= lines.len() {
        return Err(iae(vm, "invalid line"));
    }
    Ok(Int(line.saturating_mul(lines[0].as_int())))
}
pub(super) fn height(vm: &mut Vm, a: &[JValue]) -> R {
    if !matches!(payload(vm, a[0]), Some(Native::List(_))) {
        return Ok(Int(0));
    }
    let n = count(vm, a)?;
    top(vm, &[a[0], n])
}
