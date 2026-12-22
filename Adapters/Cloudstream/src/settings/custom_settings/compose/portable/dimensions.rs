//! Preserve the ordered decoration chain separately from interactive properties.
//! A settings host need not have a pixel surface to construct these values.
use super::*;
use JValue::{Float, Int};

const MOD: &str = "Landroidx/compose/ui/Modifier;";
const ROUND: &str = "Landroidx/compose/foundation/shape/RoundedCornerShape;";
const PADDING: &str = "Landroidx/compose/foundation/layout/PaddingValues;";
const STROKE: &str = "Landroidx/compose/foundation/BorderStroke;";

pub(super) fn available(class: &str) -> bool {
    matches!(
        class,
        "foundation/layout/SizeKt;"
            | "foundation/layout/PaddingKt;"
            | "foundation/layout/PaddingValues;"
            | "foundation/BorderStrokeKt;"
            | "foundation/BorderStroke;"
            | "foundation/BackgroundKt;"
            | "foundation/BorderKt;"
            | "foundation/shape/RoundedCornerShapeKt;"
            | "foundation/shape/RoundedCornerShape;"
            | "ui/graphics/Shape;"
            | "ui/draw/ClipKt;"
    )
}

pub(super) fn binding(class: &str, name: &str, sig: &str) -> Option<Binding> {
    if !available(class) {
        return None;
    }
    match (class, name, sig) {
        (
            "foundation/shape/RoundedCornerShapeKt;",
            "getCircleShape",
            "()Landroidx/compose/foundation/shape/RoundedCornerShape;",
        ) => return Some((false, |vm, _| rounded(vm, &[Int(50)]))),
        (
            "foundation/shape/RoundedCornerShapeKt;",
            "RoundedCornerShape",
            "(I)Landroidx/compose/foundation/shape/RoundedCornerShape;",
        ) => return Some((false, rounded)),
        (
            "foundation/shape/RoundedCornerShapeKt;",
            "RoundedCornerShape-0680j_4",
            "(F)Landroidx/compose/foundation/shape/RoundedCornerShape;",
        ) => {
            return Some((false, |vm, a| {
                opaque(vm, ROUND).inspect(|&v| set(vm, v, "radiusDp", a[0]))
            }))
        }
        (
            "foundation/BorderStrokeKt;",
            "BorderStroke-cXLIe8U",
            "(FJ)Landroidx/compose/foundation/BorderStroke;",
        ) => return Some((false, stroke)),
        ("foundation/BorderStroke;", "getWidth-D9Ej5fM", "()F") => {
            return Some((true, |vm, a| Ok(get(vm, a[0], "width"))))
        }
        ("foundation/BorderStroke;", "getBrush", "()Landroidx/compose/ui/graphics/Brush;") => {
            return Some((true, |vm, a| Ok(get(vm, a[0], "brush"))))
        }
        (
            "foundation/layout/PaddingKt;",
            "PaddingValues-YgX7TsA",
            "(FF)Landroidx/compose/foundation/layout/PaddingValues;",
        ) => return Some((false, |vm, a| padding(vm, [a[0], a[1], a[0], a[1]]))),
        ("foundation/layout/PaddingValues;", "calculateTopPadding-D9Ej5fM", "()F") => {
            return Some((true, |vm, a| Ok(get(vm, a[0], "top"))))
        }
        ("foundation/layout/PaddingValues;", "calculateBottomPadding-D9Ej5fM", "()F") => {
            return Some((true, |vm, a| Ok(get(vm, a[0], "bottom"))))
        }
        _ => {}
    }
    let args = sig
        .strip_prefix('(')?
        .strip_prefix(MOD)?
        .strip_suffix(MOD)?
        .strip_suffix(')')?;
    let args = if name.ends_with("$default") {
        args.strip_suffix("ILjava/lang/Object;")?
    } else {
        args
    };
    match (class, name.trim_end_matches("$default"), args) {
        (
            "foundation/layout/SizeKt;",
            "size-3ABfNKs" | "height-3ABfNKs" | "width-3ABfNKs" | "fillMaxWidth",
            "F",
        )
        | (
            "foundation/layout/SizeKt;",
            "size-VpY3zN4" | "defaultMinSize-VpY3zN4" | "heightIn-VpY3zN4" | "widthIn-VpY3zN4",
            "FF",
        )
        | ("foundation/layout/PaddingKt;", "padding-3ABfNKs", "F")
        | ("foundation/layout/PaddingKt;", "padding-VpY3zN4", "FF")
        | ("foundation/layout/PaddingKt;", "padding-qDBjuR0", "FFFF")
        | (
            "foundation/BackgroundKt;",
            "background-bw27NRU",
            "JLandroidx/compose/ui/graphics/Shape;",
        )
        | (
            "foundation/BackgroundKt;",
            "background",
            "Landroidx/compose/ui/graphics/Brush;Landroidx/compose/ui/graphics/Shape;F",
        )
        | ("foundation/BorderKt;", "border-xT4_qwU", "FJLandroidx/compose/ui/graphics/Shape;")
        | ("ui/draw/ClipKt;", "clip", "Landroidx/compose/ui/graphics/Shape;") => {
            Some((false, decorate))
        }
        _ => None,
    }
}

