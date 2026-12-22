//! Headless styled text. Android span offsets count UTF-16 code units.
use crate::vm::native::*;

const BUILDER: &str = "Landroid/text/SpannableStringBuilder;";
const COLOR: &str = "Landroid/text/style/ForegroundColorSpan;";

fn notify_editor(vm: &mut Vm, receiver: JValue) -> R {
    let owner = vm
        .instance_field(receiver.as_obj(), "editor")
        .unwrap_or(JValue::Null);
    if !owner.is_null_ref() {
        let text = charseq_of(vm, receiver)?;
        let value = vm.alloc_string(&text);
        inv_virt(
            vm,
            owner,
            "setText",
            "(Ljava/lang/CharSequence;)V",
            &[value],
        )?;
    }
    Ok(receiver)
}

fn replace(vm: &mut Vm, a: &[JValue]) -> R {
    let mut units = u16(&charseq_of(vm, a[0])?);
    let (start, end) = (a[1].as_int(), a[2].as_int());
    if start < 0 || start > end || end as usize > units.len() {
        return Err(ioobe(vm, end));
    }
    let replacement = charseq_of(vm, a[3])?;
    let inserted = u16len(&replacement) as i32;
    units.splice(start as usize..end as usize, replacement.encode_utf16());
    require_payload!(mut vm, a[0] => Native::StyledText { text, spans });
    *text = u16str(&units);
    let adjust = |position: i32, after: bool| {
        if position < start {
            position
        } else if position > end {
            position - (end - start) + inserted
        } else if after || (position == end && start != end) {
            start + inserted
        } else {
            start
        }
    };
    spans.retain_mut(|(_, left, right, flags)| {
        *left = adjust(*left, *flags & 0xf0 == 0x20);
        *right = adjust(*right, *flags & 0x0f == 2);
        *left < *right || (*left == *right && *flags & 0x33 != 0x21)
    });
    notify_editor(vm, a[0])
}

fn delete(vm: &mut Vm, a: &[JValue]) -> R {
    let empty = vm.alloc_string("");
    replace(vm, &[a[0], a[1], a[2], empty])
}

fn clear(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(mut vm, a[0] => Native::StyledText { text, spans });
    text.clear();
    spans.retain_mut(|(_, start, end, flags)| {
        *start = 0;
        *end = 0;
        *flags & 0x33 != 0x21
    });
    notify_editor(vm, a[0])?;
    Ok(JValue::Null)
}

fn append(vm: &mut Vm, a: &[JValue]) -> R {
    let extra = if a[1].is_null_ref() {
        "null".to_owned()
    } else {
        charseq_of(vm, a[1])?
    };
    require_payload!(mut vm, a[0] => Native::StyledText { text, spans });
    if !spans.is_empty() {
        let old = u16len(text) as i32;
        let delta = u16len(&extra) as i32;
        for (_, start, end, flags) in spans {
            if *start == old && *flags & 0xf0 == 0x20 {
                *start += delta;
            }
            if *end == old && *flags & 0x0f == 2 {
                *end += delta;
            }
        }
    }
    text.push_str(&extra);
    notify_editor(vm, a[0])
}

fn init(vm: &mut Vm, a: &[JValue]) -> R {
    if a.len() > 1 {
        if a[1].is_null_ref() {
            return Err(npe(vm));
        }
        append(vm, a)?;
    }
    Ok(JValue::Null)
}

fn set_span(vm: &mut Vm, a: &[JValue]) -> R {
    let (start, end, flags) = (a[2].as_int(), a[3].as_int(), a[4].as_int());
    require_payload!(mut vm, a[0] => Native::StyledText { text, spans });
    if start < 0 || start > end || end as usize > u16len(text) {
        return Err(ioobe(vm, end));
    }
    if start == end && flags & 0x33 == 0x21 {
        return Ok(JValue::Null);
    }
    let entry = (a[1], start, end, flags);
    if let Some(existing) = spans.iter_mut().find(|s| s.0 == a[1]) {
        *existing = entry;
    } else {
        spans.push(entry);
    }
    Ok(JValue::Null)
}

