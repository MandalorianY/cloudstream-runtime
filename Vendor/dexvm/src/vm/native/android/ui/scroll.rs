//! Synchronous guest scroll positions and viewport range calculations.
use super::*;
use JValue::{Int, Null};

fn position(vm: &mut Vm, view: JValue) -> Result<[i32; 2], NatErr> {
    Ok([
        inv_virt(vm, view, "getScrollX", "()I", &[])?.as_int(),
        inv_virt(vm, view, "getScrollY", "()I", &[])?.as_int(),
    ])
}
fn limit(vm: &mut Vm, view: JValue, axis: usize) -> Result<i32, NatErr> {
    let method = ["getWidth", "getHeight"][axis];
    let viewport = inv_virt(vm, view, method, "()I", &[])?.as_int();
    let Some(Native::AndroidView { children, .. }) = payload(vm, view) else {
        return Ok(0);
    };
    let children = children.clone();
    let pad = properties(vm, view)?.padding;
    let mut content = 0;
    for child in children {
        let edge = if let Some(bounds) = properties(vm, child)?.frame {
            bounds[axis + 2]
        } else {
            inv_virt(vm, child, method, "()I", &[])?
                .as_int()
                .saturating_add(pad[axis])
        };
        content = content.max(edge);
    }
    Ok(content
        .saturating_add(pad[axis + 2])
        .saturating_sub(viewport)
        .max(0))
}
pub(super) fn can<const AXIS: usize>(vm: &mut Vm, a: &[JValue]) -> R {
    let at = position(vm, a[0])?[AXIS];
    Ok(Int(if a[1].as_int() < 0 {
        at > 0
    } else {
        at < limit(vm, a[0], AXIS)?
    }
    .into()))
}
pub(super) fn by(vm: &mut Vm, a: &[JValue]) -> R {
    let [x, y] = position(vm, a[0])?;
    inv_virt(
        vm,
        a[0],
        "scrollTo",
        "(II)V",
        &[
            Int(x.saturating_add(a[1].as_int())),
            Int(y.saturating_add(a[2].as_int())),
        ],
    )
}
pub(super) fn to<const CLAMP: bool>(vm: &mut Vm, a: &[JValue]) -> R {
    let mut next = [a[1].as_int(), a[2].as_int()];
    if CLAMP {
        for (i, n) in next.iter_mut().enumerate() {
            *n = (*n).clamp(0, limit(vm, a[0], i)?);
        }
    }
    let p = properties(vm, a[0])?;
    let old = p.scroll;
    if old != next {
        p.scroll = next;
        let cb = p.scroll_listener;
        if !cb.is_null_ref() {
            inv_virt(
                vm,
                cb,
                "onScrollChange",
                "(Landroid/view/View;IIII)V",
                &[a[0], Int(next[0]), Int(next[1]), Int(old[0]), Int(old[1])],
            )?;
        }
    }
    Ok(Null)
}
pub(super) fn full(vm: &mut Vm, a: &[JValue]) -> R {
    let target = match a[1].as_int() {
        33 => 0,
        130 => limit(vm, a[0], 1)?,
        _ => return Ok(Int(0)),
    };
    let [x, y] = position(vm, a[0])?;
    if y == target {
        return Ok(Int(0));
    }
    inv_virt(vm, a[0], "scrollTo", "(II)V", &[Int(x), Int(target)])?;
    Ok(Int(1))
}
pub(super) fn offset(vm: &mut Vm, a: &[JValue]) -> R {
    let mut node = a[1];
    let mut delta = [0i32; 2];
    for _ in 0..256 {
        if node == a[0] {
            if a[2].is_null_ref() {
                return Err(npe(vm));
            }
            for (i, name) in ["left", "top", "right", "bottom"].iter().enumerate() {
                let value = widget_state::read(vm, &a[2..], name)?
                    .as_int()
                    .saturating_add(delta[i % 2]);
                widget_state::store(vm, &[a[2], Int(value)], name)?;
            }
            return Ok(Null);
        }
        if node.is_null_ref() {
            break;
        }
        let p = properties(vm, node)?;
        let frame = p.frame.unwrap_or_default();
        for i in 0..2 {
            delta[i] = delta[i]
                .saturating_add(frame[i])
                .saturating_sub(p.scroll[i]);
        }
        node = parent_of(vm, node);
    }
    Err(iae(vm, "not a descendant of this view"))
}

