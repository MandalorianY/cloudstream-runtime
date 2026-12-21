//! Renderer-facing drawable, layer, gradient, and color registration.
use super::*;

fn color(vm: &mut Vm, a: &[JValue]) -> R {
    let hex = text(vm, a[0]);
    Ok(JValue::Int(
        u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0) as i32,
    ))
}
pub(super) fn install_background(vm: &mut Vm) -> Result<(), String> {
    register_methods(vm, "Landroid/view/View;", true, &[
        ("setBackgroundResource", "(I)V", |vm, a| {
            set(vm, a[0], "backgroundResource", a[1]);
            set(vm, a[0], "background", JValue::Null);
            Ok(JValue::Null)
        }),
        ("setRotation", "(F)V", |vm, a| {
            set(vm, a[0], "rotation", a[1]);
            Ok(JValue::Null)
        }),
        ("getRotation", "()F", |vm, a| {
            let value = get(vm, a[0], "rotation");
            Ok(if value.is_null_ref() {
                JValue::Float(0.0)
            } else {
                value
            })
        }),
    ])?;
    for class in [
        "Landroid/widget/Switch;",
        "Landroidx/appcompat/widget/SwitchCompat;",
    ] {
        register_methods(vm, class, true, &[
            ("setShowText", "(Z)V", |vm, a| {
                set(vm, a[0], "showText", a[1]);
                Ok(JValue::Null)
            }),
            ("getShowText", "()Z", |vm, a| {
                let value = get(vm, a[0], "showText");
                Ok(if value.is_null_ref() {
                    JValue::Int(1)
                } else {
                    value
                })
            }),
            ("setSwitchMinWidth", "(I)V", |vm, a| {
                set(vm, a[0], "switchMinWidth", a[1]);
                Ok(JValue::Null)
            }),
            ("getSwitchMinWidth", "()I", |vm, a| {
                Ok(JValue::Int(get(vm, a[0], "switchMinWidth").as_int()))
            }),
            ("setTrackTintList", "(Landroid/content/res/ColorStateList;)V", |vm, a| {
                set(vm, a[0], "trackTint", a[1]);
                Ok(JValue::Null)
            }),
            ("setThumbTintList", "(Landroid/content/res/ColorStateList;)V", |vm, a| {
                set(vm, a[0], "thumbTint", a[1]);
                Ok(JValue::Null)
            }),
        ])?;
    }
    install_colors(vm)?;
    register(
        vm,
        "Landroid/view/View;",
        "requestFocus",
        "()Z",
        true,
        focused,
    )?;
    Ok(())
}

pub(super) fn install_images(vm: &mut Vm) -> Result<(), String> {
    install_layers(vm)?;
    for (class, name, sig) in [
        (
            "Landroid/widget/ImageView;",
            "setScaleType",
            "(Landroid/widget/ImageView$ScaleType;)V",
        ),
        (
            "Landroid/widget/ImageView;",
            "setImageBitmap",
            "(Landroid/graphics/Bitmap;)V",
        ),
        (
            "Landroid/widget/ImageView;",
            "setImageDrawable",
            "(Landroid/graphics/drawable/Drawable;)V",
        ),
        ("Landroid/view/ViewOutlineProvider;", "<init>", "()V"),
    ] {
        register(vm, class, name, sig, true, noop)?;
    }
    install_drawable_styles(vm)?;
    Ok(())
}

pub(in crate::custom_settings) fn install_drawable_styles(vm: &mut Vm) -> Result<(), String> {
    install_gradients(vm)?;
    for (class, name, sig) in [
        (
            "Landroid/graphics/drawable/ColorDrawable;",
            "<init>",
            "(I)V",
        ),
        (
            "Landroid/graphics/drawable/GradientDrawable;",
            "<init>",
            "()V",
        ),
        (
            "Landroid/graphics/drawable/GradientDrawable;",
            "setShape",
            "(I)V",
        ),
        (
            "Landroid/graphics/drawable/GradientDrawable;",
            "setColor",
            "(I)V",
        ),
        (
            "Landroid/graphics/drawable/GradientDrawable;",
            "setCornerRadius",
            "(F)V",
        ),
        (
            "Landroid/graphics/drawable/GradientDrawable;",
            "setStroke",
            "(II)V",
        ),
    ] {
        register(vm, class, name, sig, true, noop)?;
    }
    Ok(())
}

fn install_gradients(vm: &mut Vm) -> Result<(), String> {
    let class = "Landroid/graphics/drawable/GradientDrawable;";
    register(
        vm,
        class,
        "<init>",
        "(Landroid/graphics/drawable/GradientDrawable$Orientation;[I)V",
        true,
        |vm, a| {
            set(vm, a[0], "orientation", a[1]);
            set(vm, a[0], "colors", a[2]);
            Ok(JValue::Null)
        },
    )?;
    macro_rules! property {
        ($name:literal, $setter:literal, $getter:literal, $ty:literal) => {
            register_methods(vm, class, true, &[
                ($setter, concat!("(", $ty, ")V"), |vm, a| {
                    set(vm, a[0], $name, a[1]);
                    Ok(JValue::Null)
                }),
                ($getter, concat!("()", $ty), |vm, a| {
                    Ok(get(vm, a[0], $name))
                }),
            ])?;
        };
    }
    property!("colors", "setColors", "getColors", "[I");
    property!("radii", "setCornerRadii", "getCornerRadii", "[F");
    property!(
        "orientation",
        "setOrientation",
        "getOrientation",
        "Landroid/graphics/drawable/GradientDrawable$Orientation;"
    );
    register(vm, class, "setAlpha", "(I)V", true, |vm, a| {
        set(vm, a[0], "alpha", a[1]);
        Ok(JValue::Null)
    })?;
    register(vm, class, "getAlpha", "()I", true, |vm, a| {
        Ok(match get(vm, a[0], "alpha") {
            value @ JValue::Int(_) => value,
            _ => JValue::Int(255),
        })
    })
}

