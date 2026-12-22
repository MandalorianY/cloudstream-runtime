//! Guest-visible Android widget state, independent of host rendering.
use crate::vm::native::*;

const BAR: &str = "Landroid/widget/ProgressBar;";
const LAYERS: &str = "Landroid/graphics/drawable/LayerDrawable;";
const CLIP: &str = "Landroid/graphics/drawable/ClipDrawable;";
const TEXT: &str = "Landroid/widget/TextView;";
const STYLE: &str = "Landroid/text/style/StyleSpan;";
const WINDOW: &str = "Landroid/view/Window;";

pub(super) fn store(vm: &mut Vm, a: &[JValue], field: &str) -> R {
    if !vm.instance_field_set(a[0].as_obj(), field, a[1]) {
        return Err(npe(vm));
    }
    Ok(JValue::Null)
}
pub(super) fn read(vm: &mut Vm, a: &[JValue], field: &str) -> R {
    vm.instance_field(a[0].as_obj(), field)
        .ok_or_else(|| npe(vm))
}

fn max(vm: &mut Vm, a: &[JValue]) -> R {
    if read(vm, a, "maxSet")?.is_zero() {
        return Ok(JValue::Int(100));
    }
    read(vm, a, "maximum")
}

fn set_max(vm: &mut Vm, a: &[JValue]) -> R {
    let limit = a[1].as_int().max(0);
    store(vm, &[a[0], JValue::Int(limit)], "maximum")?;
    store(vm, &[a[0], JValue::Int(1)], "maxSet")?;
    let current = read(vm, a, "progress")?;
    set_progress(vm, &[a[0], current])
}

fn set_progress(vm: &mut Vm, a: &[JValue]) -> R {
    let value = a[1].as_int().clamp(0, max(vm, a)?.as_int());
    let value = JValue::Int(value);
    if read(vm, a, "progress")? == value {
        return Ok(JValue::Null);
    }
    store(vm, &[a[0], value], "progress")?;
    // Only SeekBar declares this listener. Programmatic updates are not touches.
    if let Some(listener) = vm
        .instance_field(a[0].as_obj(), "seekListener")
        .filter(|v| !v.is_null_ref())
    {
        inv_virt(
            vm,
            listener,
            "onProgressChanged",
            "(Landroid/widget/SeekBar;IZ)V",
            &[a[0], value, JValue::Int(0)],
        )?;
    }
    Ok(JValue::Null)
}

fn layer_init(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(vm, a[1] => Native::Array(ArrayData::Obj(layers)));
    let len = layers.len();
    let layers = layers.clone();
    let copy = alloc_arr(vm, "Landroid/graphics/drawable/Drawable;", len, || {
        ArrayData::Obj(layers)
    })?;
    store(vm, &[a[0], copy], "layers")?;
    let ids = alloc_arr(vm, "I", len, || ArrayData::Int(vec![-1; len]))?;
    store(vm, &[a[0], ids], "ids")
}

fn layer_id(vm: &mut Vm, a: &[JValue]) -> R {
    let ids = read(vm, a, "ids")?;
    let index = a[1].as_int();
    require_payload!(mut vm, ids => Native::Array(ArrayData::Int(values)));
    let Some(value) = values.get_mut(index as usize) else {
        return Err(ioobe(vm, index));
    };
    if let Some(id) = a.get(2) {
        *value = id.as_int();
        return Ok(JValue::Null);
    }
    Ok(JValue::Int(*value))
}