fn span_info(vm: &mut Vm, a: &[JValue], field: usize) -> R {
    require_payload!(vm, a[0] => Native::StyledText { spans, .. });
    let result = spans
        .iter()
        .find(|s| s.0 == a[1])
        .map(|s| [s.1, s.2, s.3][field]);
    Ok(JValue::Int(result.unwrap_or(if field == 2 {
        0
    } else {
        -1
    })))
}

// A SpannableString permits span edits but not text mutation.
macro_rules! span_methods {
    ($owner:expr) => {
        &[
            ne!(
                $owner,
                "subSequence",
                "(II)Ljava/lang/CharSequence;",
                true,
                |vm, a| {
                    let units = u16(&charseq_of(vm, a[0])?);
                    let range = a[1].as_int() as usize..a[2].as_int() as usize;
                    let Some(slice) = units.get(range) else {
                        return Err(ioobe(vm, a[2].as_int()));
                    };
                    Ok(vm.alloc_string(&u16str(slice)))
                }
            ),
            ne!(
                $owner,
                "setSpan",
                "(Ljava/lang/Object;III)V",
                true,
                set_span
            ),
            ne!(
                $owner,
                "getSpanStart",
                "(Ljava/lang/Object;)I",
                true,
                |vm, a| span_info(vm, a, 0)
            ),
            ne!(
                $owner,
                "getSpanEnd",
                "(Ljava/lang/Object;)I",
                true,
                |vm, a| span_info(vm, a, 1)
            ),
            ne!(
                $owner,
                "getSpanFlags",
                "(Ljava/lang/Object;)I",
                true,
                |vm, a| span_info(vm, a, 2)
            ),
            ne!(
                $owner,
                "removeSpan",
                "(Ljava/lang/Object;)V",
                true,
                |vm, a| {
                    require_payload!(mut vm, a[0] => Native::StyledText { spans, .. });
                    spans.retain(|s| s.0 != a[1]);
                    Ok(JValue::Null)
                }
            ),
            ne!($owner, "length", "()I", true, |vm, a| {
                require_payload!(vm, a[0] => Native::StyledText { text, .. });
                Ok(JValue::Int(u16len(text) as i32))
            }),
            ne!($owner, "charAt", "(I)C", true, |vm, a| {
                require_payload!(vm, a[0] => Native::StyledText { text, .. });
                let index = a[1].as_int();
                match text.encode_utf16().nth(index as usize) {
                    Some(unit) => Ok(JValue::Int(unit.into())),
                    None => Err(ioobe(vm, index)),
                }
            }),
            ne!($owner, "toString", "()Ljava/lang/String;", true, |vm, a| {
                let text = charseq_of(vm, a[0])?;
                Ok(vm.alloc_string(&text))
            }),
        ]
    };
}

const FIXED: &str = "Landroid/text/SpannableString;";
pub(crate) const FIXED_TABLE: &[NativeEntry] = span_methods!(FIXED);
pub(crate) const BUILDER_TABLE: &[NativeEntry] = span_methods!(BUILDER);

fn fixed_init(vm: &mut Vm, a: &[JValue]) -> R {
    let text = charseq_of(vm, a[1])?;
    let spans = match payload(vm, a[1]) {
        Some(Native::StyledText { spans, .. }) => spans.clone(),
        _ => Vec::new(),
    };
    require_payload!(mut vm, a[0] => target);
    *target = Native::StyledText { text, spans };
    Ok(JValue::Null)
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Landroid/text/style/RelativeSizeSpan;"]
        instance "<init>" "(F)V" => |vm, a| super::widget_state::store(vm, a, "sizeChange");
        instance "getSizeChange" "()F" => |vm, a| super::widget_state::read(vm, a, "sizeChange");
    [BUILDER]
        instance "append" "(C)Landroid/text/SpannableStringBuilder;" => |vm, a| {
            let text = vm.alloc_string(&u16str(&[a[1].as_int() as u16]));
            append(vm, &[a[0], text])
        };
    [FIXED] instance "<init>" "(Ljava/lang/CharSequence;)V" => fixed_init;
    [BUILDER]
        instance "clear" "()V" => rooted_native!(clear);
        instance "delete" ["(II)Landroid/text/SpannableStringBuilder;", "(II)Landroid/text/Editable;"] => rooted_native!(delete);
        instance "replace" "(IILjava/lang/CharSequence;)Landroid/text/Editable;" => rooted_native!(replace);
        instance "replace" "(IILjava/lang/CharSequence;)Landroid/text/SpannableStringBuilder;" => rooted_native!(replace);
        instance "<init>" ["()V", "(Ljava/lang/CharSequence;)V"] => init;
        instance "append" "(Ljava/lang/CharSequence;)Landroid/text/SpannableStringBuilder;" => append;
        instance "append" "(Ljava/lang/CharSequence;)Ljava/lang/Appendable;" => append;
    [COLOR]
        instance "<init>" "(I)V" => |vm, a| {
            require_payload!(mut vm, a[0] => Native::ForegroundColor(color));
            *color = a[1].as_int();
            Ok(JValue::Null)
        };
        instance "getForegroundColor" "()I" => |vm, a| {
            require_payload!(vm, a[0] => Native::ForegroundColor(color));
            Ok(JValue::Int(*color))
        };
};

