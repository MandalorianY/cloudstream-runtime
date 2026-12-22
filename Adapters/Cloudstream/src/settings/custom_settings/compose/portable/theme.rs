//! Material 3 ColorScheme ABI order, with light and dark sRGB defaults.
//! Token values: AndroidX material3 tokens/{ColorLight,ColorDark,Palette}Tokens.kt
use super::*;
const ROLES: [(&str, u32, u32); 48] = [
    ("Primary", 0x6750A4, 0xD0BCFF),
    ("OnPrimary", 0xFFFFFF, 0x381E72),
    ("PrimaryContainer", 0xEADDFF, 0x4F378B),
    ("OnPrimaryContainer", 0x21005D, 0xEADDFF),
    ("InversePrimary", 0xD0BCFF, 0x6750A4),
    ("Secondary", 0x625B71, 0xCCC2DC),
    ("OnSecondary", 0xFFFFFF, 0x332D41),
    ("SecondaryContainer", 0xE8DEF8, 0x4A4458),
    ("OnSecondaryContainer", 0x1D192B, 0xE8DEF8),
    ("Tertiary", 0x7D5260, 0xEFB8C8),
    ("OnTertiary", 0xFFFFFF, 0x492532),
    ("TertiaryContainer", 0xFFD8E4, 0x633B48),
    ("OnTertiaryContainer", 0x31111D, 0xFFD8E4),
    ("Background", 0xFEF7FF, 0x141218),
    ("OnBackground", 0x1D1B20, 0xE6E0E9),
    ("Surface", 0xFEF7FF, 0x141218),
    ("OnSurface", 0x1D1B20, 0xE6E0E9),
    ("SurfaceVariant", 0xE7E0EC, 0x49454F),
    ("OnSurfaceVariant", 0x49454F, 0xCAC4D0),
    ("SurfaceTint", 0x6750A4, 0xD0BCFF),
    ("InverseSurface", 0x322F35, 0xE6E0E9),
    ("InverseOnSurface", 0xF5EFF7, 0x322F35),
    ("Error", 0xB3261E, 0xF2B8B5),
    ("OnError", 0xFFFFFF, 0x601410),
    ("ErrorContainer", 0xF9DEDC, 0x8C1D18),
    ("OnErrorContainer", 0x410E0B, 0xF9DEDC),
    ("Outline", 0x79747E, 0x938F99),
    ("OutlineVariant", 0xCAC4D0, 0x49454F),
    ("Scrim", 0x000000, 0x000000),
    ("SurfaceBright", 0xFEF7FF, 0x3B383E),
    ("SurfaceContainer", 0xF3EDF7, 0x211F26),
    ("SurfaceContainerHigh", 0xECE6F0, 0x2B2930),
    ("SurfaceContainerHighest", 0xE6E0E9, 0x36343B),
    ("SurfaceContainerLow", 0xF7F2FA, 0x1D1B20),
    ("SurfaceContainerLowest", 0xFFFFFF, 0x0F0D13),
    ("SurfaceDim", 0xDED8E1, 0x141218),
    ("PrimaryFixed", 0xEADDFF, 0xEADDFF),
    ("PrimaryFixedDim", 0xD0BCFF, 0xD0BCFF),
    ("OnPrimaryFixed", 0x21005D, 0x21005D),
    ("OnPrimaryFixedVariant", 0x4F378B, 0x4F378B),
    ("SecondaryFixed", 0xE8DEF8, 0xE8DEF8),
    ("SecondaryFixedDim", 0xCCC2DC, 0xCCC2DC),
    ("OnSecondaryFixed", 0x1D192B, 0x1D192B),
    ("OnSecondaryFixedVariant", 0x4A4458, 0x4A4458),
    ("TertiaryFixed", 0xFFD8E4, 0xFFD8E4),
    ("TertiaryFixedDim", 0xEFB8C8, 0xEFB8C8),
    ("OnTertiaryFixed", 0x31111D, 0x31111D),
    ("OnTertiaryFixedVariant", 0x633B48, 0x633B48),
];
const THEME: [&str; 3] = ["ColorScheme", "Shapes", "Typography"];
const SIZES: [(&str, f32); 5] = [
    ("ExtraSmall", 4.),
    ("Small", 8.),
    ("Medium", 12.),
    ("Large", 16.),
    ("ExtraLarge", 28.),
];
pub(super) fn available(class: &str) -> bool {
    matches!(
        class,
        "material3/MaterialTheme;"
            | "material3/MaterialThemeKt;"
            | "material3/ColorSchemeKt;"
            | "material3/ColorScheme;"
            | "material3/Shapes;"
    )
}
const CONTENT: &str = "(Landroidx/compose/material3/ColorScheme;Landroidx/compose/material3/Shapes;Landroidx/compose/material3/Typography;Lkotlin/jvm/functions/Function2;Landroidx/compose/runtime/Composer;II)V";

