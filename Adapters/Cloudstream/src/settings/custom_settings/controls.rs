//! Headless control state; guest callbacks see values independent of the renderer.
use super::*;

const GROUP: &str = "Landroid/widget/RadioGroup;";
const FACE: &str = "Landroid/graphics/Typeface;";
const TEXT: &str = "Landroid/widget/TextView;";

fn is_class(vm: &Vm, v: JValue, name: &str) -> bool {
    let JValue::Obj(id) = v else {
        return false;
    };
    let mut class = Some(vm.arena.objects[id as usize].class);
    for _ in 0..vm.classes.len() {
        let Some(c) = class else {
            break;
        };
        if vm.str_of(vm.classes[c as usize].descriptor) == name {
            return true;
        }
        class = vm.classes[c as usize].superclass;
    }
    false
}

fn selected(vm: &Vm, group: JValue) -> JValue {
    match get(vm, group, "selectedRadio") {
        id @ JValue::Int(_) => id,
        _ => JValue::Int(-1),
    }
}

pub(super) fn attach_radio(vm: &mut Vm, group: JValue, child: JValue) -> R {
    if !is_class(vm, group, GROUP) || !is_class(vm, child, "Landroid/widget/RadioButton;") {
        return Ok(JValue::Null);
    }
    let mut id = get(vm, child, "viewId");
    if matches!(id, JValue::Null | JValue::Int(-1)) {
        id = widgets::generated_id(vm, &[])?;
        set(vm, child, "viewId", id);
    }
    set(vm, child, "radioParent", group);
    if get(vm, child, "checked") == JValue::Int(1) {
        check(vm, group, id)?;
    }
    Ok(JValue::Null)
}

pub(super) fn detach_radios(vm: &mut Vm, group: JValue, children: &[JValue]) {
    for &child in children {
        if get(vm, child, "viewParent") == group {
            set(vm, child, "viewParent", JValue::Null);
        }
        if get(vm, child, "radioParent") == group {
            set(vm, child, "radioParent", JValue::Null);
            if get(vm, child, "viewId") == selected(vm, group) {
                set(vm, group, "selectedRadio", JValue::Int(-1));
            }
        }
    }
}

pub(super) fn select_radio(vm: &mut Vm, child: JValue, checked: JValue) -> Option<R> {
    let group = get(vm, child, "radioParent");
    if group.is_null_ref() {
        return None;
    }
    let id = get(vm, child, "viewId");
    if checked == JValue::Int(1) {
        return Some(check(vm, group, id));
    }
    if selected(vm, group) == id {
        return Some(check(vm, group, JValue::Int(-1)));
    }
    None
}

fn check(vm: &mut Vm, group: JValue, id: JValue) -> R {
    let old = selected(vm, group);
    if old == id {
        return Ok(JValue::Null);
    }
    let children = list(vm, get(vm, group, "children"));
    set(vm, group, "selectedRadio", id);
    for child in children {
        if get(vm, child, "radioParent") != group {
            continue;
        }
        let cid = get(vm, child, "viewId");
        if cid == old || cid == id {
            widgets::update_checked(vm, &[child, JValue::Int(i32::from(cid == id))])?;
            if selected(vm, group) != id {
                return Ok(JValue::Null);
            }
        }
    }
    invoke(
        vm,
        get(vm, group, "radioListener"),
        "onCheckedChanged",
        "(Landroid/widget/RadioGroup;I)V",
        vec![group, id],
    )?;
    Ok(JValue::Null)
}

fn create_face(vm: &mut Vm, args: &[JValue]) -> R {
    let face = allocate(vm, FACE)?;
    let family = if is_class(vm, args[0], FACE) {
        get(vm, args[0], "family")
    } else {
        args[0]
    };
    set(vm, face, "family", family);
    let style = match args[1] {
        value @ JValue::Int(0..=3) => value,
        _ => JValue::Int(0),
    };
    vm.instance_field_set(face.as_obj(), "style", style);
    Ok(face)
}

