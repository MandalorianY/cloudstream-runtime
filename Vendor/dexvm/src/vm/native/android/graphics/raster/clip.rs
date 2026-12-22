//! Device-space, aliased Canvas clips. An immutable bit per pixel in a guest
//! array lets saved states share a mask and accounts for it against VM limits.
use super::*;

pub(super) fn contains(mask: Option<&[i32]>, index: usize) -> bool {
    mask.is_none_or(|words| words[index / 32] & (1 << (index % 32)) != 0)
}

pub(super) fn mask(vm: &Vm, id: Option<u32>) -> Option<&[i32]> {
    match payload(vm, JValue::Obj(id?)) {
        Some(Native::Array(ArrayData::Int(words))) => Some(words),
        _ => None,
    }
}

pub(super) fn intersect(vm: &mut Vm, args: &[JValue]) -> R {
    let (bitmap, transform, old) = require_payload!(vm, args[0] =>
        Native::Canvas { bitmap, transform, clip, .. } => (*bitmap, *transform, *clip));
    let (w, h, size) = require_payload!(vm, JValue::Obj(bitmap) =>
        Native::Bitmap { width, height, pixels } => (*width, *height, pixels.len()));
    if w <= 0 || h <= 0 || w as usize * h as usize != size {
        return Err(iae(vm, "invalid destination bitmap"));
    }
    let mut builder = PathBuilder::new();
    require_payload!(vm, args[1] => Native::GraphicsPath(items));
    emit(&mut builder, items);
    let path = builder.finish();
    let [a, b, c, d, e, f] = transform;
    let tx = Transform::new(a, b, c, d, e, f);
    let Some([l, t, r, bottom]) = extent(&path, tx, 0.) else {
        return Err(iae(vm, "invalid clip coordinates"));
    };
    let count = size.div_ceil(32);
    vm.check_array_allocation("I", count).map_err(nat_fatal)?;
    let mut words = vec![0_i32; count];
    let white = Source::Solid(SolidSource {
        a: 255,
        r: 255,
        g: 255,
        b: 255,
    });
    let options = DrawOptions {
        antialias: AntialiasMode::None,
        ..Default::default()
    };
    let mut tile = vec![0u32; 128 * 128];
    for top in (t.max(0)..h.min(bottom)).step_by(128) {
        for left in (l.max(0)..w.min(r)).step_by(128) {
            vm.check_coroutine_deadlines()?;
            let (tw, th) = ((w.min(r) - left).min(128), (h.min(bottom) - top).min(128));
            let data = &mut tile[..(tw * th) as usize];
            data.fill(0);
            let mut draw = DrawTarget::from_backing(tw, th, &mut *data);
            draw.set_transform(
                &tx.then_translate(raqote::Vector::new(-(left as f32), -(top as f32))),
            );
            draw.fill(&path, &white, &options);
            let previous = mask(vm, old);
            for (i, &sample) in data.iter().enumerate() {
                let x = left + i as i32 % tw;
                let y = top + i as i32 / tw;
                let offset = y as usize * w as usize + x as usize;
                if sample != 0 && contains(previous, offset) {
                    words[offset / 32] |= 1 << (offset % 32);
                }
            }
        }
    }
    let nonempty = words.iter().any(|&v| v != 0);
    let id = alloc_arr(vm, "I", count, || ArrayData::Int(words))?;
    require_payload!(mut vm, args[0] => Native::Canvas { clip, .. });
    *clip = Some(id.as_obj());
    Ok(JValue::Int(i32::from(nonempty)))
}
