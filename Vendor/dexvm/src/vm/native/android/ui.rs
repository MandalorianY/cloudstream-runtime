//! Android UI bindings. Guest widget trees retain callbacks and content; the host renders the browser.
use super::*;

mod dialogs;
mod views;
mod windows;

use dialogs::*;
use views::*;
use windows::*;

pub(crate) use dialogs::present_settings_page;
pub(super) use dialogs::{cancel, dialog_action};
pub(super) use views::{child_at, child_count, get_alpha, set_alpha};

// These properties do not render an Android window or influence page execution.
// Local state transitions run immediately after a property write. Setters
// that invoke guest callbacks or contact the host stay explicit.
// Preserve raw register bits for float and reference slots.
trait PropertySlot {
    fn read_register(self) -> JValue;
    fn write_register(&mut self, value: JValue);
}
impl PropertySlot for JValue {
    fn read_register(self) -> JValue {
        self
    }
    fn write_register(&mut self, value: JValue) {
        *self = value;
    }
}
impl PropertySlot for i32 {
    fn read_register(self) -> JValue {
        JValue::Int(self)
    }
    fn write_register(&mut self, value: JValue) {
        *self = value.as_int();
    }
}
impl PropertySlot for bool {
    fn read_register(self) -> JValue {
        JValue::Int(self.into())
    }
    fn write_register(&mut self, value: JValue) {
        *self = value.as_int() != 0;
    }
}

macro_rules! fluent {
    ($set:expr) => {
        |vm, args| {
            $set(vm, args)?;
            Ok(args[0])
        }
    };
}

