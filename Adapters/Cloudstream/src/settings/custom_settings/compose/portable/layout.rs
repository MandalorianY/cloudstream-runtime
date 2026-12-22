use super::*;

pub(super) fn available(class: &str) -> bool {
    matches!(
        class,
        "foundation/layout/Arrangement;"
            | "foundation/layout/Arrangement$Horizontal;"
            | "foundation/layout/Arrangement$Vertical;"
            | "foundation/layout/Arrangement$HorizontalOrVertical;"
            | "ui/Alignment;"
            | "ui/text/style/TextAlign;"
            | "ui/text/style/TextAlign$Companion;"
            | "ui/text/font/FontWeight;"
            | "ui/text/font/FontWeight$Companion;"
            | "ui/text/font/FontFamily;"
            | "ui/text/font/FontFamily$Companion;"
            | "ui/text/font/GenericFontFamily;"
            | "ui/text/font/SystemFontFamily;"
            | "foundation/ScrollKt;"
            | "foundation/ScrollState;"
            | "foundation/gestures/FlingBehavior;"
            | "foundation/ClickableKt;"
            | "ui/semantics/Role;"
            | "ui/Alignment$Companion;"
            | "ui/Alignment$Vertical;"
            | "ui/Alignment$Horizontal;"
            | "ui/Modifier;"
            | "ui/Modifier$Companion;"
            | "ui/unit/Dp;"
            | "ui/unit/TextUnit;"
            | "ui/unit/TextUnitKt;"
            | "ui/graphics/Color;"
            | "ui/graphics/Color$Companion;"
            | "ui/graphics/ColorKt;"
            | "material3/CheckboxDefaults;"
            | "material3/CheckboxColors;"
            | "material3/SwitchDefaults;"
            | "material3/SwitchColors;"
            | "material3/ButtonDefaults;"
            | "material3/ButtonColors;"
    )
}

fn singleton(vm: &mut Vm, a: &[JValue]) -> R {
    let (_, name, signature) = vm
        .native_method()
        .ok_or_else(|| failure(vm, "missing companion singleton"))?;
    let key = vm.str_of(name).to_string();
    let stored = get(vm, a[0], &key);
    if !stored.is_null_ref() {
        return Ok(stored);
    }
    let ty = vm.str_of(signature)[2..].to_string();
    let value = opaque(vm, &ty)?;
    match key.as_str() {
        "getBold" => set(vm, value, "weight", JValue::Int(700)),
        "getSemiBold" => set(vm, value, "weight", JValue::Int(600)),
        "getMedium" => set(vm, value, "weight", JValue::Int(500)),
        "getNormal" => set(vm, value, "weight", JValue::Int(400)),
        "getMonospace" => string(vm, value, "family", "monospace"),
        "getDefault" => string(vm, value, "family", "default"),
        _ => string(vm, value, "alignment", &key[3..]),
    }
    set(vm, a[0], &key, value);
    Ok(value)
}

fn spaced(vm: &mut Vm, a: &[JValue]) -> R {
    let value = opaque(
        vm,
        "Landroidx/compose/foundation/layout/Arrangement$HorizontalOrVertical;",
    )?;
    set(vm, value, "spacing", a[1]);
    Ok(value)
}

fn palette(vm: &mut Vm, a: &[JValue]) -> R {
    let (_, _, sig) = vm
        .native_method()
        .ok_or_else(|| failure(vm, "missing palette"))?;
    let (params, ty) = parse_sig(vm.str_of(sig));
    let count = params.iter().take_while(|&&p| p == "J").count();
    let ty = ty.to_string();
    let value = opaque(vm, &ty)?;
    let mask = a[a.len() - 1].as_int();
    for (i, color) in a[1..=count].iter().enumerate() {
        if mask & (1 << i) == 0 {
            set(vm, value, &format!("color:{i}"), *color);
        }
    }
    Ok(value)
}

// DEX constants are untyped register bits. Interpret them by the
// overload, not the register tag: const-wide is also used for doubles.
fn sp<const KIND: u8>(vm: &mut Vm, a: &[JValue]) -> R {
    let number = match (KIND, a[0]) {
        (b'I', JValue::Int(i)) => i as f32,
        (b'F', JValue::Int(bits)) => f32::from_bits(bits as u32),
        (b'F', JValue::Float(f)) => f,
        (b'D', JValue::Long(bits)) => f64::from_bits(bits as u64) as f32,
        (b'D', JValue::Double(d)) => d as f32,
        _ => return Err(failure(vm, "invalid text size")),
    };
    Ok(JValue::Long((1_i64 << 32) | i64::from(number.to_bits())))
}

