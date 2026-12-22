//! Lightweight Android framework fallbacks for services without a native renderer.

use super::*;

pub(super) fn log_stack_trace(vm: &mut Vm, args: &[JValue]) -> R {
    use std::fmt::Write;
    let mut current = args[0];
    let mut seen = std::collections::HashSet::new();
    let mut output = String::new();
    while !current.is_null_ref() && seen.insert(current.as_obj()) {
        let Some(Native::Throwable {
            message,
            cause,
            trace,
        }) = payload(vm, current)
        else {
            break;
        };
        let class = &vm.classes[obj_class(vm, current.as_obj()) as usize];
        let desc = vm.str_of(class.descriptor);
        if desc == "Ljava/net/UnknownHostException;" {
            return Ok(vm.alloc_string(""));
        }
        if !output.is_empty() {
            output.push_str("Caused by: ");
        }
        output.push_str(&desc[1..desc.len() - 1].replace('/', "."));
        if let Some(message) = message {
            output.push_str(": ");
            output.push_str(message);
        }
        output.push('\n');
        for &(class, slot, pc) in trace.iter() {
            let class = &vm.classes[class as usize];
            let method = &class.methods[slot as usize];
            let desc = vm.str_of(class.descriptor);
            let name = desc[1..desc.len() - 1].replace('/', ".");
            let file = vm.class_source_file(desc).unwrap_or("Unknown Source");
            let line = method.code.as_ref().and_then(|code| code.source_line(pc));
            let _ = write!(output, "\tat {name}.{}({file}", vm.str_of(method.name));
            if let Some(line) = line {
                let _ = write!(output, ":{line}");
            }
            output.push_str(")\n");
        }
        current = *cause;
    }
    Ok(vm.alloc_string(&output))
}

#[test]
fn android_log_returns_trace_without_writing_to_host() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let error = JValue::Obj(vm.throwable_of("Ljava/lang/IllegalStateException;", "example"));
    let text = log_stack_trace(&mut vm, &[error]).unwrap();
    assert_eq!(
        peek_str(&vm, text),
        Some("java.lang.IllegalStateException: example\n")
    );
    let empty = log_stack_trace(&mut vm, &[JValue::Null]).unwrap();
    assert_eq!(peek_str(&vm, empty), Some(""));
}

/// `Log.e(tag, msg, throwable)` — android log; swallowed on the host.
pub(crate) fn log_error(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Int(0))
}
/// Generic empty-string stub for string getters.
pub(super) fn ui_empty_string(vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(new_str(vm, ""))
}

/// `Toast.makeText(Context, CharSequence, int) -> Toast`.
pub(super) fn toast_make_text(vm: &mut Vm, args: &[JValue]) -> R {
    let toast = opaque_object(vm, "Landroid/widget/Toast;")?;
    vm.instance_field_set(toast.as_obj(), "message", args[1]);
    vm.instance_field_set(toast.as_obj(), "duration", args[2]);
    Ok(toast)
}

// Headless hosts retain request state, never forward guest text to the OS.
pub(super) fn toast_visibility<const SHOWN: bool>(vm: &mut Vm, a: &[JValue]) -> R {
    if !vm.instance_field_set(a[0].as_obj(), "shown", JValue::Int(i32::from(SHOWN))) {
        return Err(iae(vm, "unexpected toast receiver"));
    }
    Ok(JValue::Null)
}

// ---------------------------------------------------------------------------
// android.os / Looper / Handler
// ---------------------------------------------------------------------------

/// `Looper.getMainLooper()` / `Looper.myLooper()`.
pub(super) fn looper_instance(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(vm, "Landroid/os/Looper;")
}

/// `ParcelFileDescriptor.open(File, int)`: opaque handle (pdf renderers are
/// stubbed anyway).
pub(super) fn parcel_fd_open(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(vm, "Landroid/os/ParcelFileDescriptor;")
}

// ---------------------------------------------------------------------------
// android.webkit stubs (no real webview on the host)
// ---------------------------------------------------------------------------

/// `ConsoleMessage$MessageLevel.values()`: the real five levels.
pub(super) fn console_message_level_values(vm: &mut Vm, _args: &[JValue]) -> R {
    let levels = [
        ("DEBUG", 0),
        ("ERROR", 1),
        ("WARNING", 2),
        ("LOG", 3),
        ("TIP", 4),
    ];
    let values = levels
        .iter()
        .map(|(name, ordinal)| {
            alloc(
                vm,
                "Landroid/webkit/ConsoleMessage$MessageLevel;",
                Native::Enum {
                    name: (*name).to_string(),
                    ordinal: *ordinal,
                },
            )
        })
        .collect::<Result<Vec<_>, NatErr>>()?;
    alloc_arr(
        vm,
        "Landroid/webkit/ConsoleMessage$MessageLevel;",
        values.len(),
        move || ArrayData::Obj(values),
    )
}

/// `URLUtil.isValidUrl(String)`: scheme prefix check.
pub(super) fn url_util_valid_url(vm: &mut Vm, args: &[JValue]) -> R {
    let url = jstr(vm, args[0]).unwrap_or_default().to_ascii_lowercase();
    let valid = ["http://", "https://", "file://", "content://", "ftp://"]
        .iter()
        .any(|prefix| url.starts_with(prefix));
    Ok(JValue::Int(i32::from(valid)))
}

/// `CookieManager.getInstance() -> CookieManager`.
pub(super) fn cookie_manager_instance(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(vm, "Landroid/webkit/CookieManager;")
}
/// `Html.fromHtml(String, int)`: returns the tag-stripped text as a String.
pub(super) fn html_from_html(vm: &mut Vm, args: &[JValue]) -> R {
    let html = jstr(vm, args[0])?;
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    let text = out
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ");
    Ok(new_str(vm, &text))
}

/// Chained `StaticLayout$Builder` setters: keep the builder payload as-is.
pub(super) fn static_layout_builder_set(_vm: &mut Vm, args: &[JValue]) -> R {
    Ok(args[0])
}

/// `StaticLayout$Builder.obtain(CharSequence, int, int, TextPaint, int)`:
/// a fresh opaque builder (the host renders no text).
pub(super) fn static_layout_builder_obtain_cs(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(vm, "Landroid/text/StaticLayout$Builder;")
}

// ---------------------------------------------------------------------------
// android.graphics leftovers (not in graphics.rs)
// ---------------------------------------------------------------------------

pub(super) fn typeface_create_from_file(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(vm, "Landroid/graphics/Typeface;")
}

// ---------------------------------------------------------------------------
// android.icu.text stubs
// ---------------------------------------------------------------------------

pub(super) fn break_iterator_instance(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(vm, "Landroid/icu/text/BreakIterator;")
}

/// `BreakIterator.first()`: text boundaries are not computed; 0 = start.
pub(super) fn break_iterator_first(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Int(0))
}

/// `BreakIterator.next()`: no boundary past the start (DONE = -1).
pub(super) fn break_iterator_next(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Int(-1))
}

/// `Normalizer2.normalize(CharSequence)`: without normalization, identity.
pub(super) fn normalizer2_normalize(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[1])?;
    Ok(new_str(vm, &s))
}

/// `SearchIterator.first()` / `next()`: no matches ever (DONE = -1).
pub(super) fn search_iterator_done(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Int(-1))
}
pub(crate) fn elpased_realtime(_vm: &mut Vm, _args: &[JValue]) -> R {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let millis = i64::try_from(
        START
            .get_or_init(std::time::Instant::now)
            .elapsed()
            .as_millis(),
    )
    .unwrap_or(i64::MAX);
    Ok(JValue::Long(millis))
}
