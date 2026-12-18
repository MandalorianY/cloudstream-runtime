//! TextView/EditText state, UTF-16 selection and transformation methods.
use super::*;

pub(super) fn editable(vm: &mut Vm, a: &[JValue]) -> R {
    let old = get(vm, a[0], "editable");
    if !old.is_null_ref() {
        return Ok(old);
    }
    let content = text(vm, get(vm, a[0], "text"));
    let buffer = vm
        .alloc_native(
            "Landroid/text/SpannableStringBuilder;",
            Native::StyledText {
                text: content,
                spans: Vec::new(),
            },
        )
        .map_err(NatErr::Fatal)?;
    vm.instance_field_set(buffer.as_obj(), "editor", a[0]);
    set(vm, a[0], "editable", buffer);
    Ok(buffer)
}

fn commit_text(vm: &mut Vm, view: JValue, value: JValue) {
    let buffer = get(vm, view, "editable");
    if !buffer.is_null_ref() {
        let content = text(vm, value);
        if let Some(Native::StyledText { text, spans }) =
            &mut vm.arena.objects[buffer.as_obj() as usize].native
        {
            if *text != content {
                *text = content;
                spans.clear();
            }
        }
    }
    let len = text(vm, value).encode_utf16().count() as i32;
    for key in ["selectionStart", "selectionEnd"] {
        if let JValue::Int(position) = get(vm, view, key) {
            set(vm, view, key, JValue::Int(position.min(len)));
        }
    }
    set(vm, view, "text", value);
}

pub(super) fn select_text(vm: &mut Vm, a: &[JValue]) -> R {
    let len = text(vm, get(vm, a[0], "text")).encode_utf16().count() as i32;
    let end = a.get(2).copied().unwrap_or(a[1]);
    if [a[1], end].iter().any(|v| !(0..=len).contains(&v.as_int())) {
        return Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/IndexOutOfBoundsException;",
            "invalid selection",
        )));
    }
    set(vm, a[0], "selectionStart", a[1]);
    set(vm, a[0], "selectionEnd", end);
    Ok(JValue::Null)
}

pub fn set_text(vm: &mut Vm, a: &[JValue]) -> R {
    let value = resources::resolve_text(vm, a[1]);
    let value = if value.is_null_ref() {
        vm.alloc_string("")
    } else if get(vm, a[0], "editable") == value {
        vm.alloc_string(&text(vm, value))
    } else {
        value
    };
    let watchers = list(vm, get(vm, a[0], "watchers"));
    if watchers.is_empty() {
        commit_text(vm, a[0], value);
        return Ok(JValue::Null);
    }
    let old = get_text(vm, a)?;
    let before = JValue::Int(text(vm, old).encode_utf16().count() as i32);
    let after = JValue::Int(text(vm, value).encode_utf16().count() as i32);
    for &w in &watchers {
        invoke(
            vm,
            w,
            "beforeTextChanged",
            "(Ljava/lang/CharSequence;III)V",
            vec![old, JValue::Int(0), before, after],
        )?;
    }
    commit_text(vm, a[0], value);
    for &w in &watchers {
        invoke(
            vm,
            w,
            "onTextChanged",
            "(Ljava/lang/CharSequence;III)V",
            vec![value, JValue::Int(0), before, after],
        )?;
    }
    let buffer = editable(vm, a)?;
    for w in watchers {
        invoke(
            vm,
            w,
            "afterTextChanged",
            "(Landroid/text/Editable;)V",
            vec![buffer],
        )?;
    }
    Ok(JValue::Null)
}
fn get_text(vm: &mut Vm, a: &[JValue]) -> R {
    let v = get(vm, a[0], "text");
    Ok(if v.is_null_ref() {
        vm.alloc_string("")
    } else {
        v
    })
}
pub(super) fn max_dimension(vm: &Vm, view: JValue, key: &str) -> JValue {
    match get(vm, view, key) {
        JValue::Int(value) => JValue::Int(value),
        _ => JValue::Int(i32::MAX),
    }
}
fn error(vm: &mut Vm, a: &[JValue]) -> R {
    set(vm, a[0], "error", a[1]);
    Ok(JValue::Null)
}
fn hint(vm: &mut Vm, a: &[JValue]) -> R {
    set(vm, a[0], "hint", a[1]);
    Ok(JValue::Null)
}
const PASSWORD_METHOD: &str = "Landroid/text/method/PasswordTransformationMethod;";

