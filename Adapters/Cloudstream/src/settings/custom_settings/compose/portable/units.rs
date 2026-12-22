//! Compose packs sRGB ARGB into the upper word of a Color. Reject other
//! color spaces rather than misinterpreting their half-precision channels.
use super::*;

fn argb(vm: &mut Vm, value: JValue) -> Result<u32, NatErr> {
    match value {
        JValue::Long(bits) if bits as u32 == 0 => Ok((bits >> 32) as u32),
        _ => Err(failure(vm, "expected a packed sRGB color")),
    }
}

fn copy(vm: &mut Vm, a: &[JValue]) -> R {
    let source = argb(vm, a[0])?;
    let mask = a[5].as_int();
    let mut result = source;
    for (i, shift) in [24, 16, 8, 0].into_iter().enumerate() {
        if mask & (1 << i) != 0 {
            continue;
        }
        let component = match a[i + 1] {
            JValue::Float(f) => f,
            JValue::Int(i) => f32::from_bits(i as u32),
            _ => return Err(failure(vm, "invalid color component")),
        };
        let byte = (component.clamp(0., 1.) * 255.).round() as u32;
        result = (result & !(255 << shift)) | (byte << shift);
    }
    Ok(JValue::Long(i64::from(result) << 32))
}

fn luminance(vm: &mut Vm, a: &[JValue]) -> R {
    let value = argb(vm, a[0])?;
    let linear = |shift: u32| {
        let v = ((value >> shift) & 255) as f32 / 255.;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    Ok(JValue::Float(
        0.2126 * linear(16) + 0.7152 * linear(8) + 0.0722 * linear(0),
    ))
}

fn pack(vm: &mut Vm, a: &[JValue]) -> R {
    let JValue::Long(kind) = a[0] else {
        return Err(failure(vm, "invalid text unit"));
    };
    let bits = match a[1] {
        JValue::Float(v) => v.to_bits(),
        JValue::Int(i) => i as u32,
        _ => return Err(failure(vm, "invalid text size")),
    };
    Ok(JValue::Long(kind | i64::from(bits)))
}
fn arithmetic(vm: &mut Vm, a: &[JValue]) -> R {
    if !matches!(a[0],JValue::Long(bits) if bits & (0xff<<32)!=0) {
        return Err(failure(vm, "unspecified text unit"));
    }
    Ok(JValue::Null)
}

pub(super) fn binding(class: &str, name: &str, sig: &str) -> Option<Binding> {
    Some(match (class, name, sig) {
        ("ui/graphics/Color;", "copy-wmQWz5c$default", "(JFFFFILjava/lang/Object;)J") => {
            (false, copy)
        }
        ("ui/graphics/ColorKt;", "luminance-8_81llA", "(J)F") => (false, luminance),
        ("ui/graphics/ColorKt;", "toArgb-8_81llA", "(J)I") => {
            (false, |vm, a| Ok(JValue::Int(argb(vm, a[0])? as i32)))
        }
        ("ui/unit/TextUnit;", "getRawType-impl", "(J)J") => (false, |_, a| {
            Ok(JValue::Long(a[0].as_long() & (0xff_i64 << 32)))
        }),
        ("ui/unit/TextUnit;", "getValue-impl", "(J)F") => (false, |_, a| {
            Ok(JValue::Float(f32::from_bits(a[0].as_long() as u32)))
        }),
        ("ui/unit/TextUnitKt;", "pack", "(JF)J") => (false, pack),
        ("ui/unit/TextUnitKt;", "checkArithmetic--R2X_6o", "(J)V") => (false, arithmetic),
        _ => return None,
    })
}