pub(super) fn visible(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].is_null_ref() {
        return Err(npe(vm));
    }
    let mut node = a[0];
    let mut rect = [
        0,
        0,
        dimension::<true>(vm, a)?.as_int(),
        dimension::<false>(vm, a)?.as_int(),
    ];
    for _ in 0..256 {
        let p = properties(vm, node)?;
        if p.visibility != 0 || rect[2] <= rect[0] || rect[3] <= rect[1] {
            return Ok(Int(0));
        }
        let origin = p.frame.unwrap_or_default();
        let parent = parent_of(vm, node);
        if parent.is_null_ref() {
            inv_virt(vm, a[1], "set", "(IIII)V", &rect.map(Int))?;
            return Ok(Int(1));
        }
        let p = properties(vm, parent)?;
        let scroll = p.scroll;
        let clip = p.clip_children;
        for i in 0..4 {
            rect[i] = rect[i]
                .saturating_add(origin[i % 2])
                .saturating_sub(scroll[i % 2]);
        }
        if clip {
            rect[0] = rect[0].max(0);
            rect[1] = rect[1].max(0);
            rect[2] = rect[2].min(dimension::<true>(vm, &[parent])?.as_int());
            rect[3] = rect[3].min(dimension::<false>(vm, &[parent])?.as_int());
        }
        node = parent;
    }
    Err(iae(vm, "visible rectangle hierarchy limit"))
}

/// Synchronous headless equivalent for both immediate and animated requests.
/// Walk in child coordinates, recomputing offsets after each scrolled ancestor.
pub(super) fn reveal(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].is_null_ref() {
        return Err(npe(vm));
    }
    let mut rect = [0i32; 4];
    for (i, key) in ["left", "top", "right", "bottom"].iter().enumerate() {
        rect[i] = widget_state::read(vm, &a[1..], key)?.as_int();
    }
    if rect[0] >= rect[2] || rect[1] >= rect[3] {
        return Ok(Int(0));
    }
    let mut moved = false;
    let mut child = a[0];
    for _ in 0..256 {
        let parent = parent_of(vm, child);
        if parent.is_null_ref() {
            return Ok(Int(i32::from(moved)));
        }
        let p = properties(vm, child)?;
        let frame = p.frame.unwrap_or_default();
        for (i, v) in rect.iter_mut().enumerate() {
            *v = v
                .saturating_add(frame[i % 2])
                .saturating_sub(p.scroll[i % 2]);
        }
        let class = vm.arena.objects[parent.as_obj() as usize].class;
        for (name, axis) in [
            ("Landroid/widget/HorizontalScrollView;", 0),
            ("Landroid/widget/ScrollView;", 1),
            ("Landroidx/core/widget/NestedScrollView;", 1),
        ] {
            let base = vm.ensure_class_by_desc(name).map_err(NatErr::Fatal)?;
            if !vm.is_assignable(class, base).map_err(NatErr::Fatal)? {
                continue;
            }
            let extent =
                inv_virt(vm, parent, ["getWidth", "getHeight"][axis], "()I", &[])?.as_int();
            if extent <= 0 {
                break;
            }
            let mut at = position(vm, parent)?;
            let old = at[axis];
            let end = old.saturating_add(extent);
            let low = rect[axis];
            let high = rect[axis + 2];
            let next = if high > end && low > old {
                low.min(high.saturating_sub(extent))
            } else if low < old && high < end {
                low.max(high.saturating_sub(extent))
            } else {
                break;
            };
            at[axis] = next.clamp(0, limit(vm, parent, axis)?);
            if at[axis] != old {
                inv_virt(vm, parent, "scrollTo", "(II)V", &at.map(Int))?;
                moved |= position(vm, parent)?[axis] != old;
            }
            break;
        }
        child = parent;
    }
    Err(iae(vm, "view tree limit"))
}