fn rounded(vm: &mut Vm, a: &[JValue]) -> R {
    if !(0..=100).contains(&a[0].as_int()) {
        return Err(failure(vm, "corner percent outside 0..100"));
    }
    opaque(vm, ROUND).inspect(|&v| set(vm, v, "radiusPercent", a[0]))
}
fn stroke(vm: &mut Vm, a: &[JValue]) -> R {
    let brush = opaque(vm, "Landroidx/compose/ui/graphics/SolidColor;")?;
    set(vm, brush, "color", a[1]);
    let v = opaque(vm, STROKE)?;
    set(vm, v, "width", a[0]);
    set(vm, v, "brush", brush);
    Ok(v)
}
fn padding(vm: &mut Vm, edges: [JValue; 4]) -> R {
    let v = opaque(vm, PADDING)?;
    for (key, value) in ["start", "top", "end", "bottom"].into_iter().zip(edges) {
        set(vm, v, key, value)
    }
    Ok(v)
}
fn decorate(vm: &mut Vm, a: &[JValue]) -> R {
    let (_, name, _) = vm
        .native_method()
        .ok_or_else(|| failure(vm, "missing modifier"))?;
    let name = vm.str_of(name).to_owned();
    let mask = if name.ends_with("$default") {
        a[a.len() - 2].as_int()
    } else {
        0
    };
    let arg = |i: usize, default| {
        if mask & (1 << (i - 1)) != 0 {
            default
        } else {
            a[i]
        }
    };
    let v = dispatch(vm, a)?;
    set(vm, v, "outer", a[0]);
    let op = name
        .trim_end_matches("$default")
        .split('-')
        .next()
        .unwrap_or_default();
    string(vm, v, "decoration", op);
    let dp = |i| arg(i, Float(0.));
    match op {
        "padding" => {
            let edges = if name.starts_with("padding-q") {
                [dp(1), dp(2), dp(3), dp(4)]
            } else if name.starts_with("padding-V") {
                [dp(1), dp(2), dp(1), dp(2)]
            } else {
                [dp(1); 4]
            };
            let p = padding(vm, edges)?;
            set(vm, v, "padding", p)
        }
        "fillMaxWidth" => set(vm, v, "fraction", arg(1, Float(1.))),
        "size" => {
            set(vm, v, "width", dp(1));
            set(
                vm,
                v,
                "height",
                if name.starts_with("size-V") {
                    dp(2)
                } else {
                    dp(1)
                },
            )
        }
        "height" | "width" => set(vm, v, op, dp(1)),
        "defaultMinSize" | "heightIn" | "widthIn" => {
            let keys = if op == "heightIn" {
                ["minHeight", "maxHeight"]
            } else if op == "widthIn" {
                ["minWidth", "maxWidth"]
            } else {
                ["minWidth", "minHeight"]
            };
            for (i, key) in keys.into_iter().enumerate() {
                set(vm, v, key, arg(i + 1, Float(f32::NAN)))
            }
        }
        "background" => {
            let color = name.starts_with("background-");
            set(vm, v, if color { "color" } else { "brush" }, a[1]);
            set(vm, v, "shape", arg(2, JValue::Null));
            set(
                vm,
                v,
                "alpha",
                if color { Float(1.) } else { arg(3, Float(1.)) },
            );
        }
        "border" => {
            let b = stroke(vm, &a[1..3])?;
            set(vm, v, "border", b);
            set(vm, v, "shape", arg(3, JValue::Null))
        }
        "clip" => set(vm, v, "shape", a[1]),
        _ => return Err(failure(vm, "unknown decoration")),
    }
    Ok(v)
}
