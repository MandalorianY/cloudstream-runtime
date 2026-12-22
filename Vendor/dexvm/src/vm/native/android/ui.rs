//! Android UI bindings. Guest widget trees retain callbacks and content; the host renders the browser.
use super::*;

mod dialogs;
mod filters;
mod geometry;
mod grid;
mod text_layout;
mod insets;
mod scroll;
mod interaction;
mod measurement;
mod widgets;
use interaction::*;
use measurement::*;
mod views;
mod windows;

use grid::grid_measure;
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
        instance "setOnCancelListener" "(Landroid/content/DialogInterface$OnCancelListener;)Landroid/app/AlertDialog$Builder;" => |vm,a| {
            update_dialog(vm, a, |dialog, value| dialog.cancel = value)?;
            Ok(a[0])
        };
        instance "setOnDismissListener" "(Landroid/content/DialogInterface$OnDismissListener;)Landroid/app/AlertDialog$Builder;" => |vm,a| {
            update_dialog(vm, a, |dialog, value| dialog.dismiss = value)?;
            Ok(a[0])
        };
    ["Landroid/widget/GridLayout;"]
        instance "<init>" "(Landroid/content/Context;)V" => view_init;
        instance "setAlignmentMode" "(I)V" => |vm,a| {
            if !matches!(a[1].as_int(),0|1){return Err(iae(vm,"invalid grid alignment"));}
            widget_state::store(vm,&[a[0],JValue::Int(i32::from(a[1].as_int()==0))],"alignBounds")?;
            request_layout(vm,a)
        };
        instance "getAlignmentMode" "()I" => |vm,a| Ok(JValue::Int(i32::from(widget_state::read(vm,a,"alignBounds")?.is_zero())));
        instance "setUseDefaultMargins" "(Z)V" => |vm,a|{
            widget_state::store(vm,a,"defaultMargins")?;
            request_layout(vm,a)
        };
        instance "getUseDefaultMargins" "()Z" => |vm,a| widget_state::read(vm,a,"defaultMargins");
        instance "setColumnCount" "(I)V" => |vm,a| grid::count(vm,a,"columns");
        instance "setRowCount" "(I)V" => |vm,a| grid::count(vm,a,"rows");
        instance "getColumnCount" "()I" => |vm,a| grid::count(vm,a,"columns");
        instance "getRowCount" "()I" => |vm,a| grid::count(vm,a,"rows");
        instance "setOrientation" "(I)V" => |vm,a| widget_state::store(vm,a,"orientation");
        instance "getOrientation" "()I" => |vm,a| widget_state::read(vm,a,"orientation");
        instance "onMeasure" "(II)V" => rooted_native!(grid_measure);
        static "spec" ["(I)Landroid/widget/GridLayout$Spec;", "(II)Landroid/widget/GridLayout$Spec;", "(IIF)Landroid/widget/GridLayout$Spec;"] => grid::spec;
        static "spec" "(IF)Landroid/widget/GridLayout$Spec;" => |vm,a| grid::spec(vm,&[a[0],JValue::Int(1),a[1]]);
    ["Landroid/widget/GridLayout$LayoutParams;"]
        instance "<init>" ["()V", "(Landroid/widget/GridLayout$Spec;Landroid/widget/GridLayout$Spec;)V"] => grid::params;
    ["Landroid/view/ViewGroup$MarginLayoutParams;"]
        instance "setMargins" "(IIII)V" => grid::margins;
    ["Landroidx/core/graphics/Insets;"]
        static "of" "(IIII)Landroidx/core/graphics/Insets;" => insets::of;
        instance "equals" "(Ljava/lang/Object;)Z" => insets::equals;
        instance "hashCode" "()I" => insets::hash;
    ["Landroidx/core/view/WindowInsetsCompat$Builder;"]
        instance "<init>" ["()V", "(Landroidx/core/view/WindowInsetsCompat;)V"] => insets::builder;
        instance "setInsets" "(ILandroidx/core/graphics/Insets;)Landroidx/core/view/WindowInsetsCompat$Builder;" => insets::set;
        instance "setVisible" "(IZ)Landroidx/core/view/WindowInsetsCompat$Builder;" => insets::visible;
        instance "build" "()Landroidx/core/view/WindowInsetsCompat;" => insets::build;
    ["Landroidx/core/view/WindowInsetsCompat;"]
        instance "<init>" "(Landroidx/core/view/WindowInsetsCompat;)V" => insets::copy;
        instance "getInsets" "(I)Landroidx/core/graphics/Insets;" => insets::get;
        instance "isVisible" "(I)Z" => insets::is_visible;
        instance "isConsumed" "()Z" => |vm,a| Ok(JValue::Int(widget_state::read(vm,a,"unconsumed")?.is_zero().into()));
    ["Landroid/view/WindowInsets$Type;"] static "systemBars" "()I" => return_int::<7>;
    ["Landroidx/core/view/WindowInsetsCompat$Type;"]
        static "captionBar" "()I" => return_int::<4>;
        static "systemGestures" "()I" => return_int::<16>;
        static "mandatorySystemGestures" "()I" => return_int::<32>;
        static "tappableElement" "()I" => return_int::<64>;
        static "systemOverlays" "()I" => return_int::<256>;
        static "systemBars" "()I" => return_int::<263>;

        static "statusBars" "()I" => return_int::<1>;
        static "navigationBars" "()I" => |_,_| Ok(JValue::Int(2));

        static "ime" "()I" => |_,_| Ok(JValue::Int(8));
        static "displayCutout" "()I" => |_,_| Ok(JValue::Int(128));
    ["Landroid/view/WindowInsets$Type;"]
        static "statusBars" "()I" => return_int::<1>;
        static "navigationBars" "()I" => |_,_| Ok(JValue::Int(2));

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
        instance "hasFocus" "()Z" => |vm,a| Ok(JValue::Int((!find_focus(vm,a)?.is_null_ref()).into()));
        instance "isFocused" "()Z" => |vm,a| Ok(JValue::Int((find_focus(vm,a)?==a[0]).into()));
        instance "findFocus" "()Landroid/view/View;" => find_focus;
        instance "clearFocus" "()V" => rooted_native!(clear_focus);
        instance "isShown" "()Z" => is_shown;
        instance "setRenderEffect" "(Landroid/graphics/RenderEffect;)V" => |vm,a| widget_state::store(vm,a,"renderEffect");
        // A detached renderer cannot receive native Apple keyboard input.
        instance "isAttachedToWindow" "()Z" => browser_attached;
        property "setTranslationY" ("getTranslationY", "F", translation_y) => properties;
        property "setContentDescription" ("getContentDescription", "Ljava/lang/CharSequence;", content_description) => properties;
        property "setForeground" ("getForeground", "Landroid/graphics/drawable/Drawable;", foreground) => properties;
        property "setId" ("getId", "I", id) => properties;
        property "setPressed" ("isPressed", "Z", pressed) => properties;
        property "setLongClickable" ("isLongClickable", "Z", long_clickable) => properties;
        property "setNextFocusUpId" ("getNextFocusUpId", "I", next_focus[0]) => properties;
        property "setNextFocusDownId" ("getNextFocusDownId", "I", next_focus[1]) => properties;
        property "setNextFocusLeftId" ("getNextFocusLeftId", "I", next_focus[2]) => properties;
        property "setNextFocusRightId" ("getNextFocusRightId", "I", next_focus[3]) => properties;
        instance "requestLayout" "()V" => request_layout;
        instance "isLayoutRequested" "()Z" => |vm, a| Ok(JValue::Int(properties(vm, a[0])?.layout_requested.into()));
        instance "isLaidOut" "()Z" => laid_out;
        instance "findViewById" "(I)Landroid/view/View;" => find_by_id;
        instance "findViewWithTag" "(Ljava/lang/Object;)Landroid/view/View;" => rooted_native!(find_tag);
        static "resolveSize" "(II)I" => resolve_size;
        static "resolveSizeAndState" "(III)I" => resolve_size;
        instance "measure" "(II)V" => rooted_native!(measure);
        instance "onMeasure" "(II)V" => default_measure;
        instance "setMeasuredDimension" "(II)V" => |vm,a| {
            properties(vm,a[0])?.measured = [a[1].as_int(), a[2].as_int()];
            Ok(JValue::Null)
        };
        instance "getMeasuredWidth" "()I" => |vm,a| Ok(JValue::Int(properties(vm,a[0])?.measured[0] & 0x00ff_ffff));
        instance "getMeasuredHeight" "()I" => |vm,a| Ok(JValue::Int(properties(vm,a[0])?.measured[1] & 0x00ff_ffff));
        // The headless layout has a zero origin. Respect guest translation overrides.
        instance "setX" "(F)V" => |vm,a| inv_virt(vm, a[0], "setTranslationX", "(F)V", &a[1..]);
        instance "setY" "(F)V" => |vm,a| inv_virt(vm, a[0], "setTranslationY", "(F)V", &a[1..]);
        instance "getX" "()F" => |vm,a| inv_virt(vm, a[0], "getTranslationX", "()F", &[]);
        instance "getY" "()F" => |vm,a| inv_virt(vm, a[0], "getTranslationY", "()F", &[]);
        instance "setImportantForAccessibility" "(I)V" => return_void;
        instance "setOnKeyListener" "(Landroid/view/View$OnKeyListener;)V" => |vm,a| widget_state::store(vm,a,"keyListener");
        instance "dispatchKeyEvent" "(Landroid/view/KeyEvent;)Z" => rooted_native!(keyboard::dispatch);
    ["Landroidx/core/view/ViewCompat;"]
        static "isLaidOut" "(Landroid/view/View;)Z" => |vm,a| inv_virt(vm, a[0], "isLaidOut", "()Z", &[]);
        static "isAttachedToWindow" "(Landroid/view/View;)Z" => |vm,a| inv_virt(vm, a[0], "isAttachedToWindow", "()Z", &[]);
        static "setOnApplyWindowInsetsListener" "(Landroid/view/View;Landroidx/core/view/OnApplyWindowInsetsListener;)V" => |vm,a| {
            properties(vm, a[0])?.insets_listener = a[1];
            Ok(JValue::Null)
        };
        static "getRootWindowInsets" "(Landroid/view/View;)Landroidx/core/view/WindowInsetsCompat;" => root_insets;
        static "dispatchApplyWindowInsets" "(Landroid/view/View;Landroidx/core/view/WindowInsetsCompat;)Landroidx/core/view/WindowInsetsCompat;" => apply_insets;
    ["Landroid/view/ViewGroup;"]
        property "setClipChildren" ("getClipChildren", "Z", clip_children) => properties;
        instance "setDescendantFocusability" "(I)V" => set_descendant_focusability;
        instance "getDescendantFocusability" "()I" => |vm,a| Ok(JValue::Int(properties(vm, a[0])?.descendant_focusability));
        instance "removeView" "(Landroid/view/View;)V" => remove;
    ["Landroid/widget/SeekBar;"]
        instance "<init>" "(Landroid/content/Context;)V" => view_init;
        instance "setOnSeekBarChangeListener" "(Landroid/widget/SeekBar$OnSeekBarChangeListener;)V" => |vm,a| widget_state::store(vm, a, "seekListener");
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
    ["Landroidx/appcompat/app/AppCompatDialog;"]
        instance "supportRequestWindowFeature" "(I)Z" => |vm,a|{
            require_payload!(mut vm,a[0]=>Native::AndroidDialog(dialog));
            if a[1].as_int()!=1 || dialog.created {return Ok(JValue::Int(0));}
            dialog.no_title=true;
            Ok(JValue::Int(1))
        };
        instance "<init>" ["(Landroid/content/Context;)V", "(Landroid/content/Context;I)V"] => dialog_init;
    ["Landroidx/appcompat/app/AlertDialog$Builder;"]
        instance "setCustomTitle" "(Landroid/view/View;)Landroidx/appcompat/app/AlertDialog$Builder;" => |vm,a|{
            update_dialog(vm,a,|d,v|d.custom_title=v)?;
            Ok(a[0])
        };
        instance "show" "()Landroidx/appcompat/app/AlertDialog;" => rooted_native!(appcompat_show);
        instance "<init>" "(Landroid/content/Context;)V" => dialog_init;
        instance "setView" "(Landroid/view/View;)Landroidx/appcompat/app/AlertDialog$Builder;" => fluent!(content);
        instance "setCancelable" "(Z)Landroidx/appcompat/app/AlertDialog$Builder;" => fluent!(cancelable);
        instance "create" "()Landroidx/appcompat/app/AlertDialog;" => |vm, a| builder_create(vm, a, "Landroidx/appcompat/app/AlertDialog;");
    ["Landroid/text/Layout;"]
        instance "getLineForOffset" "(I)I" => text_layout::offset;
        instance "getLineTop" "(I)I" => text_layout::top;
        instance "getLineCount" "()I" => text_layout::count;
        instance "getHeight" "()I" => text_layout::height;
    ["Landroid/widget/TextView;"]
        instance "getLayout" "()Landroid/text/Layout;" => rooted_native!(text_layout::snapshot);
    ["Landroid/app/AlertDialog$Builder;"]
        instance "setMessage" "(Ljava/lang/CharSequence;)Landroid/app/AlertDialog$Builder;" => |vm,a| { update_dialog(vm,a,|d,v|d.message=v)?; Ok(a[0]) };
        instance "setItems" "([Ljava/lang/CharSequence;Landroid/content/DialogInterface$OnClickListener;)Landroid/app/AlertDialog$Builder;" => rooted_native!(builder_items);
        instance "setCancelable" "(Z)Landroid/app/AlertDialog$Builder;" => fluent!(cancelable);
        instance "<init>" "(Landroid/content/Context;)V" => dialog_init;
        instance "setTitle" "(Ljava/lang/CharSequence;)Landroid/app/AlertDialog$Builder;" => fluent!(set_title);
        instance "setView" "(Landroid/view/View;)Landroid/app/AlertDialog$Builder;" => fluent!(content);
        instance "setNegativeButton" "(Ljava/lang/CharSequence;Landroid/content/DialogInterface$OnClickListener;)Landroid/app/AlertDialog$Builder;" => builder_button::<BUTTON_NEGATIVE>;
        instance "setPositiveButton" "(Ljava/lang/CharSequence;Landroid/content/DialogInterface$OnClickListener;)Landroid/app/AlertDialog$Builder;" => builder_button::<BUTTON_POSITIVE>;
        instance "setNeutralButton" "(Ljava/lang/CharSequence;Landroid/content/DialogInterface$OnClickListener;)Landroid/app/AlertDialog$Builder;" => builder_button::<BUTTON_NEUTRAL>;
        instance "show" "()Landroid/app/AlertDialog;" => rooted_native!(builder_show);
        instance "setNegativeButton" "(ILandroid/content/DialogInterface$OnClickListener;)Landroid/app/AlertDialog$Builder;" => builder_negative_button;
        instance "create" "()Landroid/app/AlertDialog;" => |vm, a| builder_create(vm, a, "Landroid/app/AlertDialog;");
    ["Landroid/app/AlertDialog;"] instance "getButton" "(I)Landroid/widget/Button;" => dialog_button;
    ["Landroid/app/Dialog;"]
        family dialog_events ("Show" => on_show, "Key" => key_listener);
        instance "isShowing" "()Z" => is_showing;
    ["Landroid/view/View;"]
        instance "<init>" "(Landroid/content/Context;)V" => view_init;
        instance "getContext" "()Landroid/content/Context;" => context;
    ["Landroid/widget/ImageView;"]
        instance "<init>" "(Landroid/content/Context;)V" => view_init;
        instance "setAdjustViewBounds" "(Z)V" => widgets::adjust_bounds;
        instance "getAdjustViewBounds" "()Z" => |vm,a| widget_state::read(vm,a,"adjustBounds");
        instance "setMaxHeight" "(I)V" => |vm,a| widgets::image_limit(vm,a,"maxHeight","hasMaxHeight");
        instance "getMaxHeight" "()I" => |vm,a| widgets::image_limit(vm,a,"maxHeight","hasMaxHeight");
        instance "setMaxWidth" "(I)V" => |vm,a| widgets::image_limit(vm,a,"maxWidth","hasMaxWidth");
        instance "getMaxWidth" "()I" => |vm,a| widgets::image_limit(vm,a,"maxWidth","hasMaxWidth");
        instance "setScaleType" "(Landroid/widget/ImageView$ScaleType;)V" => |vm,a|{
            if a[1].is_null_ref(){return Err(npe(vm));}
            widget_state::store(vm,a,"scaleType")
        };
        instance "getScaleType" "()Landroid/widget/ImageView$ScaleType;" => widgets::scale_type;
        instance "setImageBitmap" "(Landroid/graphics/Bitmap;)V" => rooted_native!(widgets::set_bitmap);
        property "setImageDrawable" ("getDrawable", "Landroid/graphics/drawable/Drawable;", image) => properties;
    ["Landroid/widget/FrameLayout;"] instance "<init>" "(Landroid/content/Context;)V" => view_init;
    ["Landroid/widget/FrameLayout$LayoutParams;"] instance "<init>" "(II)V" => layout_params;
    ["Landroid/view/ViewGroup$LayoutParams;"] instance "<init>" "(II)V" => layout_params;
    ["Landroid/view/View$MeasureSpec;"]
        static "makeMeasureSpec" "(II)I" => typed!(|size: i32, mode: i32| (size & 0x3fff_ffff) | (mode & !0x3fff_ffff));
        static "getMode" "(I)I" => typed!(|spec: i32| spec & !0x3fff_ffff);
        static "getSize" "(I)I" => typed!(|spec: i32| spec & 0x3fff_ffff);
    ["Landroid/widget/LinearLayout;"] instance "<init>" "(Landroid/content/Context;)V" => view_init;
    ["Landroid/widget/TextView;"] instance "<init>" "(Landroid/content/Context;)V" => view_init;
    ["Landroid/widget/Button;"] instance "<init>" "(Landroid/content/Context;)V" => view_init;
    ["Lcom/google/android/material/button/MaterialButton;"] instance "<init>" "(Landroid/content/Context;)V" => view_init;
    ["Landroidx/appcompat/widget/ButtonBarLayout;"] instance "<init>" "(Landroid/content/Context;)V" => |vm,a| {
        view_init(vm,a)?;
        widget_state::store(vm,&[a[0],JValue::Int(1)],"allowStacking")
    };
    ["Landroid/widget/TextView;"]
        instance "setText" "(Ljava/lang/CharSequence;)V" => rooted_native!(text_set);
        instance "setFilters" "([Landroid/text/InputFilter;)V" => filters::set_filters;
        instance "getFilters" "()[Landroid/text/InputFilter;" => filters::get_filters;
        instance "getText" "()Ljava/lang/CharSequence;" => text_get;
    ["Landroid/view/View;"]
        instance "setOnClickListener" "(Landroid/view/View$OnClickListener;)V" => click_set;
        instance "performClick" "()Z" => rooted_native!(click);
        instance "callOnClick" "()Z" => rooted_native!(click);
        instance "setOnLongClickListener" "(Landroid/view/View$OnLongClickListener;)V" => |vm,a|{
            if !a[1].is_null_ref(){properties(vm,a[0])?.long_clickable=true;}
            widget_state::store(vm,a,"longClick")
        };
        instance "performLongClick" "()Z" => rooted_native!(long_click);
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
        instance "create" "()V" => rooted_native!(create_dialog);
        instance "onCreate" "(Landroid/os/Bundle;)V" => |vm,a| {
            dialog_window(vm,a)?;
            Ok(JValue::Null)
        };
        instance "setTitle" "(Ljava/lang/CharSequence;)V" => set_title;
        instance "setContentView" "(Landroid/view/View;)V" => content;
        instance "setCancelable" "(Z)V" => cancelable;
        family dialog_events ("Cancel" => cancel, "Dismiss" => dismiss);
        // Dialog windows hold guest layout state independently of the activity.
        instance "getWindow" "()Landroid/view/Window;" => dialog_window;
        instance "findViewById" "(I)Landroid/view/View;" => dialog_find_view;
        instance "show" "()V" => rooted_native!(show);
        instance "dismiss" "()V" => rooted_native!(dismiss);
        instance "cancel" "()V" => cancel;
    ["Landroid/widget/LinearLayout;"]
        instance "setOrientation" "(I)V" => return_void;
        instance "setGravity" "(I)V" => return_void;
    ["Landroid/widget/TextView;"]
        instance "setGravity" "(I)V" => return_void;
        instance "setTextColor" "(I)V" => return_void;
        instance "setTextSize" ["(F)V","(IF)V"] => rooted_native!(widgets::set_size);
        instance "getTextSize" "()F" => rooted_native!(widgets::text_size);
        instance "getPaint" "()Landroid/text/TextPaint;" => rooted_native!(widgets::text_paint);
        instance "getPaintFlags" "()I" => rooted_native!(widgets::paint_flags);
        instance "setPaintFlags" "(I)V" => rooted_native!(widgets::paint_flags);
    ["Landroid/text/InputFilter$LengthFilter;"]
        instance "<init>" "(I)V" => |vm,a| widget_state::store(vm,a,"max");
        instance "getMax" "()I" => |vm,a| widget_state::read(vm,a,"max");
        instance "filter" "(Ljava/lang/CharSequence;IILandroid/text/Spanned;II)Ljava/lang/CharSequence;" => filters::length_filter;
    ["Landroid/widget/EditText;"] instance "<init>" "(Landroid/content/Context;)V" => view_init;
    ["Landroid/widget/CheckBox;"] instance "<init>" "(Landroid/content/Context;)V" => view_init;
    ["Landroid/widget/CompoundButton;"]
        instance "<init>" "(Landroid/content/Context;)V" => view_init;
        instance "setChecked" "(Z)V" => rooted_native!(widgets::set_checked);
        instance "isChecked" "()Z" => |vm,a| widget_state::read(vm,a,"checked");
        instance "toggle" "()V" => rooted_native!(widgets::toggle);
        instance "performClick" "()Z" => rooted_native!(widgets::perform_check);
        instance "setOnCheckedChangeListener" "(Landroid/widget/CompoundButton$OnCheckedChangeListener;)V" => |vm,a| widget_state::store(vm,a,"checkedListener");
    ["Landroid/view/View;"]
        instance "setBackgroundColor" "(I)V" => return_void;
        instance "setPadding" "(IIII)V" => |vm,a|{
            properties(vm,a[0])?.padding=[a[1].as_int(),a[2].as_int(),a[3].as_int(),a[4].as_int()];
            Ok(JValue::Null)
        };
        instance "getPaddingLeft" "()I" => |vm,a| Ok(JValue::Int(properties(vm,a[0])?.padding[0]));
        instance "getPaddingTop" "()I" => |vm,a| Ok(JValue::Int(properties(vm,a[0])?.padding[1]));
        instance "getPaddingRight" "()I" => |vm,a| Ok(JValue::Int(properties(vm,a[0])?.padding[2]));
        instance "getPaddingBottom" "()I" => |vm,a| Ok(JValue::Int(properties(vm,a[0])?.padding[3]));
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
        property "setProgressBackgroundTintList" ("getProgressBackgroundTintList", "Landroid/content/res/ColorStateList;", progress_tints[2]) => properties;
        property "setProgressTintList" ("getProgressTintList", "Landroid/content/res/ColorStateList;", progress_tints[0]) => properties;
        property "setIndeterminateTintList" ("getIndeterminateTintList", "Landroid/content/res/ColorStateList;", progress_tints[1]) => properties;
    ["Landroid/widget/TextView;"]
        property "setTransformationMethod" ("getTransformationMethod", "Landroid/text/method/TransformationMethod;", transformation, |p| {
            p.all_caps = JValue::Int(0);
        }) => properties;
    ["Landroid/view/View;"] instance "requestFocus" "()Z" => rooted_native!(focus);
    ["Landroid/widget/LinearLayout$LayoutParams;"] instance "<init>" ["(II)V", "(IIF)V", "(Landroid/view/ViewGroup$LayoutParams;)V"] => layout_params;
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
    ["Landroid/view/View;"]
        instance "layout" "(IIII)V" => rooted_native!(geometry::layout);
        instance "onSizeChanged" "(IIII)V" => rooted_native!(geometry::resized);
        instance "onAttachedToWindow" "()V" => geometry::lifecycle::<true>;
        instance "onDetachedFromWindow" "()V" => geometry::lifecycle::<false>;
        instance "hasWindowFocus" "()Z" => browser_attached;
        instance "addOnLayoutChangeListener" "(Landroid/view/View$OnLayoutChangeListener;)V" => geometry::change::<true,true>;
        instance "removeOnLayoutChangeListener" "(Landroid/view/View$OnLayoutChangeListener;)V" => geometry::change::<false,true>;
        instance "addOnAttachStateChangeListener" "(Landroid/view/View$OnAttachStateChangeListener;)V" => geometry::change::<true,false>;
        instance "removeOnAttachStateChangeListener" "(Landroid/view/View$OnAttachStateChangeListener;)V" => geometry::change::<false,false>;
        instance "setOnScrollChangeListener" "(Landroid/view/View$OnScrollChangeListener;)V" => |vm,a| {
            properties(vm,a[0])?.scroll_listener=a[1];
            Ok(JValue::Null)
        };
        property "setNestedScrollingEnabled" ("isNestedScrollingEnabled", "Z", nested_scrolling) => properties;
        instance "getScrollX" "()I" => |vm,a|Ok(JValue::Int(properties(vm,a[0])?.scroll[0]));
        instance "getScrollY" "()I" => |vm,a|Ok(JValue::Int(properties(vm,a[0])?.scroll[1]));
        instance "requestRectangleOnScreen" "(Landroid/graphics/Rect;Z)Z" => rooted_native!(scroll::reveal);
        instance "getGlobalVisibleRect" "(Landroid/graphics/Rect;)Z" => rooted_native!(scroll::visible);
        instance "canScrollVertically" "(I)Z" => rooted_native!(scroll::can::<1>);
        instance "canScrollHorizontally" "(I)Z" => rooted_native!(scroll::can::<0>);
        instance "scrollBy" "(II)V" => rooted_native!(scroll::by);
        instance "scrollTo" "(II)V" => rooted_native!(scroll::to::<false>);
    ["Landroid/view/ViewGroup;"]
        instance "measureChild" "(Landroid/view/View;II)V" => rooted_native!(measure_child::<false>);
        instance "measureChildWithMargins" "(Landroid/view/View;IIII)V" => rooted_native!(measure_child::<true>);
        instance "offsetDescendantRectToMyCoords" "(Landroid/view/View;Landroid/graphics/Rect;)V" => scroll::offset;
    ["Landroid/view/ViewTreeObserver;"]
        instance "isAlive" "()Z" => geometry::alive;
        instance "addOnWindowFocusChangeListener" "(Landroid/view/ViewTreeObserver$OnWindowFocusChangeListener;)V" => geometry::observe::<true,true>;
        instance "removeOnWindowFocusChangeListener" "(Landroid/view/ViewTreeObserver$OnWindowFocusChangeListener;)V" => geometry::observe::<false,true>;
        instance "addOnGlobalFocusChangeListener" "(Landroid/view/ViewTreeObserver$OnGlobalFocusChangeListener;)V" => geometry::observe::<true,false>;
        instance "removeOnGlobalFocusChangeListener" "(Landroid/view/ViewTreeObserver$OnGlobalFocusChangeListener;)V" => geometry::observe::<false,false>;
    ["Landroid/widget/ScrollView;"]
        instance "fullScroll" "(I)Z" => rooted_native!(scroll::full);
        instance "scrollTo" "(II)V" => rooted_native!(scroll::to::<true>);
        instance "smoothScrollTo" "(II)V" => rooted_native!(scroll::to::<true>);
    ["Landroidx/core/widget/NestedScrollView;"]
        instance "<init>" "(Landroid/content/Context;)V" => |vm,a|{
            view_init(vm,a)?;
            properties(vm,a[0])?.nested_scrolling=true;
            Ok(JValue::Null)
        };
        instance "fullScroll" "(I)Z" => rooted_native!(scroll::full);
        instance "scrollTo" "(II)V" => rooted_native!(scroll::to::<true>);
    ["Landroid/view/ViewPropertyAnimator;"]
        instance "translationY" "(F)Landroid/view/ViewPropertyAnimator;" => |vm,a|{
            widget_state::store(vm,a,"translationY")?;
            widget_state::store(vm,&[a[0],JValue::Int(1)],"hasTranslationY")?;
            Ok(a[0])
        };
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
            if !owner.is_null_ref() && !widget_state::read(vm,a,"hasTranslationY")?.is_zero() {
                let value=widget_state::read(vm,a,"translationY")?;
                widget_state::store(vm,&[a[0],JValue::Int(0)],"hasTranslationY")?;
                inv_virt(vm,owner,"setTranslationY","(F)V",&[value])?;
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
            for key in ["hasScaleX", "hasScaleY", "hasAlpha","hasTranslationY"] {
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
        static "obtain" "(JJIFFI)Landroid/view/MotionEvent;" => |vm, a| motion_event(vm,a,a[3],a[4],a[5]);
        static "obtain" "(JJII[Landroid/view/MotionEvent$PointerProperties;[Landroid/view/MotionEvent$PointerCoords;IIFFIIII)Landroid/view/MotionEvent;" => |vm, a| {
            let (x, y) = first_pointer(vm, a[5]);
            motion_event(vm,a,JValue::Float(x),JValue::Float(y),a[6])
        };
        instance "getDownTime" "()J" => |vm, a| vm.instance_field(a[0].as_obj(), "downTime").ok_or_else(|| npe(vm));
        instance "getEventTime" "()J" => |vm, a| vm.instance_field(a[0].as_obj(), "eventTime").ok_or_else(|| npe(vm));
        instance "getMetaState" "()I" => |vm, a| vm.instance_field(a[0].as_obj(), "metaState").ok_or_else(|| npe(vm));
        static "obtain" "(Landroid/view/MotionEvent;)Landroid/view/MotionEvent;" => |vm, a| {
            let event = opaque_object(vm, "Landroid/view/MotionEvent;")?;
            let id = event.as_obj();
            if a[0].is_null_ref() { return Err(npe(vm)); }
            for field in ["downTime", "eventTime", "action", "x", "y", "metaState"] {
                if let Some(value) = vm.instance_field(a[0].as_obj(), field) {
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
        instance "getSource" "()I" => return_int::<0>;
        instance "recycle" "()V" => return_void;
};
#[cfg(test)]
mod tests;

#[cfg(test)]
mod widget_tests;
