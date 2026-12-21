//! Native methods on the shared Android View surface.
use super::*;

pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    let view = "Landroid/view/View;";
    super::accessibility::install(vm)?;
    super::observer::install(vm)?;
    const CONFIG: &str = "Landroid/view/ViewConfiguration;";
    register(vm, CONFIG, "get", "(Landroid/content/Context;)Landroid/view/ViewConfiguration;", false, |vm, _| {
        allocate(vm, CONFIG)
    })?;
    // The settings renderer exposes a unit density (see resources::metrics).
    register(vm, CONFIG, "getScaledTouchSlop", "()I", true, |_, _| Ok(JValue::Int(8)))?;
    register_methods(vm, view, true, &[
        ("setId", "(I)V", set_id),
        ("getId", "()I", get_id),
        ("getContext", "()Landroid/content/Context;", context),
        (
            "findViewWithTag",
            "(Ljava/lang/Object;)Landroid/view/View;",
            find_tag,
        ),
        ("findViewById", "(I)Landroid/view/View;", find),
        (
            "setOnClickListener",
            "(Landroid/view/View$OnClickListener;)V",
            click_set,
        ),
        ("performClick", "()Z", click),
        (
            "setOnLongClickListener",
            "(Landroid/view/View$OnLongClickListener;)V",
            |vm, a| {
                set(vm, a[0], "longClick", a[1]);
                if !a[1].is_null_ref() {
                    set(vm, a[0], "longClickable", JValue::Int(1));
                }
                Ok(JValue::Null)
            },
        ),
        ("performLongClick", "()Z", |vm, a| {
            let handler = get(vm, a[0], "longClick");
            if handler.is_null_ref() {
                return Ok(JValue::Int(0));
            }
            invoke(
                vm,
                handler,
                "onLongClick",
                "(Landroid/view/View;)Z",
                vec![a[0]],
            )
        }),
        ("setPressed", "(Z)V", |vm, a| {
            set(vm, a[0], "pressed", a[1]);
            Ok(JValue::Null)
        }),
        ("isPressed", "()Z", |vm, a| {
            Ok(JValue::Int(get(vm, a[0], "pressed").as_int()))
        }),
        ("setEnabled", "(Z)V", enabled),
        ("isEnabled", "()Z", is_enabled),
        (
            "setLayoutParams",
            "(Landroid/view/ViewGroup$LayoutParams;)V",
            layout::params,
        ),
        (
            "getLayoutParams",
            "()Landroid/view/ViewGroup$LayoutParams;",
            layout::get_params,
        ),
        ("post", "(Ljava/lang/Runnable;)Z", post),
        ("setPadding", "(IIII)V", set_padding),
        ("getPaddingLeft", "()I", |vm, a| {
            Ok(JValue::Int(get(vm, a[0], "paddingLeft").as_int()))
        }),
        ("getPaddingTop", "()I", |vm, a| {
            Ok(JValue::Int(get(vm, a[0], "paddingTop").as_int()))
        }),
        ("getPaddingRight", "()I", |vm, a| {
            Ok(JValue::Int(get(vm, a[0], "paddingRight").as_int()))
        }),
        ("getPaddingBottom", "()I", |vm, a| {
            Ok(JValue::Int(get(vm, a[0], "paddingBottom").as_int()))
        }),
    ])?;
    macro_rules! focus_id {
        ($setter:literal, $getter:literal, $key:literal) => {
            register_methods(vm, view, true, &[
                ($setter, "(I)V", |vm, a| {
                    set(vm, a[0], $key, a[1]);
                    Ok(JValue::Null)
                }),
                ($getter, "()I", |vm, a| {
                    Ok(match get(vm, a[0], $key) {
                        JValue::Null => JValue::Int(-1),
                        value => value,
                    })
                }),
            ])?;
        };
    }
    focus_id!("setNextFocusForwardId", "getNextFocusForwardId", "nextForward");
    focus_id!("setNextFocusUpId", "getNextFocusUpId", "nextUp");
    focus_id!("setNextFocusDownId", "getNextFocusDownId", "nextDown");
    focus_id!("setNextFocusLeftId", "getNextFocusLeftId", "nextLeft");
    focus_id!("setNextFocusRightId", "getNextFocusRightId", "nextRight");
    register_methods(vm, view, true, &[
        ("setLongClickable", "(Z)V", |vm, a| {
            set(vm, a[0], "longClickable", a[1]);
            Ok(JValue::Null)
        }),
        ("isLongClickable", "()Z", |vm, a| {
            Ok(JValue::Int(get(vm, a[0], "longClickable").as_int()))
        }),
        ("setSaveEnabled", "(Z)V", |vm, a| {
            set(vm, a[0], "saveEnabled", a[1]);
            Ok(JValue::Null)
        }),
        ("isSaveEnabled", "()Z", |vm, a| {
            Ok(JValue::Int(i32::from(
                get(vm, a[0], "saveEnabled") != JValue::Int(0),
            )))
        }),
        ("setFocusable", "(Z)V", noop),
        // The native renderer owns focus. Projected Android views have no input focus.
        ("hasFocus", "()Z", |_, _| Ok(JValue::Int(0))),
        // Layout is deferred to the host. A view has zero measured size until measure().
        ("getWidth", "()I", |vm, a| view_dimension(vm, a[0], "width")),
        ("getHeight", "()I", |vm, a| view_dimension(vm, a[0], "height")),
        ("getMeasuredWidth", "()I", |vm, a| {
            Ok(JValue::Int(get(vm, a[0], "measuredWidth").as_int()))
        }),
        ("getMeasuredHeight", "()I", |vm, a| {
            Ok(JValue::Int(get(vm, a[0], "measuredHeight").as_int()))
        }),
        ("measure", "(II)V", |vm, a| {
            for (spec, key, min) in [
                (a[1], "measuredWidth", "minimumWidth"),
                (a[2], "measuredHeight", "minimumHeight"),
            ] {
                let mode = (spec.as_int() as u32) >> 30;
                let bound = spec.as_int() & 0x3fffffff;
                let max = if key == "measuredWidth" {
                    "maximumWidth"
                } else {
                    "maximumHeight"
                };
                let desired = get(vm, a[0], min)
                    .as_int()
                    .min(text_input::max_dimension(vm, a[0], max).as_int())
                    .max(0);
                let size = match mode {
                    1 => bound,
                    2 => desired.min(bound),
                    _ => desired,
                };
                set(vm, a[0], key, JValue::Int(size));
            }
            Ok(JValue::Null)
        }),
        ("setMinimumHeight", "(I)V", |vm, a| {
            set(vm, a[0], "minimumHeight", a[1]);
            Ok(JValue::Null)
        }),
        ("setMinimumWidth", "(I)V", |vm, a| {
            set(vm, a[0], "minimumWidth", a[1]);
            Ok(JValue::Null)
        }),
        (
            "setForeground",
            "(Landroid/graphics/drawable/Drawable;)V",
            |vm, a| {
                set(vm, a[0], "foreground", a[1]);
                Ok(JValue::Null)
            },
        ),
        (
            "getForeground",
            "()Landroid/graphics/drawable/Drawable;",
            |vm, a| Ok(get(vm, a[0], "foreground")),
        ),
        ("setWillNotDraw", "(Z)V", |vm, a| {
            set(vm, a[0], "willNotDraw", a[1]);
            Ok(JValue::Null)
        }),
        ("willNotDraw", "()Z", |vm, a| {
            Ok(JValue::Int(i32::from(get(vm, a[0], "willNotDraw").truthy())))
        }),
        ("setBackgroundTintList", "(Landroid/content/res/ColorStateList;)V", |vm, a| {
            set(vm, a[0], "backgroundTint", a[1]);
            Ok(JValue::Null)
        }),
        ("getBackgroundTintList", "()Landroid/content/res/ColorStateList;", |vm, a| {
            Ok(get(vm, a[0], "backgroundTint"))
        }),
        ("setClickable", "(Z)V", noop),
        ("getVisibility", "()I", |vm, a| {
            Ok(JValue::Int(get(vm, a[0], "visibility").as_int()))
        }),
        ("isInTouchMode", "()Z", |vm, _| {
            Ok(JValue::Int(i32::from(vm.device.touchscreen)))
        }),
        ("setElevation", "(F)V", noop),
        ("setClipToOutline", "(Z)V", noop),
        (
            "setOutlineProvider",
            "(Landroid/view/ViewOutlineProvider;)V",
            noop,
        ),
        ("setVerticalScrollBarEnabled", "(Z)V", noop),
        ("setHorizontalScrollBarEnabled", "(Z)V", noop),
        ("setSelected", "(Z)V", |vm,a| {
            set(vm, a[0], "selected", a[1]);
            Ok(JValue::Null)
        }),
        ("isSelected", "()Z", |vm,a| Ok(JValue::Int(get(vm, a[0], "selected").as_int()))),
        ("setTag", "(Ljava/lang/Object;)V", |vm, a| {
            set(vm, a[0], "tag", a[1]);
            Ok(JValue::Null)
        }),
        ("getTag", "()Ljava/lang/Object;", |vm, a| {
            Ok(get(vm, a[0], "tag"))
        }),
        (
            "setOnTouchListener",
            "(Landroid/view/View$OnTouchListener;)V",
            noop,
        ),
        (
            "addOnAttachStateChangeListener",
            "(Landroid/view/View$OnAttachStateChangeListener;)V",
            noop,
        ),
        (
            "removeOnAttachStateChangeListener",
            "(Landroid/view/View$OnAttachStateChangeListener;)V",
            noop,
        ),
        // Layout is owned by the renderer. The guest has no Android pixel bounds.
        (
            "addOnLayoutChangeListener",
            "(Landroid/view/View$OnLayoutChangeListener;)V",
            noop,
        ),
        (
            "removeOnLayoutChangeListener",
            "(Landroid/view/View$OnLayoutChangeListener;)V",
            noop,
        ),
        (
            "setOnApplyWindowInsetsListener",
            "(Landroid/view/View$OnApplyWindowInsetsListener;)V",
            noop,
        ),
        ("invalidate", "()V", noop),
        ("requestLayout", "()V", noop),
        ("setLayerType", "(ILandroid/graphics/Paint;)V", noop),
        // The semantic tree has no Android Choreographer frame. Do not feed
        // self-reposting decorations into the ordinary guest task queue.
        ("postOnAnimation", "(Ljava/lang/Runnable;)V", noop),
        ("setFocusableInTouchMode", "(Z)V", noop),
        ("setBackgroundColor", "(I)V", |vm, a| {
            let drawable = allocate(vm, "Landroid/graphics/drawable/ColorDrawable;")?;
            set(vm, drawable, "color", a[1]);
            set(vm, a[0], "background", drawable);
            Ok(JValue::Null)
        }),
        (
            "setBackground",
            "(Landroid/graphics/drawable/Drawable;)V",
            |vm, a| {
                set(vm, a[0], "background", a[1]);
                Ok(JValue::Null)
            },
        ),
        (
            "getBackground",
            "()Landroid/graphics/drawable/Drawable;",
            |vm, a| Ok(get(vm, a[0], "background")),
        ),
        ("setHorizontalFadingEdgeEnabled", "(Z)V", |vm, a| {
            set(vm, a[0], "horizontalFade", a[1]);
            Ok(JValue::Null)
        }),
        ("isHorizontalFadingEdgeEnabled", "()Z", |vm, a| {
            Ok(JValue::Int(get(vm, a[0], "horizontalFade").as_int()))
        }),
        ("setVerticalFadingEdgeEnabled", "(Z)V", |vm, a| {
            set(vm, a[0], "verticalFade", a[1]);
            Ok(JValue::Null)
        }),
        ("isVerticalFadingEdgeEnabled", "()Z", |vm, a| {
            Ok(JValue::Int(get(vm, a[0], "verticalFade").as_int()))
        }),
        ("scrollTo", "(II)V", scroll_to),
        ("setOnScrollChangeListener", "(Landroid/view/View$OnScrollChangeListener;)V", |vm, a| {
            set(vm, a[0], "scrollChange", a[1]);
            Ok(JValue::Null)
        }),
        ("getScrollX", "()I", |vm, a| {
            Ok(JValue::Int(get(vm, a[0], "scrollX").as_int()))
        }),
        ("getScrollY", "()I", |vm, a| {
            Ok(JValue::Int(get(vm, a[0], "scrollY").as_int()))
        }),
        (
            "setOnFocusChangeListener",
            "(Landroid/view/View$OnFocusChangeListener;)V",
            noop,
        ),
        ("setVisibility", "(I)V", visibility),
    ])?;
    register(
        vm,
        "Landroid/view/View;",
        "generateViewId",
        "()I",
        false,
        generated_id,
    )?;
    Ok(())
}
