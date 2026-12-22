use super::*;

pub(super) fn available(class: &str) -> bool {
    matches!(
        class,
        "ui/input/key/Key;"
            | "ui/input/key/Key$Companion;"
            | "ui/input/key/KeyEvent;"
            | "ui/input/key/KeyEventType;"
            | "ui/input/key/KeyEventType$Companion;"
            | "ui/input/key/KeyEvent_androidKt;"
            | "ui/input/key/KeyInputModifierKt;"
            | "ui/focus/FocusDirection;"
            | "ui/focus/FocusDirection$Companion;"
            | "ui/focus/FocusChangedModifierKt;"
            | "ui/focus/FocusState;"
            | "ui/text/input/KeyboardType;"
            | "ui/text/input/KeyboardType$Companion;"
            | "ui/text/input/VisualTransformation;"
            | "ui/text/input/VisualTransformation$Companion;"
            | "ui/text/input/PasswordVisualTransformation;"
            | "ui/text/input/PlatformImeOptions;"
            | "ui/text/intl/LocaleList;"
            | "foundation/text/KeyboardOptions;"
            | "foundation/text/KeyboardActions;"
    )
}

fn key(vm: &mut Vm, a: &[JValue]) -> R {
    let code = invoke(vm, a[0], "getKeyCode", "()I", vec![])?;
    Ok(JValue::Long(i64::from(code.as_int()) << 32))
}

fn event_type(vm: &mut Vm, a: &[JValue]) -> R {
    let action = invoke(vm, a[0], "getAction", "()I", vec![])?;
    Ok(JValue::Int(match action.as_int() {
        0 => 2,
        1 => 1,
        _ => 0,
    }))
}

fn none(vm: &mut Vm, a: &[JValue]) -> R {
    let value = get(vm, a[0], "none");
    if !value.is_null_ref() {
        return Ok(value);
    }
    let value = opaque(vm, "Landroidx/compose/ui/text/input/VisualTransformation;")?;
    set(vm, a[0], "none", value);
    Ok(value)
}

fn options(vm: &mut Vm, a: &[JValue]) -> R {
    let defaults = a[8].as_int();
    for (i, key) in [
        "capitalization",
        "autoCorrect",
        "keyboardType",
        "imeAction",
        "platform",
        "showKeyboard",
        "locales",
    ]
    .iter()
    .enumerate()
    {
        let value = if defaults & (1 << i) == 0 {
            a[i + 1]
        } else if matches!(i, 0 | 2 | 3) {
            JValue::Int(0)
        } else {
            JValue::Null
        };
        set(vm, a[0], key, value);
    }
    Ok(JValue::Null)
}

fn password(vm: &mut Vm, a: &[JValue]) -> R {
    let mask = if a[2].as_int() & 1 != 0 {
        JValue::Int(0x2022)
    } else {
        a[1]
    };
    set(vm, a[0], "mask", mask);
    Ok(JValue::Null)
}

pub(super) fn binding(class: &str, name: &str, sig: &str) -> Option<Binding> {
    let property = name.split_once('-').map_or(name, |(p, _)| p);
    Some(match (class,property,sig) {
        ("ui/focus/FocusDirection$Companion;","getNext","()I") |
        ("ui/text/input/KeyboardType$Companion;","getText","()I") |
        ("ui/input/key/KeyEventType$Companion;","getKeyUp","()I") => (true,|_,_|Ok(JValue::Int(1))),
        ("ui/focus/FocusDirection$Companion;","getPrevious","()I") |
        ("ui/text/input/KeyboardType$Companion;","getAscii","()I") |
        ("ui/input/key/KeyEventType$Companion;","getKeyDown","()I") => (true,|_,_|Ok(JValue::Int(2))),
        ("ui/text/input/KeyboardType$Companion;","getNumber","()I") |
        ("ui/focus/FocusDirection$Companion;","getLeft","()I") => (true,|_,_|Ok(JValue::Int(3))),
        ("ui/text/input/KeyboardType$Companion;","getPhone","()I") |
        ("ui/focus/FocusDirection$Companion;","getRight","()I") => (true,|_,_|Ok(JValue::Int(4))),
        ("ui/text/input/KeyboardType$Companion;","getUri","()I") |
        ("ui/focus/FocusDirection$Companion;","getUp","()I") => (true,|_,_|Ok(JValue::Int(5))),
        ("ui/text/input/KeyboardType$Companion;","getEmail","()I") |
        ("ui/focus/FocusDirection$Companion;","getDown","()I") => (true,|_,_|Ok(JValue::Int(6))),
        ("ui/text/input/KeyboardType$Companion;","getPassword","()I") => (true,|_,_|Ok(JValue::Int(7))),
        ("ui/text/input/KeyboardType$Companion;","getNumberPassword","()I") => (true,|_,_|Ok(JValue::Int(8))),
        ("ui/text/input/KeyboardType$Companion;","getDecimal","()I") => (true,|_,_|Ok(JValue::Int(9))),
        ("ui/input/key/Key$Companion;","getDirectionUp","()J") => (true,|_,_|Ok(JValue::Long(19_i64<<32))),
        ("ui/input/key/Key$Companion;","getDirectionDown","()J") => (true,|_,_|Ok(JValue::Long(20_i64<<32))),
        ("ui/input/key/Key$Companion;","getDirectionCenter","()J") => (true,|_,_|Ok(JValue::Long(23_i64<<32))),
        ("ui/input/key/Key$Companion;","getEnter","()J") => (true,|_,_|Ok(JValue::Long(66_i64<<32))),
        ("ui/input/key/Key$Companion;","getNumPadEnter","()J") => (true,|_,_|Ok(JValue::Long(160_i64<<32))),
        ("ui/input/key/KeyEvent_androidKt;","getKey","(Landroid/view/KeyEvent;)J")=>(false,key),
        ("ui/input/key/KeyEvent_androidKt;","getType","(Landroid/view/KeyEvent;)I")=>(false,event_type),
        ("ui/text/input/VisualTransformation$Companion;","getNone","()Landroidx/compose/ui/text/input/VisualTransformation;")=>(true,none),
        ("ui/text/input/PasswordVisualTransformation;","<init>","(CILkotlin/jvm/internal/DefaultConstructorMarker;)V")=>(true,password),
        ("foundation/text/KeyboardOptions;","<init>","(ILjava/lang/Boolean;IILandroidx/compose/ui/text/input/PlatformImeOptions;Ljava/lang/Boolean;Landroidx/compose/ui/text/intl/LocaleList;ILkotlin/jvm/internal/DefaultConstructorMarker;)V")=>(true,options),
        ("ui/input/key/KeyInputModifierKt;","onPreviewKeyEvent","(Landroidx/compose/ui/Modifier;Lkotlin/jvm/functions/Function1;)Landroidx/compose/ui/Modifier;") |
        ("ui/focus/FocusChangedModifierKt;","onFocusChanged","(Landroidx/compose/ui/Modifier;Lkotlin/jvm/functions/Function1;)Landroidx/compose/ui/Modifier;")=>(false,dispatch),
        ("ui/focus/FocusState;","isFocused"|"getHasFocus","()Z")=>(true,|vm,a|Ok(JValue::Int(i32::from(get(vm,a[0],"focused").truthy())))),
        _=>return None,
    })
}