// Pairs backed by declared guest fields, not host view properties.
macro_rules! widget_field {
    ($class:expr, $set:literal, $get:literal, $ty:literal, $field:literal) => {
        &[
            ne!($class, $set, concat!("(", $ty, ")V"), true, |vm, a| store(
                vm, a, $field
            )),
            ne!($class, $get, concat!("()", $ty), true, |vm, a| read(
                vm, a, $field
            )),
        ]
    };
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Landroid/content/Context;"] instance "startActivity" "(Landroid/content/Intent;)V" => super::context_wrapper_start_activity;
    ["Landroid/view/View;"]
        family widget_field ("setOnFocusChangeListener", "getOnFocusChangeListener", "Landroid/view/View$OnFocusChangeListener;", "focusListener");
    [WINDOW]
        family widget_field ("setElevation", "getElevation", "F", "elevation");
    ["Lcom/google/android/material/button/MaterialButton;"]
        instance "setInsetTop" "(I)V" => |vm,a| store(vm,a,"materialInsetTop");
        instance "getInsetTop" "()I" => |vm,a| read(vm,a,"materialInsetTop");
        instance "setInsetBottom" "(I)V" => |vm,a| store(vm,a,"materialInsetBottom");
        instance "getInsetBottom" "()I" => |vm,a| read(vm,a,"materialInsetBottom");
        instance "setCornerRadius" "(I)V" => |vm,a| store(vm,a,"materialCornerRadius");
        instance "getCornerRadius" "()I" => |vm,a| read(vm,a,"materialCornerRadius");
        instance "setStrokeWidth" "(I)V" => |vm,a| store(vm,a,"materialStrokeWidth");
        instance "getStrokeWidth" "()I" => |vm,a| read(vm,a,"materialStrokeWidth");
        instance "setBackgroundTintList" "(Landroid/content/res/ColorStateList;)V" => |vm,a| store(vm,a,"materialBackgroundTintList");
        instance "getBackgroundTintList" "()Landroid/content/res/ColorStateList;" => |vm,a| read(vm,a,"materialBackgroundTintList");
        instance "setRippleColor" "(Landroid/content/res/ColorStateList;)V" => |vm,a| store(vm,a,"materialRippleColor");
        instance "getRippleColor" "()Landroid/content/res/ColorStateList;" => |vm,a| read(vm,a,"materialRippleColor");
        instance "setStrokeColor" "(Landroid/content/res/ColorStateList;)V" => |vm,a| store(vm,a,"materialStrokeColor");
        instance "getStrokeColor" "()Landroid/content/res/ColorStateList;" => |vm,a| read(vm,a,"materialStrokeColor");
    ["Landroidx/appcompat/widget/ButtonBarLayout;"]
        instance "setAllowStacking" "(Z)V" => |vm,a| {
            store(vm,a,"allowStacking")?;
            if a[1].is_zero() && !read(vm,a,"barOrientation")?.is_zero() {
                inv_virt(vm,a[0],"setOrientation","(I)V",&[JValue::Int(0)])?;
            }
            inv_virt(vm,a[0],"requestLayout","()V",&[])
        };
        instance "setGravity" "(I)V" => |vm,a| store(vm,a,"barGravity");
        instance "getGravity" "()I" => |vm,a| read(vm,a,"barGravity");
        instance "setOrientation" "(I)V" => |vm,a| store(vm,a,"barOrientation");
        instance "getOrientation" "()I" => |vm,a| read(vm,a,"barOrientation");
    ["Landroidx/core/view/accessibility/AccessibilityViewCommand$CommandArguments;"]
        instance "setBundle" "(Landroid/os/Bundle;)V" => |vm,a| store(vm,a,"argumentBundle");
    ["Landroid/widget/CompoundButton;"]
        family widget_field ("setButtonTintList", "getButtonTintList", "Landroid/content/res/ColorStateList;", "buttonTint");
    [TEXT]
        family widget_field ("setTextIsSelectable", "isTextSelectable", "Z", "textSelectable");
        family widget_field ("setMinHeight", "getMinHeight", "I", "minHeight");
        family widget_field ("setLetterSpacing", "getLetterSpacing", "F", "letterSpacing");
        family widget_field ("setEllipsize", "getEllipsize", "Landroid/text/TextUtils$TruncateAt;", "ellipsize");
    [STYLE]
        family widget_field ("<init>", "getStyle", "I", "style");
    [BAR]
        instance "getMax" "()I" => max;
        instance "setMax" "(I)V" => rooted_native!(set_max);
        instance "getProgress" "()I" => |vm, a| read(vm, a, "progress");
        instance "setProgress" "(I)V" => rooted_native!(set_progress);
        family widget_field ("setProgressDrawable", "getProgressDrawable", "Landroid/graphics/drawable/Drawable;", "progressDrawable");
    [LAYERS]
        instance "<init>" "([Landroid/graphics/drawable/Drawable;)V" => layer_init;
        instance "setId" "(II)V" => layer_id;
        instance "getId" "(I)I" => layer_id;
    [CLIP]
        instance "<init>" "(Landroid/graphics/drawable/Drawable;II)V" => |vm, a| {
            store(vm, a, "drawable")?;
            store(vm, &[a[0], a[2]], "gravity")?;
            store(vm, &[a[0], a[3]], "orientation")
        };
        instance "getDrawable" "()Landroid/graphics/drawable/Drawable;" => |vm, a| read(vm, a, "drawable");
};

#[test]
fn progress_clamps_and_layers_preserve_ids() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let bar = alloc(&mut vm, BAR, Native::Opaque).unwrap();
    let int = JValue::Int;
    set_progress(&mut vm, &[bar, int(101)]).unwrap();
    assert_eq!(read(&mut vm, &[bar], "progress").unwrap(), int(100));
    set_max(&mut vm, &[bar, int(42)]).unwrap();
    assert_eq!(read(&mut vm, &[bar], "progress").unwrap(), int(42));
    let layers = alloc(&mut vm, LAYERS, Native::Opaque).unwrap();
    let arr = alloc_arr(&mut vm, "Landroid/graphics/drawable/Drawable;", 1, || {
        ArrayData::Obj(vec![JValue::Null])
    })
    .unwrap();
    layer_init(&mut vm, &[layers, arr]).unwrap();
    layer_id(&mut vm, &[layers, int(0), int(17)]).unwrap();
    assert_eq!(layer_id(&mut vm, &[layers, int(0)]).unwrap(), int(17));
    assert!(layer_id(&mut vm, &[layers, int(-1)]).is_err());
}