fn style(vm: &Vm, face: JValue) -> i32 {
    vm.instance_field(face.as_obj(), "style")
        .unwrap_or(JValue::Int(0))
        .as_int()
}

// Settings controls use maps; prompt widgets own a live view tree. Replacing
// the latter with a map discards its layout, parent and click callbacks.
fn store_face(vm: &mut Vm, view: JValue, face: JValue) {
    if let JValue::Obj(id) = view {
        if let Some(Native::AndroidView { properties, .. }) =
            &mut vm.arena.objects[id as usize].native
        {
            properties.typeface = face;
            return;
        }
    }
    set(vm, view, "typeface", face);
}

fn set_face(vm: &mut Vm, args: &[JValue]) -> R {
    let face = if args.len() == 3 {
        create_face(vm, &args[1..])?
    } else {
        args[1]
    };
    store_face(vm, args[0], face);
    Ok(JValue::Null)
}

fn dimension(unit: i32, value: JValue) -> JValue {
    // The headless display uses density=scaledDensity=1, 160 dpi.
    let f = match value {
        JValue::Float(f) => f,
        JValue::Int(i) => f32::from_bits(i as u32),
        _ => 0.0,
    };
    JValue::Float(
        f * match unit {
            0..=2 => 1.0,
            3 => 160.0 / 72.0,
            4 => 160.0,
            5 => 160.0 / 25.4,
            _ => 0.0,
        },
    )
}

fn set_size(vm: &mut Vm, args: &[JValue]) -> R {
    let size = if args.len() == 3 {
        dimension(args[1].as_int(), args[2])
    } else {
        dimension(2, args[1])
    };
    set(vm, args[0], "textSize", size);
    let paint = get(vm, args[0], "textPaint");
    if !paint.is_null_ref() {
        invoke(vm, paint, "setTextSize", "(F)V", vec![size])?;
    }
    Ok(JValue::Null)
}

pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    state_animator::install(vm)?;
    register(
        vm,
        "Landroid/view/View;",
        "refreshDrawableState",
        "()V",
        true,
        |vm, a| state_animator::refresh(vm, a[0]),
    )?;
    // The headless renderer has no haptic output. Android returns false when
    // feedback could not be performed, so never report an unobserved haptic.
    register(
        vm,
        "Landroid/view/View;",
        "performHapticFeedback",
        "(I)Z",
        true,
        |_, _| Ok(JValue::Int(0)),
    )?;
    for signature in ["(I)V", "(Landroid/graphics/ColorFilter;)V"] {
        register(
            vm,
            "Landroid/widget/ImageView;",
            "setColorFilter",
            signature,
            true,
            |vm, a| {
                set(vm, a[0], "colorFilter", a[1]);
                Ok(JValue::Null)
            },
        )?;
    }
    register(
        vm,
        "Landroid/widget/ImageView;",
        "clearColorFilter",
        "()V",
        true,
        |vm, a| {
            set(vm, a[0], "colorFilter", JValue::Null);
            Ok(JValue::Null)
        },
    )?;
    color_states::install(vm)?;
    register(
        vm,
        TEXT,
        "setTextColor",
        "(Landroid/content/res/ColorStateList;)V",
        true,
        |vm, a| {
            set(
                vm,
                a[0],
                "textColor",
                JValue::Int(get(vm, a[1], "defaultColor").as_int()),
            );
            Ok(JValue::Null)
        },
    )?;
    register(
        vm,
        "Landroidx/core/content/res/ResourcesCompat;",
        "getFont",
        "(Landroid/content/Context;I)Landroid/graphics/Typeface;",
        false,
        |vm, a| {
            let face = create_face(vm, &[JValue::Null, JValue::Int(0)])?;
            set(vm, face, "resourceId", a[1]);
            Ok(face)
        },
    )?;
    register(vm,"Landroid/graphics/drawable/RippleDrawable;","<init>","(Landroid/content/res/ColorStateList;Landroid/graphics/drawable/Drawable;Landroid/graphics/drawable/Drawable;)V",true,|vm,a|{
        set(vm,a[0],"colors",a[1]);set(vm,a[0],"content",a[2]);set(vm,a[0],"mask",a[3]);Ok(JValue::Null)
    })?;
    let states = "Landroid/graphics/drawable/StateListDrawable;";
    register(vm, states, "<init>", "()V", true, |vm, a| {
        set(vm, a[0], "states", JValue::Null);
        Ok(JValue::Null)
    })?;
    register(
        vm,
        states,
        "addState",
        "([ILandroid/graphics/drawable/Drawable;)V",
        true,
        |vm, a| {
            let mut states = list(vm, get(vm, a[0], "states"));
            if states.len() >= 256 {
                return Err(failure(vm, "drawable state limit"));
            }
            states.extend_from_slice(&a[1..3]);
            let values = array(vm, states)?;
            set(vm, a[0], "states", values);
            Ok(JValue::Null)
        },
    )?;
    register(vm, GROUP, "check", "(I)V", true, |vm, a| {
        check(vm, a[0], a[1])
    })?;
    register(vm, GROUP, "clearCheck", "()V", true, |vm, a| {
        check(vm, a[0], JValue::Int(-1))
    })?;
    register(
        vm,
        GROUP,
        "getCheckedRadioButtonId",
        "()I",
        true,
        |vm, a| Ok(selected(vm, a[0])),
    )?;
    register(
        vm,
        GROUP,
        "setOnCheckedChangeListener",
        "(Landroid/widget/RadioGroup$OnCheckedChangeListener;)V",
        true,
        |vm, a| {
            set(vm, a[0], "radioListener", a[1]);
            Ok(JValue::Null)
        },
    )?;
    install_typefaces(vm)?;
    for sig in ["(F)V", "(IF)V"] {
        register(vm, TEXT, "setTextSize", sig, true, set_size)?;
    }
    register(
        vm,
        TEXT,
        "getPaint",
        "()Landroid/text/TextPaint;",
        true,
        |vm, a| {
            let paint = get(vm, a[0], "textPaint");
            if !paint.is_null_ref() {
                return Ok(paint);
            }
            let paint = allocate(vm, "Landroid/text/TextPaint;")?;
            invoke(vm, paint, "<init>", "()V", vec![])?;
            set(vm, a[0], "textPaint", paint);
            let size = vm
                .invoke_virtual(a[0], "getTextSize", "()F")
                .map_err(NatErr::Fatal)?;
            invoke(vm, paint, "setTextSize", "(F)V", vec![size])?;
            Ok(paint)
        },
    )?;
    // Text shadows are visual only in the semantic settings tree.
    register(vm, TEXT, "setShadowLayer", "(FFFI)V", true, |_, _| {
        Ok(JValue::Null)
    })?;
    register(
        vm,
        "Landroid/text/TextPaint;",
        "clearShadowLayer",
        "()V",
        true,
        |_, _| Ok(JValue::Null),
    )?;
    register(vm, TEXT, "getTextSize", "()F", true, |vm, a| {
        Ok(match get(vm, a[0], "textSize") {
            f @ JValue::Float(_) => f,
            _ => JValue::Float(14.0),
        })
    })?;
    register(vm, TEXT, "setMinLines", "(I)V", true, |vm, a| {
        set(vm, a[0], "minLines", a[1]);
        Ok(JValue::Null)
    })?;
    register(vm, TEXT, "getMinLines", "()I", true, |vm, a| {
        Ok(JValue::Int(get(vm, a[0], "minLines").as_int()))
    })?;
    register(
        vm,
        "Landroid/util/TypedValue;",
        "applyDimension",
        "(IFLandroid/util/DisplayMetrics;)F",
        false,
        |_, a| Ok(dimension(a[0].as_int(), a[1])),
    )?;
    register(vm, "Landroidx/core/content/res/ResourcesCompat;", "getDrawable",
        "(Landroid/content/res/Resources;ILandroid/content/res/Resources$Theme;)Landroid/graphics/drawable/Drawable;", false,
        |vm,a| invoke(vm,a[0],"getDrawable","(ILandroid/content/res/Resources$Theme;)Landroid/graphics/drawable/Drawable;",a[1..].to_vec()))?;
    register(
        vm,
        "Landroid/view/View;",
        "setStateListAnimator",
        "(Landroid/animation/StateListAnimator;)V",
        true,
        |vm, a| {
            set(vm, a[0], "stateListAnimator", a[1]);
            state_animator::refresh(vm, a[0])
        },
    )?;
    register(
        vm,
        "Landroid/view/View;",
        "setActivated",
        "(Z)V",
        true,
        |vm, a| {
            set(vm, a[0], "activated", a[1]);
            state_animator::refresh(vm, a[0])
        },
    )?;
    register(
        vm,
        "Landroid/view/View;",
        "isActivated",
        "()Z",
        true,
        |vm, a| Ok(JValue::Int(get(vm, a[0], "activated").as_int())),
    )?;
    for sig in [
        "(I)Landroid/graphics/drawable/Drawable;",
        "(ILandroid/content/res/Resources$Theme;)Landroid/graphics/drawable/Drawable;",
    ] {
        register(
            vm,
            "Landroid/content/res/Resources;",
            "getDrawable",
            sig,
            true,
            |vm, a| {
                let drawable = allocate(vm, "Landroid/graphics/drawable/Drawable;")?;
                set(vm, drawable, "resourceId", a[1]);
                if let Some(theme) = a.get(2) {
                    set(vm, drawable, "theme", *theme);
                }
                Ok(drawable)
            },
        )?;
    }
    register(
        vm,
        "Landroid/widget/ImageView;",
        "setImageResource",
        "(I)V",
        true,
        |vm, a| {
            set(vm, a[0], "imageResource", a[1]);
            Ok(JValue::Null)
        },
    )?;
    Ok(())
}