pub(super) fn binding(class: &str, name: &str, sig: &str) -> Option<Binding> {
    let property = name.split_once('-').map_or(name, |(p, _)| p);
    Some(match (class,property,sig) {
        ("ui/text/font/FontWeight$Companion;","getBold"|"getSemiBold"|"getMedium"|"getNormal","()Landroidx/compose/ui/text/font/FontWeight;") |
        ("ui/text/font/FontFamily$Companion;","getDefault","()Landroidx/compose/ui/text/font/SystemFontFamily;") |
        ("ui/text/font/FontFamily$Companion;","getMonospace","()Landroidx/compose/ui/text/font/GenericFontFamily;")=>(true,singleton),
        ("ui/text/font/FontWeight;","getWeight","()I")=>(true,|vm,a|Ok(get(vm,a[0],"weight"))),
        ("ui/text/style/TextAlign$Companion;","getCenter","()I")=>(true,|_,_|Ok(JValue::Int(3))),
        ("foundation/ClickableKt;","clickable","(Landroidx/compose/ui/Modifier;ZLjava/lang/String;Landroidx/compose/ui/semantics/Role;Landroidx/compose/foundation/interaction/MutableInteractionSource;Lkotlin/jvm/functions/Function0;ILjava/lang/Object;)Landroidx/compose/ui/Modifier;")=>(false,dispatch),
        ("foundation/layout/Arrangement;","spacedBy","(F)Landroidx/compose/foundation/layout/Arrangement$HorizontalOrVertical;")=>(true,spaced),
        ("foundation/layout/Arrangement;","getStart"|"getEnd","()Landroidx/compose/foundation/layout/Arrangement$Horizontal;") |
        ("foundation/layout/Arrangement;","getTop"|"getBottom","()Landroidx/compose/foundation/layout/Arrangement$Vertical;") |
        ("ui/Alignment$Companion;","getStart"|"getEnd"|"getCenterHorizontally","()Landroidx/compose/ui/Alignment$Horizontal;") |
        ("ui/Alignment$Companion;","getTop"|"getBottom"|"getCenterVertically","()Landroidx/compose/ui/Alignment$Vertical;") |
        ("ui/Alignment$Companion;","getCenter"|"getCenterStart"|"getCenterEnd"|"getTopStart"|"getTopEnd"|"getBottomStart"|"getBottomEnd","()Landroidx/compose/ui/Alignment;")=>(true,singleton),
        ("ui/Modifier;","then","(Landroidx/compose/ui/Modifier;)Landroidx/compose/ui/Modifier;")=>(true,dispatch),
        ("ui/unit/Dp;","constructor","(F)F") if name=="constructor-impl"=>(false,dispatch),
        ("ui/unit/TextUnitKt;","getSp","(I)J")=>(false,sp::<b'I'>),
        ("ui/unit/TextUnitKt;","getSp","(F)J")=>(false,sp::<b'F'>),
        ("ui/unit/TextUnitKt;","getSp","(D)J")=>(false,sp::<b'D'>),
        ("ui/graphics/Color$Companion;","getWhite","()J")=>(true,|_,_|Ok(JValue::Long(-1_i64<<32))),
        ("ui/graphics/Color$Companion;","getBlack","()J")=>(true,|_,_|Ok(JValue::Long(0xff000000_i64<<32))),
        ("ui/graphics/Color$Companion;","getTransparent","()J")=>(true,|_,_|Ok(JValue::Long(0))),
        ("ui/graphics/ColorKt;","Color","(I)J"|"(J)J")=>(false,dispatch),
        ("material3/CheckboxDefaults;","colors","(JJJJJJLandroidx/compose/runtime/Composer;II)Landroidx/compose/material3/CheckboxColors;") |
        ("material3/SwitchDefaults;","colors","(JJJJJJJJJJJJJJJJLandroidx/compose/runtime/Composer;III)Landroidx/compose/material3/SwitchColors;") |
        ("material3/ButtonDefaults;","buttonColors"|"outlinedButtonColors","(JJJJLandroidx/compose/runtime/Composer;II)Landroidx/compose/material3/ButtonColors;") =>(true,palette),
        _=>return None,
    })
}
