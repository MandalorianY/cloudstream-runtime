//! Convert rounded contours into the same bounded path commands consumed by
//! PathMeasure, transforms, clipping and draws. Corners are TL, TR, BR, BL.
use super::*;

pub(super) fn commands(
    [l, t, r, b]: [f32; 4],
    mut radii: [f32; 8],
    reverse: bool,
) -> [[f32; 7]; 10] {
    for pair in radii.chunks_exact_mut(2) {
        if pair[0] <= 0. || pair[1] <= 0. {
            pair.fill(0.);
        }
    }
    // A single factor avoids overlapping adjacent corners while preserving
    // the original x:y ratios, even for asymmetric radii.
    let mut scale = 1.0_f32;
    for (length, sum) in [
        (r - l, radii[0] + radii[2]),
        (r - l, radii[6] + radii[4]),
        (b - t, radii[1] + radii[7]),
        (b - t, radii[3] + radii[5]),
    ] {
        if sum > length && sum > 0. {
            scale = scale.min(length / sum);
        }
    }
    let [ax, ay, bx, by, cx, cy, dx, dy] = radii.map(|v| v * scale);
    // Straight segments and cubic quarter ellipses, starting on the top edge.
    let k = 1. - 0.5522848;
    let segments = [
        [1., r - bx, t, 0., 0., 0., 0.],
        [4., r - k * bx, t, r, t + k * by, r, t + by],
        [1., r, b - cy, 0., 0., 0., 0.],
        [4., r, b - k * cy, r - k * cx, b, r - cx, b],
        [1., l + dx, b, 0., 0., 0., 0.],
        [4., l + k * dx, b, l, b - k * dy, l, b - dy],
        [1., l, t + ay, 0., 0., 0., 0.],
        [4., l, t + k * ay, l + k * ax, t, l + ax, t],
    ];
    let mut rows = [[0.; 7]; 10];
    rows[0] = [0., l + ax, t, 0., 0., 0., 0.];
    if reverse {
        let (mut x, mut y) = (l + ax, t);
        for (i, [op, u, v, s, q, tx, ty]) in segments.into_iter().enumerate() {
            if op == 1. {
                rows[8 - i] = [1., x, y, 0., 0., 0., 0.];
                (x, y) = (u, v);
            } else {
                rows[8 - i] = [4., s, q, u, v, x, y];
                (x, y) = (tx, ty);
            }
        }
    } else {
        rows[1..9].copy_from_slice(&segments);
    }
    rows[9][0] = 3.;
    rows
}

pub(super) fn append(vm: &mut Vm, a: &[JValue]) -> R {
    let (rect, radii, direction) = match a {
        [_, rect, x, y, dir] => {
            if rect.is_null_ref() {
                return Err(npe(vm));
            }
            let (x, y) = (float_of(vm, *x), float_of(vm, *y));
            (bounds(vm, *rect), [x, y, x, y, x, y, x, y], *dir)
        }
        [_, l, t, r, b, values, dir] => {
            require_payload!(vm, *values => Native::Array(ArrayData::Float(values)));
            let Some(radii) = values.first_chunk::<8>() else {
                return Err(aioobe(vm, 7, values.len() as i32));
            };
            ([*l, *t, *r, *b].map(|v| float_of(vm, v)), *radii, *dir)
        }
        _ => return Err(iae(vm, "invalid rounded path arguments")),
    };
    let reverse = ordinal(vm, direction)? == 1;
    if rect
        .iter()
        .chain(&radii)
        .any(|x| !x.is_finite() || x.abs() > 1e6)
    {
        return Err(iae(vm, "invalid rounded path coordinates"));
    }
    if rect[0] >= rect[2] || rect[1] >= rect[3] {
        return Ok(JValue::Null);
    }
    let rows = commands(rect, radii, reverse);
    require_payload!(mut vm, a[0] => Native::GraphicsPath(items));
    if items.len() + rows.len() > 4096 || !rows.iter().all(valid_command) {
        return Err(iae(vm, "invalid or excessive path"));
    }
    items.extend(rows);
    vm.arena.update_payload_size(a[0].as_obj());
    Ok(JValue::Null)
}