// Provider callbacks can construct styled browser prompts outside settings.
pub(crate) fn install_typefaces(vm: &mut Vm) -> Result<(), String> {
    for sig in [
        "(Ljava/lang/String;I)Landroid/graphics/Typeface;",
        "(Landroid/graphics/Typeface;I)Landroid/graphics/Typeface;",
    ] {
        register(vm, FACE, "create", sig, false, create_face)?;
    }
    register(vm, FACE, "getStyle", "()I", true, |vm, a| {
        Ok(JValue::Int(style(vm, a[0])))
    })?;
    register(vm, FACE, "isBold", "()Z", true, |vm, a| {
        Ok(JValue::Int(style(vm, a[0]) & 1))
    })?;
    register(vm, FACE, "isItalic", "()Z", true, |vm, a| {
        Ok(JValue::Int((style(vm, a[0]) >> 1) & 1))
    })?;
    for sig in [
        "(Landroid/graphics/Typeface;)V",
        "(Landroid/graphics/Typeface;I)V",
    ] {
        register(vm, TEXT, "setTypeface", sig, true, set_face)?;
    }
    register(
        vm,
        TEXT,
        "getTypeface",
        "()Landroid/graphics/Typeface;",
        true,
        |vm, a| {
            let face = match &vm.arena.objects[a[0].as_obj() as usize].native {
                Some(Native::AndroidView { properties, .. }) => properties.typeface,
                _ => get(vm, a[0], "typeface"),
            };
            if !face.is_null_ref() {
                return Ok(face);
            }
            let face = create_face(vm, &[JValue::Null, JValue::Int(0)])?;
            store_face(vm, a[0], face);
            Ok(face)
        },
    )?;
    Ok(())
}