pub(super) fn binding(class: &str, name: &str, sig: &str) -> Option<Binding> {
    match class {
        "material3/ColorSchemeKt;"
            if matches!(
                name,
                "darkColorScheme-_VG5OTI$default" | "lightColorScheme-_VG5OTI$default"
            ) && sig
                == format!(
                    "({}IILjava/lang/Object;)Landroidx/compose/material3/ColorScheme;",
                    "J".repeat(48)
                ) =>
        {
            if name.starts_with("dark") {
                Some((false, |vm, a| scheme(vm, true, a)))
            } else {
                Some((false, |vm, a| scheme(vm, false, a)))
            }
        }
        "material3/ColorScheme;" if name=="copy-_VG5OTI$default" && sig==format!("(Landroidx/compose/material3/ColorScheme;{}IILjava/lang/Object;)Landroidx/compose/material3/ColorScheme;","J".repeat(ROLES.len()))=> Some((false,copy_scheme)),
        "material3/ColorScheme;"
            if sig == "()J"
                && ROLES
                    .iter()
                    .any(|(role, _, _)| name == format!("get{role}-0d7_KjU")) =>
        {
            Some((true, |vm, a| {
                let (_, name, _) = vm
                    .native_method()
                    .ok_or_else(|| failure(vm, "missing color role"))?;
                Ok(get(vm, a[0], vm.str_of(name)))
            }))
        }
        "material3/MaterialTheme;"
            if THEME.iter().any(|key| {
                name == format!("get{key}")
                    && sig
                        == format!(
                        "(Landroidx/compose/runtime/Composer;I)Landroidx/compose/material3/{key};"
                    )
            }) =>
        {
            Some((true, |vm, a| {
                let (_, name, _) = vm
                    .native_method()
                    .ok_or_else(|| failure(vm, "missing theme role"))?;
                let key = vm.str_of(name)[3..].to_string();
                theme_value(vm, a[1], &key)
            }))
        }
        "material3/MaterialThemeKt;" if name == "MaterialTheme" && sig == CONTENT => {
            Some((false, with_theme))
        }
        "material3/Shapes;"
            if sig == "()Landroidx/compose/foundation/shape/CornerBasedShape;"
                && SIZES.iter().any(|(role, _)| name == format!("get{role}")) =>
        {
            Some((true, |vm, a| {
                let (_, name, _) = vm
                    .native_method()
                    .ok_or_else(|| failure(vm, "missing shape role"))?;
                Ok(get(vm, a[0], vm.str_of(name)))
            }))
        }
        _ => None,
    }
}
// Copy masks preserve the source role, including an independently overridden
// surface tint. Factory defaults must not be re-applied here.
fn copy_scheme(vm: &mut Vm, a: &[JValue]) -> R {
    let out = opaque(vm, "Landroidx/compose/material3/ColorScheme;")?;
    for (i, (role, _, _)) in ROLES.iter().enumerate() {
        let key = format!("get{role}-0d7_KjU");
        let value = if a[1 + ROLES.len() + i / 32].as_int() & (1 << (i % 32)) != 0 {
            get(vm, a[0], &key)
        } else {
            a[i + 1]
        };
        set(vm, out, &key, value);
    }
    Ok(out)
}
fn scheme(vm: &mut Vm, dark: bool, args: &[JValue]) -> R {
    let out = opaque(vm, "Landroidx/compose/material3/ColorScheme;")?;
    for (i, (role, light, night)) in ROLES.into_iter().enumerate() {
        let color = if !args.is_empty() && args[48 + i / 32].as_int() & (1 << (i % 32)) == 0 {
            args[i]
        } else if role == "SurfaceTint" {
            get(vm, out, "getPrimary-0d7_KjU")
        } else {
            JValue::Long(i64::from(0xff000000 | (if dark { night } else { light })) << 32)
        };
        set(vm, out, &format!("get{role}-0d7_KjU"), color);
    }
    Ok(out)
}
fn theme_value(vm: &mut Vm, c: JValue, key: &str) -> R {
    let existing = get(vm, c, key);
    if !existing.is_null_ref() {
        return Ok(existing);
    }
    let out = if key == "ColorScheme" {
        scheme(vm, false, &[])?
    } else {
        let v = opaque(vm, &format!("Landroidx/compose/material3/{key};"))?;
        if key == "Shapes" {
            for (size, radius) in SIZES {
                let shape = opaque(vm, "Landroidx/compose/foundation/shape/RoundedCornerShape;")?;
                set(vm, shape, "radiusDp", JValue::Float(radius));
                set(vm, v, &format!("get{size}"), shape);
            }
        }
        v
    };
    set(vm, c, key, out);
    Ok(out)
}
fn with_theme(vm: &mut Vm, a: &[JValue]) -> R {
    let c = a[4];
    let changed = boxed_int(vm, 1)?;
    let previous = THEME.map(|key| get(vm, c, key));
    for (i, key) in THEME.into_iter().enumerate() {
        if a[6].as_int() & (1 << i) == 0 {
            set(vm, c, key, a[i]);
        }
    }
    let result = callback(vm, a[3], vec![c, changed]);
    for (key, v) in THEME.into_iter().zip(previous) {
        set(vm, c, key, v);
    }
    result.map(|_| JValue::Null)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn copied_colors_preserve_both_masks_and_original_tint() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let base = scheme(&mut vm, true, &[]).unwrap();
        let mut args = [JValue::Long(0); 52];
        args[0] = base;
        args[1] = JValue::Long(0xff112233i64 << 32);
        args[49] = JValue::Int(-2);
        args[50] = JValue::Int(-1);
        let sig=format!("(Landroidx/compose/material3/ColorScheme;{}IILjava/lang/Object;)Landroidx/compose/material3/ColorScheme;","J".repeat(48));
        let (_, f) = binding("material3/ColorScheme;", "copy-_VG5OTI$default", &sig).unwrap();
        let copied = f(&mut vm, &args).unwrap();
        assert_eq!(get(&vm, copied, "getPrimary-0d7_KjU"), args[1]);
        for key in [
            "getOnBackground-0d7_KjU",
            "getSurfaceTint-0d7_KjU",
            "getSurfaceContainerHighest-0d7_KjU",
        ] {
            let original = get(&vm, base, key);
            assert!(matches!(original, JValue::Long(_)));
            assert_eq!(get(&vm, copied, key), original);
        }
    }
    #[test]
    fn explicit_primary_drives_tint_and_second_mask_is_independent() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let mut args = [JValue::Long(0); 51];
        args[0] = JValue::Long(123);
        args[48] = JValue::Int(-2);
        args[49] = JValue::Int(-2);
        let s = scheme(&mut vm, true, &args).unwrap();
        assert_eq!(get(&vm, s, "getSurfaceTint-0d7_KjU"), args[0]);
        assert_eq!(get(&vm, s, "getSurfaceContainerHighest-0d7_KjU"), args[32]);
        assert_eq!(
            get(&vm, s, "getOnPrimary-0d7_KjU"),
            JValue::Long(0xff381e72i64 << 32)
        );
    }

    #[test]
    fn callback_sees_override_and_failure_restores_outer_theme() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let c = opaque(&mut vm, COMPOSER).unwrap();
        let outer = theme_value(&mut vm, c, "Typography").unwrap();
        let inner = opaque(&mut vm, "Landroidx/compose/material3/Typography;").unwrap();
        let block = "Ldexvm/internal/ThemeTest;";
        let content = opaque(&mut vm, block).unwrap();
        vm.register_platform_method(
            block,
            "invoke",
            "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
            true,
            |vm, a| {
                set(vm, a[0], "seen", get(vm, a[1], "Typography"));
                Err(failure(vm, "callback failed"))
            },
        )
        .unwrap();
        assert!(with_theme(
            &mut vm,
            &[
                JValue::Null,
                JValue::Null,
                inner,
                content,
                c,
                JValue::Int(0),
                JValue::Int(3)
            ]
        )
        .is_err());
        assert_eq!(get(&vm, content, "seen"), inner);
        assert_eq!(get(&vm, c, "Typography"), outer);
    }
}