fn refresh_text_input_kind(vm: &mut Vm, view: JValue) -> R {
    let input = get(vm, view, "inputType").as_int();
    let method = get(vm, view, "transformationMethod");
    let masks = vm.object_class(method)
        .is_some_and(|class| vm.str_of(vm.classes[class as usize].descriptor) == PASSWORD_METHOD);
    // A guest can toggle Android's visibility; the host never republishes
    // an existing credential through a plain text control.
    let hidden = masks || matches!(input & 0xFFF, 0x81 | 0x91 | 0xE1 | 0x12);
    if hidden {
        set(vm, view, "credentialInput", JValue::Int(1));
    }
    if get(vm, view, "credentialInput").truthy() {
        string(vm, view, "kind", "password");
        spinner::dismiss_autocomplete(vm, view)?;
    } else {
        string(vm, view, "kind", "text");
    }
    Ok(JValue::Null)
}

pub(super) fn install_transformation(vm: &mut Vm) -> Result<(), String> {
    let transformation = vm.define_host_class("Landroid/text/method/TransformationMethod;")
        .map_err(|error| error.to_string())?;
    let password = vm.define_host_class(PASSWORD_METHOD).map_err(|error| error.to_string())?;
    if !vm.classes[password as usize].interfaces.contains(&transformation) {
        vm.classes[password as usize].interfaces.push(transformation);
    }
    register(vm, PASSWORD_METHOD, "getInstance", "()Landroid/text/method/PasswordTransformationMethod;", false, |vm, _| {
        let id = vm.ensure_class_by_desc(PASSWORD_METHOD).map_err(NatErr::Fatal)?;
        if let Some(value) = vm.classes[id as usize].statics.first() {
            return Ok(*value);
        }
        let value = allocate(vm, PASSWORD_METHOD)?;
        vm.classes[id as usize].statics.push(value);
        Ok(value)
    })?;
    Ok(())
}

pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    for (name, sig, f) in [
        (
            "setText",
            "(Ljava/lang/CharSequence;)V",
            set_text as fn(&mut Vm, &[JValue]) -> R,
        ),
        ("setText", "(I)V", set_text),
        ("setCompoundDrawablesWithIntrinsicBounds", "(Landroid/graphics/drawable/Drawable;Landroid/graphics/drawable/Drawable;Landroid/graphics/drawable/Drawable;Landroid/graphics/drawable/Drawable;)V", |vm,a| {
            for (position,value) in ["leftDrawable","topDrawable","rightDrawable","bottomDrawable"].iter().zip(&a[1..]) {
                set(vm,a[0],position,*value);
            }
            Ok(JValue::Null)
        }),
        ("setCompoundDrawablePadding", "(I)V", |vm,a| {set(vm,a[0],"drawablePadding",a[1]);Ok(JValue::Null)}),
        ("getCompoundDrawablePadding", "()I", |vm,a| Ok(JValue::Int(get(vm,a[0],"drawablePadding").as_int()))),
        ("getText", "()Ljava/lang/CharSequence;", get_text),
        ("setTextIsSelectable", "(Z)V", |vm, a| {
            set(vm, a[0], "textSelectable", a[1]);
            Ok(JValue::Null)
        }),
        ("isTextSelectable", "()Z", |vm, a| {
            Ok(JValue::Int(i32::from(get(vm, a[0], "textSelectable").truthy())))
        }),
        ("setTextColor", "(I)V", |vm, a| { set(vm, a[0], "textColor", a[1]); Ok(JValue::Null) }),
        ("getCurrentTextColor", "()I", |vm, a| Ok(JValue::Int(get(vm, a[0], "textColor").as_int()))),
        ("setGravity", "(I)V", noop),
        ("setIncludeFontPadding", "(Z)V", noop),
        ("setMaxLines", "(I)V", noop),
        ("setMinWidth", "(I)V", |vm,a| {set(vm,a[0],"minimumWidth",a[1]); Ok(JValue::Null)}),
        ("setMinHeight", "(I)V", |vm,a| {set(vm,a[0],"minimumHeight",a[1]); Ok(JValue::Null)}),
        ("setMaxWidth", "(I)V", |vm,a| {set(vm,a[0],"maximumWidth",a[1]); Ok(JValue::Null)}),
        ("setMaxHeight", "(I)V", |vm,a| {set(vm,a[0],"maximumHeight",a[1]); Ok(JValue::Null)}),
        ("getMaxWidth", "()I", |vm,a| Ok(max_dimension(vm,a[0],"maximumWidth"))),
        ("getMaxHeight", "()I", |vm,a| Ok(max_dimension(vm,a[0],"maximumHeight"))),
        ("setHintTextColor", "(I)V", noop),
        ("setLetterSpacing", "(F)V", noop),
        ("setLineSpacing", "(FF)V", noop),
        ("setHint", "(Ljava/lang/CharSequence;)V", hint),
        ("setError", "(Ljava/lang/CharSequence;)V", error),
        ("setInputType", "(I)V", |vm, a| {
            set(vm, a[0], "inputType", a[1]);
            refresh_text_input_kind(vm, a[0])
        }),
        ("getInputType", "()I", |vm,a| Ok(JValue::Int(get(vm,a[0],"inputType").as_int()))),
        ("setOnEditorActionListener", "(Landroid/widget/TextView$OnEditorActionListener;)V", |vm,a| {
            set(vm,a[0],"editorActionListener",a[1]); Ok(JValue::Null)
        }),
        ("onEditorAction", "(I)V", |vm,a| {
            invoke(vm,get(vm,a[0],"editorActionListener"),"onEditorAction", "(Landroid/widget/TextView;ILandroid/view/KeyEvent;)Z", vec![a[0],a[1],JValue::Null])?;
            Ok(JValue::Null)
        }),
        ("setImeOptions", "(I)V", |vm, a| { set(vm, a[0], "imeOptions", a[1]); Ok(JValue::Null) }),
        ("getImeOptions", "()I", |vm, a| Ok(JValue::Int(get(vm, a[0], "imeOptions").as_int()))),
        ("setEllipsize", "(Landroid/text/TextUtils$TruncateAt;)V", |vm,a| {set(vm,a[0],"truncate",a[1]); Ok(JValue::Null)}),
        ("getEllipsize", "()Landroid/text/TextUtils$TruncateAt;", |vm,a| Ok(get(vm,a[0],"truncate"))),
        ("setSingleLine", "()V", |vm,a| {set(vm,a[0],"singleLine",JValue::Int(1)); Ok(JValue::Null)}),
        ("setSingleLine", "(Z)V", |vm,a| {set(vm,a[0],"singleLine",a[1]); Ok(JValue::Null)}),
        ("setAllCaps", "(Z)V", |vm,a| {set(vm,a[0],"allCaps",a[1]); Ok(JValue::Null)}),
        ("isAllCaps", "()Z", |vm,a| Ok(JValue::Int(get(vm,a[0],"allCaps").as_int()))),
        ("setTransformationMethod", "(Landroid/text/method/TransformationMethod;)V", |vm,a| {
            set(vm, a[0], "transformationMethod", a[1]);
            if matches!(text(vm, get(vm, a[0], "kind")).as_str(), "text" | "password") {
                refresh_text_input_kind(vm, a[0])?;
            }
            Ok(JValue::Null)
        }),
        ("addTextChangedListener", "(Landroid/text/TextWatcher;)V", |vm,a| {
            let mut watchers = list(vm,get(vm,a[0],"watchers"));
            if watchers.len() >= 64 { return Err(failure(vm,"text listener limit")); }
            watchers.push(a[1]);
            let items = array(vm,watchers)?;
            set(vm,a[0],"watchers",items);
            Ok(JValue::Null)
        }),
        ("removeTextChangedListener", "(Landroid/text/TextWatcher;)V", |vm,a| {
            let mut watchers = list(vm,get(vm,a[0],"watchers"));
            watchers.retain(|v| *v != a[1]);
            let items = array(vm,watchers)?;
            set(vm,a[0],"watchers",items);
            Ok(JValue::Null)
        }),
    ] {
        register(vm, "Landroid/widget/TextView;", name, sig, true, f)?;
    }
    register(
        vm,
        "Landroid/widget/EditText;",
        "getText",
        "()Landroid/text/Editable;",
        true,
        editable,
    )?;
    for signature in ["(I)V", "(II)V"] {
        register(
            vm,
            "Landroid/widget/EditText;",
            "setSelection",
            signature,
            true,
            select_text,
        )?;
    }
    register_methods(vm, "Landroid/widget/TextView;", true, &[
        (
            "getSelectionStart",
            "()I",
            |vm, a| Ok(JValue::Int(get(vm, a[0], "selectionStart").as_int())),
        ),
        ("getSelectionEnd", "()I", |vm, a| Ok(JValue::Int(get(vm, a[0], "selectionEnd").as_int()))),
    ])?;
    Ok(())
}