fn install_layers(vm: &mut Vm) -> Result<(), String> {
    const LAYER: &str = "Landroid/graphics/drawable/LayerDrawable;";
    register_methods(vm, LAYER, true, &[
        ("<init>", "([Landroid/graphics/drawable/Drawable;)V", |vm, a| {
            let values = list(vm, a[1]);
            if values.len() > 256 {
                return Err(failure(vm, "drawable layer limit"));
            }
            let items = array(vm, values)?;
            set(vm, a[0], "layers", items);
            Ok(JValue::Null)
        }),
        ("getNumberOfLayers", "()I", |vm, a| {
            Ok(JValue::Int(list(vm, get(vm, a[0], "layers")).len() as i32))
        }),
    ])?;
    fn index(vm: &mut Vm, a: &[JValue]) -> Result<usize, NatErr> {
        let i = a[1].as_int() as usize;
        if i >= list(vm, get(vm, a[0], "layers")).len() {
            return Err(failure(vm, "drawable layer index"));
        }
        Ok(i)
    }
    register_methods(vm, LAYER, true, &[
        ("getDrawable", "(I)Landroid/graphics/drawable/Drawable;", |vm, a| {
            let i = index(vm, a)?;
            Ok(list(vm, get(vm, a[0], "layers"))[i])
        }),
        ("setLayerInset", "(IIIII)V", |vm, a| {
            let i = index(vm, a)?;
            for (edge, value) in ["InsetLeft", "InsetTop", "InsetRight", "InsetBottom"]
                .iter()
                .zip(&a[2..])
            {
                set(vm, a[0], &format!("{i}:{edge}"), *value);
            }
            Ok(JValue::Null)
        }),
    ])?;
    macro_rules! field {
        ($name:literal,$default:expr) => {
            register_methods(vm, LAYER, true, &[
                (concat!("setLayer", $name), "(II)V", |vm, a| {
                    let i = index(vm, a)?;
                    set(vm, a[0], &format!("{i}:{}", $name), a[2]);
                    Ok(JValue::Null)
                }),
                (concat!("getLayer", $name), "(I)I", |vm, a| {
                    let i = index(vm, a)?;
                    Ok(match get(vm, a[0], &format!("{i}:{}", $name)) {
                        JValue::Null => JValue::Int($default),
                        v => v,
                    })
                }),
            ])?;
        };
    }
    field!("InsetLeft", 0);
    field!("InsetRight", 0);
    field!("InsetTop", 0);
    field!("InsetBottom", 0);
    field!("Width", -1);
    field!("Height", -1);
    field!("Gravity", 0);
    Ok(())
}

pub(in crate::custom_settings) fn install_colors(vm: &mut Vm) -> Result<(), String> {
    register_methods(vm, "Landroidx/core/graphics/ColorUtils;", false, &[
        ("blendARGB", "(IIF)I", |vm, a| {
            let ratio = match a[2] {
                JValue::Float(value) => value,
                JValue::Int(bits) => f32::from_bits(bits as u32),
                _ => return Err(failure(vm, "invalid color ratio")),
            };
            let mut color = 0;
            for shift in [0, 8, 16, 24] {
                let left = ((a[0].as_int() >> shift) & 255) as f32;
                let right = ((a[1].as_int() >> shift) & 255) as f32;
                color |= ((left * (1.0 - ratio) + right * ratio) as i32) << shift;
            }
            Ok(JValue::Int(color))
        }),
        ("setAlphaComponent", "(II)I", |vm, a| {
            let alpha = a[1].as_int();
            if !(0..=255).contains(&alpha) {
                return Err(NatErr::Throw(vm.throwable_of(
                    "Ljava/lang/IllegalArgumentException;", "alpha must be between 0 and 255",
                )));
            }
            Ok(JValue::Int((a[0].as_int() & 0x00ff_ffff) | (alpha << 24)))
        }),
    ])?;
    register_methods(vm, "Landroid/graphics/Color;", false, &[
        ("parseColor", "(Ljava/lang/String;)I", color),
        ("rgb", "(III)I", |_, a| {
            Ok(JValue::Int(
                -16777216 | a[0].as_int() << 16 | a[1].as_int() << 8 | a[2].as_int(),
            ))
        }),
        ("argb", "(IIII)I", |_, a| {
            Ok(JValue::Int(
                a[0].as_int() << 24 | a[1].as_int() << 16 | a[2].as_int() << 8 | a[3].as_int(),
            ))
        }),
    ])?;
    for (name, f) in [
        (
            "alpha",
            (|_, a: &[JValue]| Ok(JValue::Int(a[0].as_int() >> 24 & 0xff)))
                as fn(&mut Vm, &[JValue]) -> R,
        ),
        ("red", |_, a: &[JValue]| {
            Ok(JValue::Int(a[0].as_int() >> 16 & 0xff))
        }),
        ("green", |_, a: &[JValue]| {
            Ok(JValue::Int(a[0].as_int() >> 8 & 0xff))
        }),
        ("blue", |_, a: &[JValue]| {
            Ok(JValue::Int(a[0].as_int() & 0xff))
        }),
    ] {
        register(vm, "Landroid/graphics/Color;", name, "(I)I", false, f)?;
    }
    Ok(())
}
