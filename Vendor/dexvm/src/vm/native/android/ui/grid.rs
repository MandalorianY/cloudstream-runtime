//! Headless grid intrinsic measurement. Sparse tracks avoid count-sized allocations.
use super::*;
use widget_state::{read, store};
use JValue::{Int, Null};
const AUTO: i32 = i32::MIN;
const MARGINS: [&str; 4] = ["leftMargin", "topMargin", "rightMargin", "bottomMargin"];
pub(super) fn margins(vm: &mut Vm, a: &[JValue]) -> R {
    store(vm, &[a[0], Int(1)], "explicitMargins")?;
    for (field, &v) in MARGINS.iter().zip(&a[1..]) {
        store(vm, &[a[0], v], field)?;
    }
    Ok(Null)
}
pub(super) fn count(vm: &mut Vm, a: &[JValue], key: &str) -> R {
    if a.len() == 1 {
        return read(vm, a, key);
    }
    if a[1].as_int() < 0 && a[1] != Int(AUTO) {
        return Err(iae(vm, "negative grid count"));
    }
    store(vm, a, key)?;
    request_layout(vm, a)
}
pub(super) fn spec(vm: &mut Vm, a: &[JValue]) -> R {
    let span = a.get(1).copied().unwrap_or(Int(1));
    if span.as_int() < 1 || (a[0].as_int() < 0 && a[0] != Int(AUTO)) {
        return Err(iae(vm, "invalid grid span"));
    }
    let obj = opaque_object(vm, "Landroid/widget/GridLayout$Spec;")?;
    store(vm, &[obj, a[0]], "start")?;
    store(vm, &[obj, span], "span")?;
    if let Some(&v) = a.get(2) {
        store(vm, &[obj, v], "weight")?;
    }
    Ok(obj)
}
pub(super) fn params(vm: &mut Vm, a: &[JValue]) -> R {
    layout_params(vm, &[a[0], Int(-2), Int(-2)])?;
    for (i, key) in ["rowSpec", "columnSpec"].iter().enumerate() {
        let v = if a.len() == 1 {
            spec(vm, &[Int(AUTO)])?
        } else {
            a[i + 1]
        };
        store(vm, &[a[0], v], key)?;
    }
    Ok(Null)
}
pub(super) fn grid_measure(vm: &mut Vm, a: &[JValue]) -> R {
    let vertical = read(vm, a, "orientation")?.as_int() == 1;
    let limit = read(vm, a, if vertical { "rows" } else { "columns" })?.as_int();
    let pad = properties(vm, a[0])?.padding;
    let align_bounds = !read(vm, a, "alignBounds")?.is_zero();
    let defaults = !read(vm, a, "defaultMargins")?.is_zero();
    let mut shared = [
        std::collections::BTreeMap::new(),
        std::collections::BTreeMap::new(),
    ];
    let mut tracks = [
        std::collections::BTreeMap::<i64, Vec<(i64, i32, [i32; 2])>>::new(),
        std::collections::BTreeMap::new(),
    ];
    for i in 0..child_count(vm, a)?.as_int() {
        let child = child_at(vm, &[a[0], Int(i)])?;
        if child.is_null_ref() || properties(vm, child)?.visibility == 8 {
            continue;
        }
        measure_child::<true>(vm, &[a[0], child, a[1], Int(0), a[2], Int(0)])?;
        let state = properties(vm, child)?;
        let lp = state.layout;
        let measured = state.measured;
        for axis in 0..2 {
            let mut pos = if limit > 0 {
                [i % limit, i / limit]
            } else {
                [i, 0]
            }[axis ^ usize::from(vertical)];
            let mut span = 1;
            let size = measured[axis] & 0xffffff;
            // The headless display uses an eight-pixel gap split across adjacent cells.
            let mut margins = [if defaults { 4 } else { 0 }; 2];
            if !lp.is_null_ref() {
                let explicit = vm
                    .instance_field(lp.as_obj(), "explicitMargins")
                    .is_some_and(|x| !x.is_zero());
                for (i, field) in [MARGINS[axis], MARGINS[axis + 2]].iter().enumerate() {
                    if let Some(value) = vm.instance_field(lp.as_obj(), field) {
                        if explicit || !value.is_zero() {
                            margins[i] = value.as_int();
                        }
                    }
                }
                if let Some(v) = vm.instance_field(lp.as_obj(), ["columnSpec", "rowSpec"][axis]) {
                    if !v.is_null_ref() {
                        span = read(vm, &[v], "span")?.as_int().max(1);
                        let start = read(vm, &[v], "start")?.as_int();
                        if start != AUTO {
                            pos = start;
                        }
                    }
                }
            }
            let start = i64::from(pos);
            if align_bounds {
                for (edge, line) in [start, start + i64::from(span)].into_iter().enumerate() {
                    let v = shared[axis].entry((line, edge)).or_insert(0);
                    *v = (*v).max(margins[edge]);
                }
            }
            tracks[axis]
                .entry(start + i64::from(span))
                .or_default()
                .push((start, size, margins));
        }
    }
    for (axis, map) in tracks.iter().enumerate() {
        // A cell constrains the distance between its start and end grid lines.
        // Visit end lines in order so spanning cells do not double count tracks.
        let mut lines = std::collections::BTreeMap::<i64, i32>::new();
        let mut extent = 0;
        for (&end, cells) in map {
            for &(start, size, margins) in cells {
                let [left, right] = if align_bounds {
                    [shared[axis][&(start, 0)], shared[axis][&(end, 1)]]
                } else {
                    margins
                };
                let size = size.saturating_add(left).saturating_add(right);
                let origin = lines.range(..=start).next_back().map_or(0, |(_, &x)| x);
                extent = extent.max(origin.saturating_add(size));
            }
            lines.insert(end, extent);
        }
        let size = extent
            .saturating_add(pad[axis])
            .saturating_add(pad[axis + 2])
            .max(properties(vm, a[0])?.minimum[axis]);
        let result = resolve_size(vm, &[Int(size), a[axis + 1], Int(0)])?;
        properties(vm, a[0])?.measured[axis] = result.as_int();
    }
    Ok(Null)
}
