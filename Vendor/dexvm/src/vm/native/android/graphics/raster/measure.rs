//! Snapshot the first contour in a guest-accounted array of [distance, x, y].
//! A lookup interpolates along a flattened segment, never by Bézier parameter.
use super::*;

const MAX_POINTS: usize = 32768;

pub(super) fn point(vm: &mut Vm, a: &[JValue]) -> R {
    set(vm, a[0], "x", JValue::Float(float_of(vm, a[1])))?;
    set(vm, a[0], "y", JValue::Float(float_of(vm, a[2])))
}

fn push(samples: &mut Vec<f32>, x: f32, y: f32) -> Result<(), &'static str> {
    let d = match samples.last_chunk::<3>() {
        Some([d, u, v]) => {
            let next = d + (x - u).hypot(y - v);
            if next <= *d {
                return Ok(());
            }
            next
        }
        None => 0.,
    };
    if samples.len() >= MAX_POINTS * 3 || !d.is_finite() {
        return Err("invalid or excessive path measure");
    }
    samples.extend([d, x, y]);
    Ok(())
}

fn flatten(commands: &[[f32; 7]], closed: bool) -> Result<Vec<f32>, &'static str> {
    let mut samples = Vec::new();
    for &[op, x, y, u, v, tx, ty] in commands {
        let op = op as u8;
        if op == 0 {
            if samples.len() > 3 {
                break;
            }
            samples.clear();
            push(&mut samples, x, y)?;
            continue;
        }
        if samples.is_empty() {
            push(&mut samples, 0., 0.)?;
        }
        match op {
            1 => push(&mut samples, x, y)?,
            2 | 4 => {
                let mut curve = PathBuilder::new();
                let n = samples.len();
                curve.move_to(samples[n - 2], samples[n - 1]);
                if op == 2 {
                    curve.quad_to(x, y, u, v);
                } else {
                    curve.cubic_to(x, y, u, v, tx, ty);
                }
                for part in curve.finish().flatten(0.1).ops {
                    if let raqote::PathOp::LineTo(p) = part {
                        push(&mut samples, p.x, p.y)?;
                    }
                }
            }
            _ => {
                let (x, y) = (samples[1], samples[2]);
                push(&mut samples, x, y)?;
                break;
            }
        }
    }
    if closed && !samples.is_empty() {
        let (x, y) = (samples[1], samples[2]);
        push(&mut samples, x, y)?;
    }
    Ok(samples)
}

pub(super) fn bind(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].is_null_ref() {
        return set(vm, a[0], "samples", JValue::Null);
    }
    vm.execution.check().map_err(nat_fatal)?;
    require_payload!(vm, a[1] => Native::GraphicsPath(items));
    let samples = flatten(items, !a[2].is_zero()).map_err(|why| iae(vm, why))?;
    let array = alloc_arr(vm, "F", samples.len(), || ArrayData::Float(samples))?;
    set(vm, a[0], "samples", array)
}

fn samples(vm: &Vm, owner: JValue) -> &[f32] {
    match payload(vm, field(vm, owner, "samples")) {
        Some(Native::Array(ArrayData::Float(values))) if values.len() % 3 == 0 => values,
        _ => &[],
    }
}

pub(super) fn length(vm: &mut Vm, a: &[JValue]) -> R {
    Ok(JValue::Float(
        samples(vm, a[0]).last_chunk::<3>().map_or(0., |p| p[0]),
    ))
}

pub(super) fn position(vm: &mut Vm, a: &[JValue]) -> R {
    let distance = float_of(vm, a[1]);
    let points = samples(vm, a[0]).as_chunks::<3>().0;
    if points.len() < 2 || distance.is_nan() {
        return Ok(JValue::Int(0));
    }
    let index = points
        .partition_point(|p| p[0] < distance)
        .clamp(1, points.len() - 1);
    let [start, x, y] = points[index - 1];
    let [end, u, v] = points[index];
    let (dx, dy) = (u - x, v - y);
    let norm = dx.hypot(dy);
    if end <= start || norm == 0. || !norm.is_finite() {
        return Ok(JValue::Int(0));
    }
    let t = ((distance - start) / (end - start)).clamp(0., 1.);
    for &out in &a[2..4] {
        if !out.is_null_ref()
            && !matches!(payload(vm,out),Some(Native::Array(ArrayData::Float(values))) if values.len()>=2)
        {
            return Err(ioobe(vm, 1));
        }
    }
    for (out, pair) in [
        (a[2], [x + t * dx, y + t * dy]),
        (a[3], [dx / norm, dy / norm]),
    ] {
        if let Some(Native::Array(ArrayData::Float(values))) = payload_mut(vm, out) {
            values[..2].copy_from_slice(&pair);
        }
    }
    Ok(JValue::Int(1))
}
