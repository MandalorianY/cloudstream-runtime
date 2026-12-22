//! Android UI and AndroidX preference class layout.

use super::*;

pub(super) const WIDGETS: &[ShimDef] = shim_classes! {
    feature = "android" => {
        // audit gap shim classes (android)
        shim!(class "Landroid/graphics/drawable/ClipDrawable;" extends "Landroid/graphics/drawable/Drawable;" fields {
            drawable: "Landroid/graphics/drawable/Drawable;";
            gravity: int;
            orientation: int;
        }),
        shim!(class "Landroid/text/style/StyleSpan;" fields { style: int; }),
        shim!(interface "Landroid/view/View$OnFocusChangeListener;"),
        shim!(interface "Landroid/view/View$OnLongClickListener;"),
        shim!(interface "Landroid/widget/Checkable;"),
        shim!(interface "Landroid/widget/CompoundButton$OnCheckedChangeListener;"),
        shim!(class "Landroid/widget/CompoundButton;" extends "Landroid/widget/Button;" implements ["Landroid/widget/Checkable;"] flags (ACC_ABSTRACT) fields {
            buttonTint: "Landroid/content/res/ColorStateList;";
            checked: boolean;
            broadcasting: boolean;
            checkedListener: "Landroid/widget/CompoundButton$OnCheckedChangeListener;";
        }),
        shim!(class "Landroid/widget/CheckBox;" extends "Landroid/widget/CompoundButton;"),
        shim!(interface "Landroid/content/DialogInterface$OnClickListener;"),
        shim!(interface "Landroidx/core/view/OnApplyWindowInsetsListener;"),
        shim!(class "Landroid/graphics/drawable/Drawable;" fields {
            level: int;
            drawableBounds: "Landroid/graphics/Rect;";
            drawableMutated: boolean;
            drawableCallback: "Landroid/graphics/drawable/Drawable$Callback;";
            constantState: "Landroid/graphics/drawable/Drawable$ConstantState;";
        }),
        shim!(class "Landroid/graphics/drawable/Drawable$ConstantState;"),
        shim!(class "Landroid/graphics/drawable/BitmapDrawable;" extends "Landroid/graphics/drawable/Drawable;" fields {
            bitmap: "Landroid/graphics/Bitmap;";
        }),
        shim!(class "Landroid/graphics/drawable/BitmapDrawable$BitmapState;" extends "Landroid/graphics/drawable/Drawable$ConstantState;" fields {
            bitmap: "Landroid/graphics/Bitmap;";
        }),
        shim!(class "Landroid/graphics/drawable/StateListDrawable;" extends "Landroid/graphics/drawable/Drawable;" fields {
            stateEntries: "[Ljava/lang/Object;";
            activeState: "[I";
            selectedDrawable: "Landroid/graphics/drawable/Drawable;";
        }),
        shim!(class "Landroid/graphics/drawable/InsetDrawable;" extends "Landroid/graphics/drawable/Drawable;" fields {
            insets: "Landroid/graphics/Rect;";
            child: "Landroid/graphics/drawable/Drawable;";
        }),
        shim!(class "Landroid/graphics/drawable/GradientDrawable;" extends "Landroid/graphics/drawable/Drawable;"),
        shim!("Landroid/graphics/drawable/GradientDrawable$Orientation;", Some("Ljava/lang/Enum;"), &[], 0, [
            sdef!("TOP_BOTTOM", "Landroid/graphics/drawable/GradientDrawable$Orientation;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/drawable/GradientDrawable$Orientation;", "TOP_BOTTOM", 0))),
            sdef!("TR_BL", "Landroid/graphics/drawable/GradientDrawable$Orientation;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/drawable/GradientDrawable$Orientation;", "TR_BL", 1))),
            sdef!("RIGHT_LEFT", "Landroid/graphics/drawable/GradientDrawable$Orientation;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/drawable/GradientDrawable$Orientation;", "RIGHT_LEFT", 2))),
            sdef!("BR_TL", "Landroid/graphics/drawable/GradientDrawable$Orientation;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/drawable/GradientDrawable$Orientation;", "BR_TL", 3))),
            sdef!("BOTTOM_TOP", "Landroid/graphics/drawable/GradientDrawable$Orientation;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/drawable/GradientDrawable$Orientation;", "BOTTOM_TOP", 4))),
            sdef!("BL_TR", "Landroid/graphics/drawable/GradientDrawable$Orientation;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/drawable/GradientDrawable$Orientation;", "BL_TR", 5))),
            sdef!("LEFT_RIGHT", "Landroid/graphics/drawable/GradientDrawable$Orientation;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/drawable/GradientDrawable$Orientation;", "LEFT_RIGHT", 6))),
            sdef!("TL_BR", "Landroid/graphics/drawable/GradientDrawable$Orientation;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/drawable/GradientDrawable$Orientation;", "TL_BR", 7)))
        ]),
        shim!(class "Landroid/graphics/drawable/LayerDrawable;" extends "Landroid/graphics/drawable/Drawable;" fields {
            layers: "[Landroid/graphics/drawable/Drawable;";
            ids: "[I";
        }),
        shim!(class "Landroid/graphics/drawable/ColorDrawable;" extends "Landroid/graphics/drawable/Drawable;"),
        shim!(class "Landroid/app/UiModeManager;"),
        shim!(class "Landroid/app/ActivityManager;"),
        shim!(class "Landroid/app/ActivityManager$MemoryInfo;" fields {
            totalMem: long;
            availMem: long;
            threshold: long;
            lowMemory: boolean;
        }),
        shim!(class "Landroid/content/ComponentName;" fields {
            packageName: "Ljava/lang/String;";
            className: "Ljava/lang/String;";
        }),
        shim!(class "Landroid/content/res/Resources$Theme;" flags (ACC_FINAL) fields {
            resources: "Landroid/content/res/Resources;";
            styleId: int;
            force: boolean;
        }),
        shim!(class "Landroid/content/res/Resources;"),
        shim!(class "Landroid/graphics/Bitmap;"),
        shim!(
            "Landroid/graphics/Bitmap$CompressFormat;",
            Some("Ljava/lang/Enum;"),
            &[],
            0,
            [
                sdef!("JPEG", "I", ShimValue::Const(JValue::Int(0))),
                sdef!("PNG", "I", ShimValue::Const(JValue::Int(1))),
                sdef!("WEBP", "I", ShimValue::Const(JValue::Int(2))),
                sdef!("WEBP_LOSSY", "I", ShimValue::Const(JValue::Int(3))),
                sdef!("WEBP_LOSSLESS", "I", ShimValue::Const(JValue::Int(4))),
                sdef!("JPEG", "Landroid/graphics/Bitmap$CompressFormat;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Bitmap$CompressFormat;", "JPEG", 0))),
                sdef!("PNG", "Landroid/graphics/Bitmap$CompressFormat;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Bitmap$CompressFormat;", "PNG", 1))),
                sdef!("WEBP", "Landroid/graphics/Bitmap$CompressFormat;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Bitmap$CompressFormat;", "WEBP", 2))),
                sdef!("WEBP_LOSSY", "Landroid/graphics/Bitmap$CompressFormat;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Bitmap$CompressFormat;", "WEBP_LOSSY", 3))),
                sdef!("WEBP_LOSSLESS", "Landroid/graphics/Bitmap$CompressFormat;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Bitmap$CompressFormat;", "WEBP_LOSSLESS", 4))),
            ]
        ),
        shim!(
            "Landroid/graphics/Bitmap$Config;",
            Some("Ljava/lang/Enum;"),
            &[],
            0,
            [
                sdef!("ARGB_8888", "I", ShimValue::Const(JValue::Int(0))),
                sdef!("ALPHA_8", "I", ShimValue::Const(JValue::Int(1))),
                sdef!("RGB_565", "I", ShimValue::Const(JValue::Int(2))),
                sdef!("ARGB_4444", "I", ShimValue::Const(JValue::Int(3))),
                sdef!("HARDWARE", "I", ShimValue::Const(JValue::Int(4))),
                sdef!("ARGB_8888", "Landroid/graphics/Bitmap$Config;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Bitmap$Config;", "ARGB_8888", 0))),
                sdef!("ALPHA_8", "Landroid/graphics/Bitmap$Config;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Bitmap$Config;", "ALPHA_8", 1))),
                sdef!("RGB_565", "Landroid/graphics/Bitmap$Config;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Bitmap$Config;", "RGB_565", 2))),
                sdef!("ARGB_4444", "Landroid/graphics/Bitmap$Config;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Bitmap$Config;", "ARGB_4444", 3))),
                sdef!("HARDWARE", "Landroid/graphics/Bitmap$Config;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Bitmap$Config;", "HARDWARE", 4))),
            ]
        ),
        shim!(class "Landroid/graphics/BitmapFactory;"),
        shim!(class "Landroid/graphics/BitmapFactory$Options;" fields {
            inJustDecodeBounds: boolean;
            inSampleSize: int;
            outWidth: int;
            outHeight: int;
        }),
        shim!(class "Landroid/graphics/Canvas;"),
        shim!(class "Landroid/graphics/ColorFilter;"),
        shim!(class "Landroid/graphics/RenderEffect;" fields {
            radiusX: float;
            radiusY: float;
            edgeTreatment: "Landroid/graphics/Shader$TileMode;";
        }),
        shim!(class "Landroid/graphics/ImageDecoder;"),
        shim!(class "Landroid/graphics/Paint;" fields {
            shader: "Landroid/graphics/Shader;";
            colorFilter: "Landroid/graphics/ColorFilter;";
            flags: int;
            cap: int;
            join: int;
            align: int;
            spacing: float;
            typeface: "Landroid/graphics/Typeface;";
        }),
        shim!(class "Landroid/graphics/Paint$FontMetrics;" fields {
            top: float;
            ascent: float;
            descent: float;
            bottom: float;
            leading: float;
        }),
        shim!(class "Landroid/graphics/RectF;" fields {
            left: float;
            top: float;
            right: float;
            bottom: float;
        }),
        shim!(class "Landroid/graphics/PointF;" fields { x: float; y: float; }),
        shim!(class "Landroid/graphics/PathMeasure;" fields { samples: "[F"; }),
        shim!(class "Landroid/graphics/Path;" fields { pathData: "Ljava/lang/String;"; }),
        shim!(class "Landroid/graphics/Matrix;" fields {
            sx: float;
            sy: float;
            dx: float;
            dy: float;
        }),
        shim!(class "Landroid/graphics/Shader;" fields {
            sx: float;
            sy: float;
            dx: float;
            dy: float;
        }),
        shim!(class "Landroid/graphics/LinearGradient;" extends "Landroid/graphics/Shader;"),
        shim!(class "Landroid/graphics/RadialGradient;" extends "Landroid/graphics/Shader;"),
        shim!(class "Landroid/graphics/BitmapShader;" extends "Landroid/graphics/Shader;"),
        shim!(
            "Landroid/graphics/Paint$Style;",
            Some("Ljava/lang/Enum;"),
            &[],
            0,
            [
                sdef!("FILL", "Landroid/graphics/Paint$Style;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Paint$Style;", "FILL", 0))),
                sdef!("STROKE", "Landroid/graphics/Paint$Style;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Paint$Style;", "STROKE", 1))),
                sdef!("FILL_AND_STROKE", "Landroid/graphics/Paint$Style;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Paint$Style;", "FILL_AND_STROKE", 2))),
            ]
        ),
        shim!("Landroid/graphics/Paint$Align;", Some("Ljava/lang/Enum;"), &[], 0, [
            sdef!("LEFT", "Landroid/graphics/Paint$Align;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Paint$Align;", "LEFT", 0))),
            sdef!("CENTER", "Landroid/graphics/Paint$Align;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Paint$Align;", "CENTER", 1))),
            sdef!("RIGHT", "Landroid/graphics/Paint$Align;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Paint$Align;", "RIGHT", 2))),
        ]),
        shim!("Landroid/graphics/Shader$TileMode;", Some("Ljava/lang/Enum;"), &[], 0, [
            sdef!("CLAMP", "Landroid/graphics/Shader$TileMode;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Shader$TileMode;", "CLAMP", 0))),
            sdef!("REPEAT", "Landroid/graphics/Shader$TileMode;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Shader$TileMode;", "REPEAT", 1))),
            sdef!("MIRROR", "Landroid/graphics/Shader$TileMode;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Shader$TileMode;", "MIRROR", 2))),
            sdef!("DECAL", "Landroid/graphics/Shader$TileMode;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Shader$TileMode;", "DECAL", 3))),
        ]),
        shim!("Landroid/graphics/Paint$Cap;", Some("Ljava/lang/Enum;"), &[], 0, [
            sdef!("BUTT", "Landroid/graphics/Paint$Cap;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Paint$Cap;", "BUTT", 0))),
            sdef!("ROUND", "Landroid/graphics/Paint$Cap;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Paint$Cap;", "ROUND", 1))),
            sdef!("SQUARE", "Landroid/graphics/Paint$Cap;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Paint$Cap;", "SQUARE", 2))),
        ]),
        shim!("Landroid/graphics/Paint$Join;", Some("Ljava/lang/Enum;"), &[], 0, [
            sdef!("MITER", "Landroid/graphics/Paint$Join;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Paint$Join;", "MITER", 0))),
            sdef!("ROUND", "Landroid/graphics/Paint$Join;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Paint$Join;", "ROUND", 1))),
            sdef!("BEVEL", "Landroid/graphics/Paint$Join;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Paint$Join;", "BEVEL", 2))),
        ]),
        shim!(class "Landroid/graphics/Rect;" fields {
            left: int;
            top: int;
            right: int;
            bottom: int;
        }),
        shim!("Landroid/graphics/Path$Direction;", Some("Ljava/lang/Enum;"), &[], 0, [
            sdef!("CW", "Landroid/graphics/Path$Direction;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Path$Direction;", "CW", 0))),
            sdef!("CCW", "Landroid/graphics/Path$Direction;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/graphics/Path$Direction;", "CCW", 1))),
        ]),
        shim!(
            "Landroid/graphics/Typeface;", Some("Ljava/lang/Object;"), &[], 0, [
                sdef!("DEFAULT", "Landroid/graphics/Typeface;", ShimValue::Lazy(|vm| typeface(vm, 0))),
                sdef!("MONOSPACE", "Landroid/graphics/Typeface;", ShimValue::Lazy(|vm| typeface(vm, 0))),
                sdef!("SANS_SERIF", "Landroid/graphics/Typeface;", ShimValue::Lazy(|vm| typeface(vm, 0))),
                sdef!("SERIF", "Landroid/graphics/Typeface;", ShimValue::Lazy(|vm| typeface(vm, 0))),
                sdef!("DEFAULT_BOLD", "Landroid/graphics/Typeface;", ShimValue::Lazy(|vm| typeface(vm, 1)))
            ], fields = [("style", "I"), ("assetName", "Ljava/lang/String;"), ("family", "Ljava/lang/String;")]
        ),
        shim!(class "Landroid/graphics/pdf/PdfRenderer;"),
        shim!(class "Landroid/graphics/pdf/PdfRenderer$Page;"),
        shim!(class "Landroid/icu/text/BreakIterator;"),
        shim!(class "Landroid/icu/text/Collator;"),
        shim!(class "Landroid/icu/text/Normalizer2;"),
        shim!(class "Landroid/icu/text/RuleBasedCollator;" extends "Landroid/icu/text/Collator;"),
        shim!(class "Landroid/icu/text/SearchIterator;"),
        shim!(class "Landroid/icu/text/StringSearch;" extends "Landroid/icu/text/SearchIterator;"),
        shim!(class "Landroid/net/Uri$Builder;"),
        shim!(class "Landroid/os/Handler;"),
        shim!(class "Landroid/os/Looper;"),
        shim!(class "Landroid/os/ParcelFileDescriptor;"),
        shim!(class "Landroid/text/Html;"),
        shim!(interface "Landroid/text/Editable;" extends ["Landroid/text/Spannable;", "Ljava/lang/Appendable;"]),
        shim!(class "Landroid/text/Layout;"),
        shim!(class "Landroid/text/SpannableStringBuilder;" implements ["Landroid/text/Editable;"] fields { editor: "Landroid/widget/EditText;"; }),
        shim!(class "Landroid/text/style/ForegroundColorSpan;"),
        shim!(interface "Landroid/text/Spanned;" extends ["Ljava/lang/CharSequence;"]),
        shim!(interface "Landroid/text/Spannable;" extends ["Landroid/text/Spanned;"]),
        shim!(class "Landroid/text/SpannableString;" implements ["Landroid/text/Spannable;"]),
        shim!(class "Landroid/text/StaticLayout;" extends "Landroid/text/Layout;"),
        shim!(class "Landroid/text/StaticLayout$Builder;"),
        shim!(class "Landroid/text/TextPaint;" extends "Landroid/graphics/Paint;"),
        shim!(class "Landroid/text/style/RelativeSizeSpan;" fields { sizeChange: float; }),
        shim!(interface "Landroid/text/method/MovementMethod;"),
        shim!(class "Landroid/text/method/LinkMovementMethod;" implements ["Landroid/text/method/MovementMethod;"]),
        shim!(class "Landroid/text/util/Linkify;"),
        shim!(class "Landroid/util/Base64InputStream;" extends "Ljava/io/FilterInputStream;"),
        shim!("Landroid/util/JsonToken;", Some("Ljava/lang/Enum;"), &[], ACC_FINAL | ACC_ENUM, [
            sdef!("BEGIN_ARRAY", "Landroid/util/JsonToken;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/util/JsonToken;", "BEGIN_ARRAY", 0))),
            sdef!("END_ARRAY", "Landroid/util/JsonToken;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/util/JsonToken;", "END_ARRAY", 1))),
            sdef!("BEGIN_OBJECT", "Landroid/util/JsonToken;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/util/JsonToken;", "BEGIN_OBJECT", 2))),
            sdef!("END_OBJECT", "Landroid/util/JsonToken;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/util/JsonToken;", "END_OBJECT", 3))),
            sdef!("NAME", "Landroid/util/JsonToken;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/util/JsonToken;", "NAME", 4))),
            sdef!("STRING", "Landroid/util/JsonToken;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/util/JsonToken;", "STRING", 5))),
            sdef!("NUMBER", "Landroid/util/JsonToken;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/util/JsonToken;", "NUMBER", 6))),
            sdef!("BOOLEAN", "Landroid/util/JsonToken;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/util/JsonToken;", "BOOLEAN", 7))),
            sdef!("NULL", "Landroid/util/JsonToken;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/util/JsonToken;", "NULL", 8))),
            sdef!("END_DOCUMENT", "Landroid/util/JsonToken;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/util/JsonToken;", "END_DOCUMENT", 9)))
        ]),
        shim!(class "Landroid/text/method/TransformationMethod;" flags (ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)),
        shim!(class "Landroid/util/JsonReader;" implements ["Ljava/io/Closeable;"]),
        shim!(class "Landroid/util/LruCache;"),
        shim!(class "Landroid/view/View$MeasureSpec;"),
        shim!(class "Landroid/view/View;" fields {
            viewAnimation: "Landroid/view/animation/Animation;";
            keyListener: "Landroid/view/View$OnKeyListener;";
            longClick: "Landroid/view/View$OnLongClickListener;";
            renderEffect: "Landroid/graphics/RenderEffect;";
            focusListener: "Landroid/view/View$OnFocusChangeListener;";
            scaleX: float;
            scaleY: float;
            hasScaleX: boolean;
            hasScaleY: boolean;
        }),
        shim!(interface "Landroid/animation/TypeEvaluator;"),
        shim!(class "Landroid/animation/ArgbEvaluator;" implements ["Landroid/animation/TypeEvaluator;"]),
        shim!(interface "Landroid/animation/Animator$AnimatorListener;"),
        shim!(class "Landroid/animation/AnimatorListenerAdapter;" implements ["Landroid/animation/Animator$AnimatorListener;"]),
        shim!(class "Landroid/view/animation/Animation;" fields {
            duration: long;
            interpolator: "Landroid/view/animation/Interpolator;";
            started: boolean;
            ended: boolean;
        }),
        shim!(class "Landroid/view/animation/AlphaAnimation;" extends "Landroid/view/animation/Animation;" fields {
            fromAlpha: float; toAlpha: float;
        }),
        shim!(class "Landroid/view/animation/TranslateAnimation;" extends "Landroid/view/animation/Animation;" fields {
            fromX: float; toX: float; fromY: float; toY: float;
            fromXType: int; toXType: int; fromYType: int; toYType: int;
        }),
        shim!(class "Landroid/view/animation/ScaleAnimation;" extends "Landroid/view/animation/Animation;" fields {
            fromX: float; toX: float; fromY: float; toY: float;
            pivotXType: int; pivotX: float; pivotYType: int; pivotY: float;
        }),
        shim!(class "Landroid/view/animation/AnimationSet;" extends "Landroid/view/animation/Animation;" fields {
            share: boolean; children: "Ljava/util/ArrayList;"; explicitDuration: boolean;
        }),
        shim!(interface "Landroid/animation/TimeInterpolator;"),
        shim!(interface "Landroid/view/animation/Interpolator;" extends ["Landroid/animation/TimeInterpolator;"]),
        shim!(class "Landroid/view/animation/DecelerateInterpolator;" implements ["Landroid/view/animation/Interpolator;"] fields { factor: float; }),
        shim!(interface "Landroid/animation/ValueAnimator$AnimatorUpdateListener;"),
        shim!(class "Landroid/animation/StateListAnimator;"),
        shim!(class "Landroid/animation/Animator;" flags (ACC_ABSTRACT)),
        shim!(class "Landroid/animation/ValueAnimator;" extends "Landroid/animation/Animator;" fields {
            values: "[F";
            objectValues: "[Ljava/lang/Object;";
            currentObject: "Ljava/lang/Object;";
            evaluator: "Landroid/animation/TypeEvaluator;";
            lifecycle: "Ljava/util/ArrayList;";
            repeatMode: int;
            repeatCount: int;
            startDelay: long;
            listeners: "Ljava/util/ArrayList;";
            running: boolean;
            duration: long;
            fraction: float;
            current: float;
            interpolator: "Landroid/animation/TimeInterpolator;";
        }),
        shim!(class "Landroid/view/ViewPropertyAnimator;" flags (ACC_PUBLIC) fields {
            owner: "Landroid/view/View;";
            translationY: float;
            hasTranslationY: boolean;
            alpha: float;
            duration: long;
            endAction: "Ljava/lang/Runnable;";
            hasAlpha: boolean;
            scaleX: float;
            scaleY: float;
            hasScaleX: boolean;
            hasScaleY: boolean;
            interpolator: "Landroid/animation/TimeInterpolator;";
        }),
        shim!(class "Landroid/view/MotionEvent;" flags (ACC_PUBLIC | ACC_FINAL) fields {
            downTime: long;
            eventTime: long;
            metaState: int;
            action: int;
            x: float;
            y: float;
        }),
        shim!(class "Landroid/view/MotionEvent$PointerCoords;" flags (ACC_PUBLIC | ACC_FINAL) fields {
            x: float;
            y: float;
            pressure: float;
            size: float;
            toolType: int;
        }),
        shim!(class "Landroid/view/MotionEvent$PointerProperties;" flags (ACC_PUBLIC | ACC_FINAL) fields {
            id: int;
            toolType: int;
        }),
        shim!("Landroid/view/ViewParent;", None, &[], 1536),
        shim!(class "Landroid/view/ViewGroup;" extends "Landroid/view/View;" implements ["Landroid/view/ViewParent;"]),
        shim!(class "Landroid/view/ViewGroup$LayoutParams;" fields {
            width: int;
            height: int;
        }),
        shim!(class "Landroid/webkit/ConsoleMessage$MessageLevel;"),
        shim!(class "Landroid/webkit/ConsoleMessage;"),
        shim!(class "Landroid/webkit/RenderProcessGoneDetail;"),
        shim!(class "Landroid/webkit/SslErrorHandler;"),
        shim!(class "Landroid/webkit/URLUtil;"),
        shim!(interface "Landroid/webkit/ValueCallback;"),
        shim!(class "Landroid/webkit/WebChromeClient;"),
        shim!(class "Landroid/webkit/JsResult;" fields {
            view: "Landroid/webkit/WebView;";
            token: "Ljava/lang/String;";
        }),
        shim!(interface "Landroid/webkit/WebResourceRequest;"),
        shim!(class "Landroid/webkit/WebResourceResponse;"),
        shim!(class "Landroid/webkit/WebSettings;"),
        shim!(class "Landroid/webkit/WebView;" extends "Landroid/view/ViewGroup;" fields {
            windowToken: "Landroid/os/IBinder;";
            downloadListener: "Landroid/webkit/DownloadListener;";
        }),
        shim!(class "Landroid/webkit/WebViewClient;"),
        shim!(interface "Landroid/webkit/DownloadListener;"),
        shim!(interface "Landroid/webkit/WebView$FindListener;"),
        shim!(class "Landroid/webkit/WebView$WebViewTransport;" fields { webView: "Landroid/webkit/WebView;"; }),
        shim!(class "Landroid/os/Message;" fields {
            obj: "Ljava/lang/Object;"; what: int; arg1: int; arg2: int;
            target: "Landroid/os/Handler;"; queued: boolean;
        }),
        shim!(class "Landroid/view/accessibility/AccessibilityNodeInfo;" fields {
            description: "Ljava/lang/CharSequence;"; stateDescription: "Ljava/lang/CharSequence;";
        }),
        shim!(class "Landroid/view/Choreographer;"),
        shim!(interface "Landroid/view/Choreographer$FrameCallback;"),
        shim!(class "Lorg/dexvm/android/PostedCallback;" implements ["Ljava/lang/Runnable;"] fields {
            callback: "Ljava/lang/Object;"; frame: boolean;
        }),
        shim!(interface "Landroid/graphics/drawable/Drawable$Callback;"),
        shim!(class "Landroid/webkit/ServiceWorkerClient;" flags (ACC_PUBLIC)),
        shim!(class "Landroid/webkit/ServiceWorkerController;" flags (ACC_PUBLIC)),
        shim!(class "Landroid/webkit/ServiceWorkerWebSettings;" flags (ACC_PUBLIC)),
        shim!(interface "Landroid/text/InputFilter;"),
        shim!(class "Landroid/text/InputFilter$LengthFilter;" implements ["Landroid/text/InputFilter;"] fields { max: int; }),
        shim!(class "Landroid/widget/AutoCompleteTextView;" extends "Landroid/widget/EditText;"),
        shim!(class "Landroid/widget/EditText;" extends "Landroid/widget/TextView;"),
        shim!(class "Landroid/widget/TextView;" extends "Landroid/view/View;" fields {
            filters: "[Landroid/text/InputFilter;";
            textColors: "Landroid/content/res/ColorStateList;";
            textPaint: "Landroid/text/TextPaint;";
            textSelectable: boolean;
            minHeight: int;
            ellipsize: "Landroid/text/TextUtils$TruncateAt;";
            letterSpacing: float;
            movementMethod: "Landroid/text/method/MovementMethod;";
            autoLinkMask: int;
        }),
        shim!(interface "Landroid/widget/Adapter;"),
        shim!(interface "Landroid/widget/SpinnerAdapter;" extends ["Landroid/widget/Adapter;"]),
        shim!(interface "Landroid/widget/ListAdapter;" extends ["Landroid/widget/Adapter;"]),
        shim!(class "Landroid/widget/BaseAdapter;" implements ["Landroid/widget/SpinnerAdapter;", "Landroid/widget/ListAdapter;"] flags (ACC_ABSTRACT)),
        shim!(class "Landroid/widget/ArrayAdapter;" extends "Landroid/widget/BaseAdapter;"),
        shim!(class "Landroid/widget/AdapterView;" extends "Landroid/view/ViewGroup;" flags (ACC_ABSTRACT)),
        shim!(class "Landroid/widget/AbsListView;" extends "Landroid/widget/AdapterView;" flags (ACC_ABSTRACT)),
        shim!(class "Landroid/widget/ListView;" extends "Landroid/widget/AbsListView;"),
        shim!(interface "Landroid/widget/AdapterView$OnItemClickListener;"),
        shim!(interface "Landroid/view/Menu;"),
        shim!(interface "Landroid/view/MenuItem;"),
        shim!(class "Landroid/widget/PopupMenu;"),
        shim!(interface "Landroid/widget/PopupMenu$OnMenuItemClickListener;"),
        shim!(class "Landroidx/appcompat/widget/PopupMenu;"),
        shim!(interface "Landroidx/appcompat/widget/PopupMenu$OnMenuItemClickListener;"),
        shim!(interface "Landroid/widget/AdapterView$OnItemSelectedListener;"),
        shim!(class "Landroid/widget/AbsSpinner;" extends "Landroid/widget/AdapterView;" flags (ACC_ABSTRACT)),
        shim!(class "Landroid/widget/Spinner;" extends "Landroid/widget/AbsSpinner;"),
        shim!(class "Landroid/widget/Toast;" fields {
            message: "Ljava/lang/CharSequence;";
            duration: int;
            shown: boolean;
        }),
        shim!(class "Landroid/graphics/Point;" fields {
            x: int;
            y: int;
        }),
        shim!(class "Landroid/view/WindowManager;"),
        shim!(class "Landroid/view/Display;"),
        shim!(class "Landroid/view/WindowInsets$Type;"),
        shim!(class "Landroid/view/WindowInsetsController;" fields {
            hiddenTypes: int;
            behavior: int;
        }),
        shim!(class "Landroid/view/WindowManager$LayoutParams;" extends "Landroid/view/ViewGroup$LayoutParams;" fields {
            x: int;
            y: int;
            flags: int;
            gravity: int;
            dimAmount: float;
            windowAnimations: int;
            softInputMode: int;
        }),
        shim!(class "Landroid/view/Window;" flags (ACC_ABSTRACT) fields { elevation: float; }),
    }
};
