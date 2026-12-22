//! Material 3 type scale in sp. A style's font size participates in guest
//! arithmetic even when the headless renderer does not lay out glyphs.
use super::*;

const STYLE: &str = "Landroidx/compose/ui/text/TextStyle;";
const TYPOGRAPHY: &str = "Landroidx/compose/material3/Typography;";
const ROLES: [(&str, f32); 15] = [
    ("getDisplayLarge", 57.),
    ("getDisplayMedium", 45.),
    ("getDisplaySmall", 36.),
    ("getHeadlineLarge", 32.),
    ("getHeadlineMedium", 28.),
    ("getHeadlineSmall", 24.),
    ("getTitleLarge", 22.),
    ("getTitleMedium", 16.),
    ("getTitleSmall", 14.),
    ("getBodyLarge", 16.),
    ("getBodyMedium", 14.),
    ("getBodySmall", 12.),
    ("getLabelLarge", 14.),
    ("getLabelMedium", 12.),
    ("getLabelSmall", 11.),
];

fn font_size(vm: &Vm, style: JValue) -> JValue {
    match get(vm, style, "fontSize") {
        size @ JValue::Long(_) => size,
        _ => JValue::Long(i64::from(f32::NAN.to_bits())),
    }
}

pub(super) fn dispatch(
    vm: &mut Vm,
    class: &str,
    name: &str,
    params: &[&str],
    result: &str,
    a: &[JValue],
) -> Option<R> {
    if class == STYLE {
        if name == "getFontSize-XSAIIZE" && result == "J" && params.is_empty() {
            return Some(Ok(font_size(vm, a[0])));
        }
        if name.starts_with("copy-")
            && name.ends_with("$default")
            && result == STYLE
            && params.starts_with(&[STYLE, "J", "J"])
            && params.ends_with(&["I", "Ljava/lang/Object;"])
        {
            let size = if a[a.len() - 2].as_int() & 2 != 0 {
                font_size(vm, a[0])
            } else {
                a[2]
            };
            return Some(opaque(vm, STYLE).inspect(|&style| set(vm, style, "fontSize", size)));
        }
        return None;
    }
    if class != TYPOGRAPHY {
        return None;
    }
    if result == STYLE && params.is_empty() {
        let (_, sp) = ROLES.iter().find(|(role, _)| *role == name)?;
        let current = get(vm, a[0], name);
        if !current.is_null_ref() {
            return Some(Ok(current));
        }
        return Some(opaque(vm, STYLE).inspect(|&style| {
            set(
                vm,
                style,
                "fontSize",
                JValue::Long((1_i64 << 32) | i64::from(sp.to_bits())),
            );
            set(vm, a[0], name, style);
        }));
    }
    let copy = name == "copy$default" && result == TYPOGRAPHY;
    if !(copy || name == "<init>")
        || a.len() != 18
        || !params[usize::from(copy)..].starts_with(&[STYLE; 15])
    {
        return None;
    }
    let dest = if copy {
        opaque(vm, TYPOGRAPHY)
    } else {
        Ok(a[0])
    };
    Some(dest.map(|target| {
        let mask = a[16].as_int();
        for (i, (role, _)) in ROLES.iter().enumerate() {
            let style = if mask & (1 << i) == 0 {
                a[i + 1]
            } else if copy {
                get(vm, a[0], role)
            } else {
                continue;
            };
            if !style.is_null_ref() {
                set(vm, target, role, style);
            }
        }
        if copy {
            target
        } else {
            JValue::Null
        }
    }))
}

pub(super) fn binding(class: &str, name: &str, sig: &str) -> Option<(bool, NativeFn)> {
    if class == "ui/text/TextStyle;" && name == "getFontSize-XSAIIZE" && sig == "()J" {
        return Some((true, super::dispatch));
    }
    if class != "material3/Typography;" {
        return None;
    }
    if sig == "()Landroidx/compose/ui/text/TextStyle;"
        && ROLES.iter().any(|(role, _)| *role == name)
    {
        return Some((true, super::dispatch));
    }
    let styles = STYLE.repeat(15);
    match name {
        "<init>"
            if sig == format!("({styles}ILkotlin/jvm/internal/DefaultConstructorMarker;)V") =>
        {
            Some((true, super::dispatch))
        }
        "copy$default"
            if sig == format!("({TYPOGRAPHY}{styles}ILjava/lang/Object;){TYPOGRAPHY}") =>
        {
            Some((false, super::dispatch))
        }
        _ => None,
    }
}