// Registration only stores the listener. Invocation stays in the corresponding
// lifecycle transition, where callbacks can re-enter and change the dialog.
macro_rules! dialog_events {
    ($class:expr, $($event:literal => $slot:ident),+) => {
        &[$(ne!($class, concat!("setOn", $event, "Listener"),
            concat!("(Landroid/content/DialogInterface$On", $event, "Listener;)V"),
            true, |vm, a| update_dialog(vm, a, |dialog, value| dialog.$slot = value)
        )),+]
    };
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Lcom/google/android/material/bottomsheet/BottomSheetDialog;"]
        instance "<init>" ["(Landroid/content/Context;)V", "(Landroid/content/Context;I)V"] => dialog_init;
    ["Landroid/view/WindowManager;"]
        instance "getDefaultDisplay" "()Landroid/view/Display;" => |vm,_| opaque_object(vm, "Landroid/view/Display;");
    ["Landroid/graphics/Point;"]
        instance "<init>" "()V" => |vm,a| {
            set_pair(vm,a[0],["x","y"],[JValue::Int(0);2])
        };
    ["Landroid/view/Display;"]
        instance "getSize" "(Landroid/graphics/Point;)V" => |vm,a| {
            let metrics = resources_display_metrics(vm,a)?.as_obj();
            let size = ["widthPixels","heightPixels"].map(|field| vm.instance_field(metrics,field).unwrap_or(JValue::Int(0)));
            set_pair(vm,a[1],["x","y"],size)
        };
    ["Landroid/view/WindowManager$LayoutParams;"]
        instance "<init>" "(II)V" => |vm,a| {
            set_pair(vm,a[0],["width","height"],[a[1],a[2]])
        };
    ["Landroid/view/Window;"] instance "getInsetsController" "()Landroid/view/WindowInsetsController;" => insets_controller;
    ["Landroid/view/WindowInsetsController;"]
        instance "hide" "(I)V" => |vm,a| inset_mask(vm,a,true);
        instance "show" "(I)V" => |vm,a| inset_mask(vm,a,false);
        instance "setSystemBarsBehavior" "(I)V" => |vm,a| {
            if !vm.instance_field_set(a[0].as_obj(),"behavior",a[1]) { return Err(npe(vm)); }
            Ok(JValue::Null)
        };
        instance "getSystemBarsBehavior" "()I" => |vm,a| {
            vm.instance_field(a[0].as_obj(),"behavior").ok_or_else(|| npe(vm))
        };
    ["Landroid/view/Window;"]
        instance "setAttributes" "(Landroid/view/WindowManager$LayoutParams;)V" => |vm,a| {
            if a[1].is_null_ref() { return Err(npe(vm)); }
            let dest = window_attributes(vm,a)?.as_obj();
            for field in ["x","y","width","height","flags","gravity","dimAmount","windowAnimations","softInputMode"] {
                if let Some(value) = vm.instance_field(a[1].as_obj(),field) { vm.instance_field_set(dest,field,value); }
            }
            Ok(JValue::Null)
        };
        instance "setBackgroundDrawableResource" "(I)V" => |vm,a| {
            let decor = window_decor(vm,a)?;
            let props = properties(vm,decor)?;
            props.background = JValue::Null;
            props.background_resource = a[1].as_int();
            Ok(JValue::Null)
        };
    ["Landroid/widget/ScrollView;"] instance "<init>" "(Landroid/content/Context;)V" => view_init;
    ["Landroid/app/Dialog;"]
        instance "setContentView" "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V" => |vm,a| {
            properties(vm,a[1])?.layout = a[2];
            content(vm,a)
        };
        instance "setCanceledOnTouchOutside" "(Z)V" => |vm,a| {
            let Some(Native::AndroidDialog(dialog)) = payload_mut(vm,a[0]) else { return Err(npe(vm)) };
            dialog.outside_cancel = a[1].as_int() != 0;
            dialog.cancelable |= dialog.outside_cancel;
            Ok(JValue::Null)
        };
    ["Landroid/app/AlertDialog$Builder;"]
        instance "setOnDismissListener" "(Landroid/content/DialogInterface$OnDismissListener;)Landroid/app/AlertDialog$Builder;" => |vm,a| {
            update_dialog(vm, a, |dialog, value| dialog.dismiss = value)?;
            Ok(a[0])
        };
    ["Landroid/view/WindowInsets$Type;"]
        static "statusBars" "()I" => return_int::<1>;
        static "navigationBars" "()I" => |_,_| Ok(JValue::Int(2));
        static "systemBars" "()I" => |_,_| Ok(JValue::Int(7));
        static "ime" "()I" => |_,_| Ok(JValue::Int(8));
        static "displayCutout" "()I" => |_,_| Ok(JValue::Int(128));
    ["Landroid/view/View;"]
        property "setMinimumHeight" ("getMinimumHeight", "I", minimum[1]) => properties;
        property "setMinimumWidth" ("getMinimumWidth", "I", minimum[0]) => properties;
        property "setSystemUiVisibility" ("getSystemUiVisibility", "I", system_ui) => properties;
        property "setVisibility" ("getVisibility", "I", visibility) => properties;
    ["Landroid/view/Window;"]
        instance "getAttributes" "()Landroid/view/WindowManager$LayoutParams;" => window_attributes;
        instance "setBackgroundDrawable" "(Landroid/graphics/drawable/Drawable;)V" => |vm, a| {
            let decor = window_decor(vm, a)?;
            properties(vm, decor)?.background = a[1];
            Ok(JValue::Null)
        };
        instance "addFlags" "(I)V" => |vm, a| window_flags(vm, a, a[1].as_int(), a[1].as_int());
        instance "clearFlags" "(I)V" => |vm, a| window_flags(vm, a, 0, a[1].as_int());
        instance "setFlags" "(II)V" => |vm, a| window_flags(vm, a, a[1].as_int(), a[2].as_int());
        instance "setLayout" "(II)V" => |vm, a| update_window(vm, a, &["width", "height"]);
        instance "setGravity" "(I)V" => |vm, a| update_window(vm, a, &["gravity"]);
        instance "setDimAmount" "(F)V" => |vm, a| update_window(vm, a, &["dimAmount"]);
        instance "setWindowAnimations" "(I)V" => |vm, a| update_window(vm, a, &["windowAnimations"]);
        instance "setSoftInputMode" "(I)V" => |vm, a| update_window(vm, a, &["softInputMode"]);
    ["Landroid/widget/TextView;"]
        instance "setLineSpacing" "(FF)V" => |vm, a| {
            properties(vm, a[0])?.line_spacing = [a[1], a[2]];
            Ok(JValue::Null)
        };
        instance "getLineSpacingExtra" "()F" => |vm, a| Ok(properties(vm, a[0])?.line_spacing[0]);
        instance "getLineSpacingMultiplier" "()F" => |vm, a| Ok(properties(vm, a[0])?.line_spacing[1]);
    ["Landroid/view/View;"]
        property "setClickable" ("isClickable", "Z", clickable) => properties;
        property "setClipToOutline" ("getClipToOutline", "Z", clip_to_outline) => properties;
    ["Landroid/widget/TextView;"]
        property "setAllCaps" ("isAllCaps", "Z", all_caps, |p| {
            p.transformation = JValue::Null;
        }) => properties;
    ["Landroid/widget/LinearLayout;"]
        property "setWeightSum" ("getWeightSum", "F", weight_sum) => properties;
    ["Landroid/view/View;"]
        property "setLayoutParams" ("getLayoutParams", "Landroid/view/ViewGroup$LayoutParams;", layout) => properties;
        property "setTag" ("getTag", "Ljava/lang/Object;", tag) => properties;
        property "setBackground" ("getBackground", "Landroid/graphics/drawable/Drawable;", background) => properties;
        property "setElevation" ("getElevation", "F", elevation) => properties;
        property "setTranslationX" ("getTranslationX", "F", translation_x) => properties;
    ["Landroid/widget/TextView;"]
        property "setMaxLines" ("getMaxLines", "I", max_lines) => properties;
    // Keep the guest's request per activity. Physical rotation belongs to the host.
    ["Landroid/app/Activity;"]
        instance "getRequestedOrientation" "()I" => |vm, a| {
            require_payload!(vm, a[0] => Native::Activity { requested_orientation, .. });
            Ok(JValue::Int(*requested_orientation))
        };
        instance "setRequestedOrientation" "(I)V" => |vm, a| {
            require_payload!(mut vm, a[0] => Native::Activity { requested_orientation, .. });
            *requested_orientation = a[1].as_int();
            Ok(JValue::Null)
        };
        instance "getWindow" "()Landroid/view/Window;" => activity_window;
    ["Landroid/view/Window;"] instance "getDecorView" "()Landroid/view/View;" => window_decor;
    ["Landroid/app/Activity;"]
        instance "findViewById" "(I)Landroid/view/View;" => activity_find_view;
        instance "getCurrentFocus" "()Landroid/view/View;" => getter!(Activity { focused_view, .. } => *focused_view);
    ["Landroid/view/View;"]
        instance "getParent" "()Landroid/view/ViewParent;" => |vm, args| Ok(parent_of(vm, args[0]));
        instance "hasFocus" "()Z" => has_focus;
        // A detached renderer cannot receive native Apple keyboard input.
        instance "isAttachedToWindow" "()Z" => browser_attached;
        instance "setTranslationY" "(F)V" => return_void;
        instance "setImportantForAccessibility" "(I)V" => return_void;
        instance "setOnKeyListener" "(Landroid/view/View$OnKeyListener;)V" => return_void;
    ["Landroid/view/ViewGroup;"] instance "removeView" "(Landroid/view/View;)V" => remove;
    ["Landroid/widget/ProgressBar;"]
        instance "<init>" ["(Landroid/content/Context;)V", "(Landroid/content/Context;Landroid/util/AttributeSet;I)V"] => view_init;
        property "setIndeterminate" ("isIndeterminate", "Z", indeterminate) => properties;
    ["Landroid/view/View;"]
        instance "getHandler" "()Landroid/os/Handler;" => view_handler;
        instance "getViewTreeObserver" "()Landroid/view/ViewTreeObserver;" => tree_observer;
    ["Landroid/view/ViewTreeObserver;"]
        instance "addOnGlobalLayoutListener" "(Landroid/view/ViewTreeObserver$OnGlobalLayoutListener;)V" => layout_listener::<true>;
        instance "removeOnGlobalLayoutListener" "(Landroid/view/ViewTreeObserver$OnGlobalLayoutListener;)V" => layout_listener::<false>;
    ["Landroid/view/View;"]
        instance "getWidth" "()I" => dimension::<true>;
        instance "getHeight" "()I" => dimension::<false>;
    ["Landroidx/appcompat/app/AlertDialog$Builder;"]
        instance "<init>" "(Landroid/content/Context;)V" => dialog_init;
        instance "setView" "(Landroid/view/View;)Landroidx/appcompat/app/AlertDialog$Builder;" => fluent!(content);
        instance "setCancelable" "(Z)Landroidx/appcompat/app/AlertDialog$Builder;" => fluent!(cancelable);
        instance "create" "()Landroidx/appcompat/app/AlertDialog;" => |vm, a| builder_create(vm, a, "Landroidx/appcompat/app/AlertDialog;");
    ["Landroid/app/AlertDialog$Builder;"]
        instance "setCancelable" "(Z)Landroid/app/AlertDialog$Builder;" => fluent!(cancelable);
        instance "<init>" "(Landroid/content/Context;)V" => dialog_init;
        instance "setTitle" "(Ljava/lang/CharSequence;)Landroid/app/AlertDialog$Builder;" => fluent!(set_title);
        instance "setView" "(Landroid/view/View;)Landroid/app/AlertDialog$Builder;" => fluent!(content);
        instance "setNegativeButton" "(ILandroid/content/DialogInterface$OnClickListener;)Landroid/app/AlertDialog$Builder;" => builder_negative_button;
        instance "create" "()Landroid/app/AlertDialog;" => |vm, a| builder_create(vm, a, "Landroid/app/AlertDialog;");
    ["Landroid/app/AlertDialog;"] instance "getButton" "(I)Landroid/widget/Button;" => dialog_button;
    ["Landroid/app/Dialog;"]
        family dialog_events ("Show" => on_show, "Key" => key_listener);
        instance "isShowing" "()Z" => is_showing;
    ["Landroid/view/View;"]
        instance "<init>" "(Landroid/content/Context;)V" => view_init;
        instance "getContext" "()Landroid/content/Context;" => context;
    ["Landroid/widget/FrameLayout;"] instance "<init>" "(Landroid/content/Context;)V" => view_init;
    ["Landroid/widget/FrameLayout$LayoutParams;"] instance "<init>" "(II)V" => return_void;
    ["Landroid/widget/LinearLayout;"] instance "<init>" "(Landroid/content/Context;)V" => view_init;
    ["Landroid/widget/TextView;"] instance "<init>" "(Landroid/content/Context;)V" => view_init;
    ["Landroid/widget/Button;"] instance "<init>" "(Landroid/content/Context;)V" => view_init;
    ["Landroid/widget/TextView;"]
        instance "setText" "(Ljava/lang/CharSequence;)V" => text_set;
        instance "getText" "()Ljava/lang/CharSequence;" => text_get;
    ["Landroid/view/View;"]
        instance "setOnClickListener" "(Landroid/view/View$OnClickListener;)V" => click_set;
        instance "performClick" "()Z" => click;
        instance "bringToFront" "()V" => bring_to_front;
        instance "setLayoutDirection" "(I)V" => set_direction;
        instance "getLayoutDirection" "()I" => direction;
    ["Landroid/view/ViewGroup;"]
        instance "addView" "(Landroid/view/View;I)V" => add_indexed;
        instance "addView" [
            "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V",
            "(Landroid/view/View;ILandroid/view/ViewGroup$LayoutParams;)V", "(Landroid/view/View;)V",
        ] => add;
        instance "removeAllViews" "()V" => clear;
    ["Landroid/app/Dialog;"]
        instance "<init>" ["(Landroid/content/Context;I)V", "(Landroid/content/Context;)V"] => dialog_init;
        instance "setTitle" "(Ljava/lang/CharSequence;)V" => set_title;
        instance "setContentView" "(Landroid/view/View;)V" => content;
        instance "setCancelable" "(Z)V" => cancelable;
        family dialog_events ("Cancel" => cancel, "Dismiss" => dismiss);
        // Dialog windows hold guest layout state independently of the activity.
        instance "getWindow" "()Landroid/view/Window;" => dialog_window;
        instance "show" "()V" => rooted_native!(show);
        instance "dismiss" "()V" => rooted_native!(dismiss);
        instance "cancel" "()V" => cancel;
    ["Landroid/widget/LinearLayout;"]
        instance "setOrientation" "(I)V" => return_void;
        instance "setGravity" "(I)V" => return_void;
    ["Landroid/widget/TextView;"]
        instance "setGravity" "(I)V" => return_void;
        instance "setTextColor" "(I)V" => return_void;
        instance "setTextSize" "(F)V" => return_void;
    ["Landroid/view/View;"]
        instance "setBackgroundColor" "(I)V" => return_void;
        instance "setPadding" "(IIII)V" => return_void;
        instance "setAlpha" "(F)V" => set_alpha;
        instance "getAlpha" "()F" => get_alpha;
        property "setEnabled" ("isEnabled", "Z", enabled) => properties;
        property "setFocusable" ("isFocusable", "Z", focusable, |p| {
            if !p.focusable { p.touch_focusable = false; }
        }) => properties;
        property "setFocusableInTouchMode" ("isFocusableInTouchMode", "Z", touch_focusable, |p| {
            if p.touch_focusable { p.focusable = true; }
        }) => properties;
    ["Landroid/widget/ProgressBar;"]
        property "setProgressTintList" ("getProgressTintList", "Landroid/content/res/ColorStateList;", progress_tints[0]) => properties;
        property "setIndeterminateTintList" ("getIndeterminateTintList", "Landroid/content/res/ColorStateList;", progress_tints[1]) => properties;
    ["Landroid/widget/TextView;"]
        property "setTransformationMethod" ("getTransformationMethod", "Landroid/text/method/TransformationMethod;", transformation, |p| {
            p.all_caps = JValue::Int(0);
        }) => properties;
    ["Landroid/view/View;"] instance "requestFocus" "()Z" => rooted_native!(focus);
    ["Landroid/widget/LinearLayout$LayoutParams;"] instance "<init>" ["(II)V", "(IIF)V"] => return_void;
    // Headless animation and touch surfaces: state is projected onto the host
    // control tree without running an Android frame or input clock.
    ["Landroid/view/View;"]
        instance "animate" "()Landroid/view/ViewPropertyAnimator;" => |vm, a| {
            let animator = opaque_object(vm, "Landroid/view/ViewPropertyAnimator;")?;
            let id = animator.as_obj();
            vm.instance_field_set(id, "owner", a[0]);
            vm.instance_field_set(id, "hasAlpha", JValue::Int(0));
            vm.instance_field_set(id, "endAction", JValue::Null);
            Ok(animator)
        };
        instance "invalidate" "()V" => return_void;
        instance "postInvalidate" "()V" => return_void;
        instance "setOnTouchListener" "(Landroid/view/View$OnTouchListener;)V" => |vm, a| {
            properties(vm, a[0])?.touch_listener = a[1];
            Ok(JValue::Null)
        };
        instance "dispatchTouchEvent" "(Landroid/view/MotionEvent;)Z" => return_int::<1>;
    ["Landroid/widget/ScrollView;"] instance "fullScroll" "(I)Z" => return_int::<1>;
    ["Landroid/view/ViewPropertyAnimator;"]
        instance "alpha" "(F)Landroid/view/ViewPropertyAnimator;" => |vm, a| {
            let id = a[0].as_obj();
            vm.instance_field_set(id, "alpha", a[1]);
            vm.instance_field_set(id, "hasAlpha", JValue::Int(1));
            Ok(a[0])
        };
        instance "setDuration" "(J)Landroid/view/ViewPropertyAnimator;" => |vm, a| {
            vm.instance_field_set(a[0].as_obj(), "duration", a[1]);
            Ok(a[0])
        };
        instance "setStartDelay" "(J)Landroid/view/ViewPropertyAnimator;" => return_first;
        instance "withEndAction" "(Ljava/lang/Runnable;)Landroid/view/ViewPropertyAnimator;" => |vm, a| {
            vm.instance_field_set(a[0].as_obj(), "endAction", a[1]);
            Ok(a[0])
        };
        instance "withLayer" "()Landroid/view/ViewPropertyAnimator;" => return_first;
        instance "start" "()V" => |vm, a| {
            let id = a[0].as_obj();
            let owner = vm.instance_field(id, "owner").unwrap_or(JValue::Null);
            if vm.instance_field(id, "hasAlpha").map(|v| v.as_int()).unwrap_or(0) != 0 && !owner.is_null_ref() {
                if let JValue::Float(alpha) = vm.instance_field(id, "alpha").unwrap_or(JValue::Null) {
                    properties(vm, owner)?.alpha = alpha;
                }
                vm.instance_field_set(id, "hasAlpha", JValue::Int(0));
            }
            super::animation::commit_scale(vm, a[0], owner)?;
            let callback = vm.instance_field(id, "endAction").unwrap_or(JValue::Null);
            vm.instance_field_set(id, "endAction", JValue::Null);
            if !callback.is_null_ref() {
                inv_virt(vm, callback, "run", "()V", &[])?;
            }
            Ok(JValue::Null)
        };
        instance "cancel" "()V" => |vm, a| {
            let id = a[0].as_obj();
            for key in ["hasScaleX", "hasScaleY", "hasAlpha"] {
                vm.instance_field_set(id, key, JValue::Int(0));
            }
            vm.instance_field_set(id, "endAction", JValue::Null);
            Ok(JValue::Null)
        };
    ["Landroid/view/MotionEvent$PointerCoords;"]
        instance "<init>" "()V" => |vm, a| {
            let id = a[0].as_obj();
            vm.instance_field_set(id, "x", JValue::Float(0.0));
            vm.instance_field_set(id, "y", JValue::Float(0.0));
            vm.instance_field_set(id, "pressure", JValue::Float(1.0));
            vm.instance_field_set(id, "size", JValue::Float(1.0));
            vm.instance_field_set(id, "toolType", JValue::Int(1));
            Ok(JValue::Null)
        };
    ["Landroid/view/MotionEvent$PointerProperties;"]
        instance "<init>" "()V" => |vm, a| {
            let id = a[0].as_obj();
            vm.instance_field_set(id, "id", JValue::Int(0));
            vm.instance_field_set(id, "toolType", JValue::Int(1));
            Ok(JValue::Null)
        };
    ["Landroid/view/MotionEvent;"]
        static "obtain" "(JJII[Landroid/view/MotionEvent$PointerProperties;[Landroid/view/MotionEvent$PointerCoords;IIFFIIII)Landroid/view/MotionEvent;" => |vm, a| {
            let event = opaque_object(vm, "Landroid/view/MotionEvent;")?;
            let id = event.as_obj();
            let (x, y) = first_pointer(vm, a[6]);
            vm.instance_field_set(id, "action", a[4]);
            vm.instance_field_set(id, "x", JValue::Float(x));
            vm.instance_field_set(id, "y", JValue::Float(y));
            Ok(event)
        };
        static "obtain" "(Landroid/view/MotionEvent;)Landroid/view/MotionEvent;" => |vm, a| {
            let event = opaque_object(vm, "Landroid/view/MotionEvent;")?;
            let id = event.as_obj();
            for field in ["action", "x", "y"] {
                if let Some(value) = vm.instance_field(a[1].as_obj(), field) {
                    vm.instance_field_set(id, field, value);
                }
            }
            Ok(event)
        };
        instance "getAction" "()I" => |vm, a| {
            vm.instance_field(a[0].as_obj(), "action").ok_or_else(|| npe(vm))
        };
        instance "getActionMasked" "()I" => |vm, a| {
            let action = vm.instance_field(a[0].as_obj(), "action").map(|v| v.as_int()).unwrap_or(0);
            Ok(JValue::Int(action & 0xff))
        };
        instance "setAction" "(I)V" => |vm, a| {
            vm.instance_field_set(a[0].as_obj(), "action", a[1]);
            Ok(JValue::Null)
        };
        instance "getX" "()F" => |vm, a| {
            vm.instance_field(a[0].as_obj(), "x").ok_or_else(|| npe(vm))
        };
        instance "getY" "()F" => |vm, a| {
            vm.instance_field(a[0].as_obj(), "y").ok_or_else(|| npe(vm))
        };
        instance "getRawX" "()F" => |vm, a| {
            vm.instance_field(a[0].as_obj(), "x").ok_or_else(|| npe(vm))
        };
        instance "getRawY" "()F" => |vm, a| {
            vm.instance_field(a[0].as_obj(), "y").ok_or_else(|| npe(vm))
        };
        instance "getPointerCount" "()I" => return_int::<1>;
        instance "getEventTime" "()J" => |_, _| Ok(JValue::Long(0));
        instance "getDownTime" "()J" => |_, _| Ok(JValue::Long(0));
        instance "getSource" "()I" => return_int::<0>;
        instance "recycle" "()V" => return_void;
};
#[cfg(test)]
mod tests;