#[test]
fn span_positions_are_utf16_and_track_inclusive_ends() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let mut new = |name| {
        let id = vm.ensure_class_by_desc(name).unwrap();
        JValue::Obj(vm.alloc_instance(id).unwrap())
    };
    let builder = new(BUILDER);
    let span = new(COLOR);
    let text = vm.alloc_string("x😀");
    append(&mut vm, &[builder, text]).unwrap();
    assert_eq!(
        vm.invoke_virtual_args(builder, "length", "()I", vec![])
            .unwrap(),
        JValue::Int(3)
    );
    let int = JValue::Int;
    set_span(&mut vm, &[builder, span, int(1), int(3), int(0x12)]).unwrap();
    append(&mut vm, &[builder, text]).unwrap();
    assert_eq!(span_info(&mut vm, &[builder, span], 1).unwrap(), int(6));
    assert_eq!(charseq_of(&mut vm, builder).unwrap(), "x😀x😀");
    let delete = "(II)Landroid/text/SpannableStringBuilder;";
    assert_eq!(
        vm.invoke_virtual_args(builder, "delete", delete, vec![int(1), int(3)])
            .unwrap(),
        builder
    );
    assert_eq!(charseq_of(&mut vm, builder).unwrap(), "xx😀");
    assert_eq!(span_info(&mut vm, &[builder, span], 1).unwrap(), int(4));
    assert!(vm
        .invoke_virtual_args(builder, "delete", delete, vec![int(2), int(1)])
        .is_err());
    assert!(set_span(&mut vm, &[builder, span, int(-1), int(3), int(0)]).is_err());
}

#[test]
fn fixed_text_copies_spans_and_supports_case_insensitive_prefixes() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let source = alloc(
        &mut vm,
        BUILDER,
        Native::StyledText {
            text: "Hello".into(),
            spans: vec![],
        },
    )
    .unwrap();
    let span = vm.alloc_string("style");
    set_span(
        &mut vm,
        &[
            source,
            span,
            JValue::Int(0),
            JValue::Int(5),
            JValue::Int(0x21),
        ],
    )
    .unwrap();
    let fixed = alloc(&mut vm, FIXED, Native::Opaque).unwrap();
    fixed_init(&mut vm, &[fixed, source]).unwrap();
    clear(&mut vm, &[source]).unwrap();
    let end = vm
        .invoke_virtual_args(fixed, "getSpanEnd", "(Ljava/lang/Object;)I", vec![span])
        .unwrap();
    assert_eq!(end, JValue::Int(5));
    assert_eq!(charseq_of(&mut vm, fixed).unwrap(), "Hello");
    #[cfg(feature = "kotlin")]
    {
        let prefix = vm.alloc_string("he");
        let matches = vm
            .invoke_static(
                "Lkotlin/text/StringsKt;",
                "startsWith",
                "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;Z)Z",
                vec![fixed, prefix, JValue::Int(1)],
            )
            .unwrap();
        assert_eq!(matches, JValue::Int(1));
    }
}
