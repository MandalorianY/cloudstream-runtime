//! Android platform, graphics, and framework shim declarations.

use super::*;

pub(super) const PLATFORM: &[ShimDef] = shim_classes! {
    feature = "android" => {
        // android framework shims
        shim!(interface "Landroidx/media3/common/DataReader;"),
        shim!(class "Landroidx/media3/common/Format;" fields { width: int; height: int; }),
        shim!(interface "Landroidx/media3/extractor/ExtractorInput;" extends ["Landroidx/media3/common/DataReader;"]),
        shim!(interface "Landroidx/media3/extractor/ExtractorOutput;"),
        shim!(interface "Landroidx/media3/extractor/Extractor;"),
        shim!(interface "Landroidx/media3/extractor/TrackOutput;"),
        shim!(interface "Landroidx/media3/extractor/SeekMap;"),
        shim!(interface "Landroidx/media3/extractor/ts/TsPayloadReader$Factory;"),
        shim!(class "Landroidx/media3/extractor/text/SubtitleParser$Factory;" flags (ACC_INTERFACE | ACC_ABSTRACT) statics {
            "UNSUPPORTED" => Opaque();
        }),
        shim!(class "Landroidx/media3/extractor/ts/DefaultTsPayloadReaderFactory;" implements ["Landroidx/media3/extractor/ts/TsPayloadReader$Factory;"]),
        shim!(class "Landroidx/media3/extractor/DiscardingTrackOutput;" implements ["Landroidx/media3/extractor/TrackOutput;"]),
        shim!(class "Landroidx/media3/extractor/DefaultExtractorInput;" implements ["Landroidx/media3/extractor/ExtractorInput;"] fields {
            reader: "Landroidx/media3/common/DataReader;";
            peek: "[B";
            length: long;
            position: long;
        }),
        shim!(class "Landroidx/media3/extractor/ts/TsExtractor;" implements ["Landroidx/media3/extractor/Extractor;"] fields {
            output: "Landroidx/media3/extractor/ExtractorOutput;";
            done: boolean;
        }),
        shim!(class "Landroidx/media3/extractor/PositionHolder;" fields { position: long; }),
        shim!(interface "Landroid/content/Context;"),
        shim!(class "Landroid/content/ContextWrapper;" extends "Landroid/content/Context;" fields {
            mBase: "Landroid/content/Context;";
            theme: "Landroid/content/res/Resources$Theme;";
        }),
        shim!(class "Landroid/app/Activity;" extends "Landroid/content/ContextWrapper;"),
        shim!(interface "Landroidx/lifecycle/Observer;"),
    }
};

pub(super) const FRAMEWORK: &[ShimDef] = shim_classes! {
    feature = "android" => {
        shim!(class "Landroidx/lifecycle/LifecycleCoroutineScope;" implements ["Lkotlinx/coroutines/CoroutineScope;"] flags (ACC_ABSTRACT)),
        shim!(class "Landroidx/lifecycle/ViewModel;" fields { cleared: boolean; }),
        shim!(class "Landroidx/lifecycle/ViewModelStore;" fields { entries: "Ljava/util/HashMap;"; }),
        shim!(interface "Landroidx/lifecycle/ViewModelStoreOwner;"),
        shim!(interface "Landroidx/lifecycle/ViewModelProvider$Factory;"),
        shim!(class "Landroidx/lifecycle/ViewModelProvider;" fields {
            models: "Landroidx/lifecycle/ViewModelStore;";
            factory: "Landroidx/lifecycle/ViewModelProvider$Factory;";
        }),
        shim!(class "Landroid/app/ActivityThread;" flags (ACC_FINAL)),
        shim!(class "Landroid/content/ClipboardManager;" fields { primary: "Landroid/content/ClipData;"; }),
        shim!(class "Landroid/content/ClipData;" fields {
            label: "Ljava/lang/CharSequence;";
            item: "Landroid/content/ClipData$Item;";
        }),
        shim!(class "Landroid/content/ClipData$Item;" fields { text: "Ljava/lang/CharSequence;"; }),
        shim!(class "Landroid/app/Application;" extends "Landroid/content/ContextWrapper;" fields { clipboard: "Landroid/content/ClipboardManager;"; }),
        shim!(class "Landroid/app/Instrumentation;"),
        shim!(class "Landroid/os/Process;"),
        shim!(class "Landroid/content/pm/FeatureInfo;" fields {
            name: "Ljava/lang/String;";
            version: int;
            flags: int;
        }),
        shim!(class "Landroid/content/pm/PackageManager;"),
        shim!(class "Landroid/util/AndroidException;" extends "Ljava/lang/Exception;"),
        shim!(class "Landroid/content/pm/PackageManager$NameNotFoundException;" extends "Landroid/util/AndroidException;"),
        shim!(class "Landroid/content/res/Resources$NotFoundException;" extends "Ljava/lang/RuntimeException;"),
        shim!(class "Landroid/content/pm/ApplicationInfo;" fields {
            packageName: "Ljava/lang/String;";
            dataDir: "Ljava/lang/String;";
            className: "Ljava/lang/String;";
            uid: int;
        }),
        shim!(class "Landroid/content/pm/PackageInfo;" fields {
            packageName: "Ljava/lang/String;";
            applicationInfo: "Landroid/content/pm/ApplicationInfo;";
            versionCode: int;
            versionName: "Ljava/lang/String;";
            signatures: "[Landroid/content/pm/Signature;";
        }),
        shim!(interface "Landroid/app/Application$ActivityLifecycleCallbacks;"),
        shim!(interface "Lcom/jaredrummler/android/colorpicker/ColorPickerDialogListener;"),
        shim!(class "Landroid/content/ActivityNotFoundException;" extends "Ljava/lang/RuntimeException;"),
        shim!(class "Landroid/content/Intent;" fields { component: "Landroid/content/ComponentName;"; }),
        shim!(interface "Landroid/content/SharedPreferences;"),
        shim!(interface "Landroid/content/SharedPreferences$OnSharedPreferenceChangeListener;"),
        shim!(class "Landroid/content/ContentResolver;"),
        shim!("Landroid/provider/Settings$Secure;", Some("Ljava/lang/Object;"), &[], 0, [
            sdef!("ANDROID_ID", "Ljava/lang/String;", ShimValue::Lazy(|vm| vm.alloc_string("android_id"))),
        ]),
        shim!("Landroid/os/Environment;", Some("Ljava/lang/Object;"), &[], 0, [
            sdef!("MEDIA_MOUNTED", "Ljava/lang/String;", ShimValue::Lazy(|vm| vm.alloc_string("mounted"))),
        ]),
        shim!(class "Landroid/net/Uri;"),
        shim!(class "Landroid/net/Network;"),
        shim!(class "Landroid/net/NetworkCapabilities;"),
        shim!(class "Landroid/net/NetworkRequest$Builder;" fields { requestedCapabilities: long; }),
        shim!(class "Landroid/net/NetworkRequest;" fields { requestedCapabilities: long; }),
        shim!(class "Landroid/net/ConnectivityManager$NetworkCallback;"),
        shim!(class "Landroid/net/ConnectivityManager;"),
        shim!("Landroid/os/Build;", Some("Ljava/lang/Object;"), &[], 0, [
            // This guest has no access to the host's hardware identity.
            sdef!("SERIAL", "Ljava/lang/String;", ShimValue::Lazy(|vm| vm.alloc_string("unknown"))),
            sdef!("SUPPORTED_32_BIT_ABIS", "[Ljava/lang/String;", ShimValue::Lazy(|vm| {
                native::alloc_arr(vm, "Ljava/lang/String;", 0, || crate::vm::object::ArrayData::Obj(Vec::new()))
                    .unwrap_or(JValue::Null)
            })),
            sdef!("BRAND", "Ljava/lang/String;", ShimValue::Lazy(|vm| vm.alloc_string(vm.guest_identity.brand))),
            sdef!("CPU_ABI", "Ljava/lang/String;", ShimValue::Lazy(|vm| vm.alloc_string(if cfg!(target_arch = "aarch64") { "arm64-v8a" } else { "x86_64" }))),
            sdef!("SUPPORTED_64_BIT_ABIS", "[Ljava/lang/String;", ShimValue::Lazy(|vm| {
                let abi = vm.alloc_string(if cfg!(target_arch = "aarch64") { "arm64-v8a" } else { "x86_64" });
                native::alloc_arr(vm, "Ljava/lang/String;", 1, || crate::vm::object::ArrayData::Obj(vec![abi]))
                    .unwrap_or(JValue::Null)
            })),
            sdef!("DEVICE", "Ljava/lang/String;", ShimValue::Lazy(|vm| vm.alloc_string("headless"))),
            sdef!("FINGERPRINT", "Ljava/lang/String;", ShimValue::Lazy(|vm| vm.alloc_string(vm.guest_identity.fingerprint))),
            sdef!("HARDWARE", "Ljava/lang/String;", ShimValue::Lazy(|vm| vm.alloc_string(std::env::consts::ARCH))),
            sdef!("MANUFACTURER", "Ljava/lang/String;", ShimValue::Lazy(|vm| vm.alloc_string(vm.guest_identity.brand))),
            sdef!("MODEL", "Ljava/lang/String;", ShimValue::Lazy(|vm| vm.alloc_string(vm.guest_identity.model))),
            sdef!("PRODUCT", "Ljava/lang/String;", ShimValue::Lazy(|vm| vm.alloc_string("runtime"))),
            sdef!("SUPPORTED_ABIS", "[Ljava/lang/String;", ShimValue::Lazy(|vm| {
                // The runtime executes DEX and cannot load Android NDK libraries.
                native::alloc_arr(vm, "Ljava/lang/String;", 0, || crate::vm::object::ArrayData::Obj(Vec::new()))
                    .unwrap_or(JValue::Null)
            })),
        ]),
        shim!(class "Landroid/os/Bundle;"),
        shim!(
            "Landroid/os/Build$VERSION;",
            Some("Ljava/lang/Object;"),
            &[],
            0,
            [
                sdef!("SDK_INT", "I", ShimValue::Const(JValue::Int(24))),
                sdef!("RELEASE", "Ljava/lang/String;", ShimValue::Lazy(|vm| vm.alloc_string("7.0"))),
                sdef!("SECURITY_PATCH", "Ljava/lang/String;", ShimValue::Lazy(|vm| vm.alloc_string(""))),
            ]
        ),
        shim!(class "Landroid/os/SystemClock;"),
        shim!(class "Landroid/util/Log;"),
        shim!(class "Landroid/util/AtomicFile;"),
        shim!(class "Landroid/webkit/CookieManager;"),
        shim!(class "Landroidx/preference/PreferenceManager;"),
        shim!(class "Landroidx/preference/Preference;"),
        shim!(class "Landroidx/preference/PreferenceScreen;" extends "Landroidx/preference/Preference;"),
        shim!(class "Landroidx/preference/SwitchPreferenceCompat;" extends "Landroidx/preference/Preference;"),
    }
};

pub(super) const LAYOUT_MEDIA_AND_WEB: &[ShimDef] = shim_classes! {
    feature = "android" => {
        shim!(class "Landroid/widget/RelativeLayout;" extends "Landroid/view/ViewGroup;"),
        shim!(class "Landroid/widget/RelativeLayout$LayoutParams;" extends "Landroid/view/ViewGroup$MarginLayoutParams;"),
        shim!(class "Landroidx/core/widget/NestedScrollView;" extends "Landroid/widget/FrameLayout;"),
        shim!(class "Landroidx/fragment/app/FragmentContainerView;" extends "Landroid/widget/FrameLayout;"),
        shim!(class "Landroid/content/res/Configuration;" fields {
            uiMode: int;
            orientation: int;
            screenLayout: int;
            locale: "Ljava/util/Locale;";
        }),
        shim!(class "Landroid/icu/text/SimpleDateFormat;"),
        shim!(class "Landroid/widget/ScrollView;" extends "Landroid/widget/FrameLayout;"),
        shim!(class "Landroid/widget/HorizontalScrollView;" extends "Landroid/widget/FrameLayout;"),
        shim!(class "Landroid/widget/ImageButton;" extends "Landroid/widget/ImageView;"),
        shim!(class "Landroid/widget/RadioButton;" extends "Landroid/widget/CompoundButton;"),
        shim!(class "Landroid/widget/RadioGroup;" extends "Landroid/widget/LinearLayout;"),
        shim!(class "Landroid/widget/RadioGroup$OnCheckedChangeListener;"),
        shim!(class "Landroid/util/TypedValue;"),
        shim!(class "Landroid/content/DialogInterface$OnMultiChoiceClickListener;"),
        shim!(class "Landroid/widget/ImageView;" extends "Landroid/view/View;"),
        shim!("Landroid/text/TextUtils$TruncateAt;", Some("Ljava/lang/Enum;"), &[], 0, [
            sdef!("START", "Landroid/text/TextUtils$TruncateAt;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/text/TextUtils$TruncateAt;", "START", 0))),
            sdef!("MIDDLE", "Landroid/text/TextUtils$TruncateAt;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/text/TextUtils$TruncateAt;", "MIDDLE", 1))),
            sdef!("END", "Landroid/text/TextUtils$TruncateAt;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/text/TextUtils$TruncateAt;", "END", 2))),
            sdef!("MARQUEE", "Landroid/text/TextUtils$TruncateAt;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/text/TextUtils$TruncateAt;", "MARQUEE", 3))),
            sdef!("END_SMALL", "Landroid/text/TextUtils$TruncateAt;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/text/TextUtils$TruncateAt;", "END_SMALL", 4)))
        ]),
        shim!("Landroid/widget/ImageView$ScaleType;", Some("Ljava/lang/Enum;"), &[], 0,
            [sdef!("FIT_CENTER", "Landroid/widget/ImageView$ScaleType;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/widget/ImageView$ScaleType;", "FIT_CENTER", 3))),
             sdef!("CENTER", "Landroid/widget/ImageView$ScaleType;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/widget/ImageView$ScaleType;", "CENTER", 5))),
             sdef!("CENTER_INSIDE", "Landroid/widget/ImageView$ScaleType;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/widget/ImageView$ScaleType;", "CENTER_INSIDE", 7))),
             sdef!("CENTER_CROP", "Landroid/widget/ImageView$ScaleType;", ShimValue::Lazy(|vm| graphics_enum(vm, "Landroid/widget/ImageView$ScaleType;", "CENTER_CROP", 6)))]),
        shim!(class "Landroidx/recyclerview/widget/RecyclerView$ViewHolder;" flags (ACC_ABSTRACT) fields { itemView: "Landroid/view/View;"; }),
        shim!(class "Landroid/view/ViewOutlineProvider;" flags (ACC_ABSTRACT)),
        shim!(class "Landroid/view/ViewGroup$MarginLayoutParams;" extends "Landroid/view/ViewGroup$LayoutParams;" fields {
            leftMargin: int;
            topMargin: int;
            rightMargin: int;
            bottomMargin: int;
        }),
        shim!(class "Landroid/widget/FrameLayout$LayoutParams;" extends "Landroid/view/ViewGroup$MarginLayoutParams;" fields { gravity: int; }),
        shim!(class "Landroid/widget/LinearLayout;" extends "Landroid/view/ViewGroup;"),
        shim!(class "Landroid/widget/Button;" extends "Landroid/widget/TextView;"),
        shim!(class "Landroid/widget/LinearLayout$LayoutParams;" extends "Landroid/view/ViewGroup$MarginLayoutParams;" fields {
            gravity: int;
            weight: float;
        }),
        shim!("Landroid/content/DialogInterface;", None, &[], 1536),
        shim!(
            "Landroid/content/DialogInterface$OnCancelListener;",
            None,
            &[],
            1536
        ),
        shim!(
            "Landroid/content/DialogInterface$OnDismissListener;",
            None,
            &[],
            1536
        ),
        shim!("Landroid/view/View$OnClickListener;", None, &[], 1536),
        shim!("Landroid/view/View$OnTouchListener;", None, &[], 1536),
        shim!("Landroid/view/View$OnAttachStateChangeListener;", None, &[], 1536),
        shim!("Landroid/view/View$OnKeyListener;", None, &[], 1536),
        shim!("Landroid/content/DialogInterface$OnShowListener;", None, &[], 1536),
        shim!(class "Landroid/app/Dialog;" implements ["Landroid/content/DialogInterface;"]),
        shim!(class "Landroid/app/AlertDialog;" extends "Landroid/app/Dialog;"),
        shim!(class "Landroid/app/AlertDialog$Builder;"),
        shim!(class "Landroidx/appcompat/app/AlertDialog$Builder;"),
        shim!(class "Landroidx/appcompat/app/AlertDialog;" extends "Landroid/app/Dialog;"),
        shim!("Landroid/content/DialogInterface$OnKeyListener;", None, &[], 1536),
        shim!("Landroid/view/ViewTreeObserver$OnGlobalLayoutListener;", None, &[], 1536),
        shim!(class "Landroid/view/ViewTreeObserver;"),
        shim!("Landroid/util/AttributeSet;", None, &[], 1536),
        shim!(class "Landroid/widget/ProgressBar;" extends "Landroid/view/View;" fields {
            maximum: int;
            maxSet: boolean;
            progress: int;
            progressDrawable: "Landroid/graphics/drawable/Drawable;";
        }),
        // Preserve AndroidX activity identity for safe casts in headless settings callbacks.
        shim!(class "Landroidx/fragment/app/FragmentActivity;" extends "Landroid/app/Activity;"),
        shim!(class "Landroidx/appcompat/app/AppCompatActivity;" extends "Landroidx/fragment/app/FragmentActivity;"),
        // audit gap shim classes (androidx)
        shim!(class "Landroidx/preference/CheckBoxPreference;" extends "Landroidx/preference/Preference;"),
        shim!(class "Landroidx/preference/EditTextPreference;" extends "Landroidx/preference/Preference;"),
        shim!(class "Landroidx/preference/ListPreference;" extends "Landroidx/preference/Preference;"),
        shim!(class "Landroidx/preference/MultiSelectListPreference;" extends "Landroidx/preference/Preference;"),
        shim!(interface "Landroidx/preference/Preference$OnPreferenceChangeListener;"),
    }
};

pub(super) const FILE_WALK_AND_WRITER: &[ShimDef] = shim_classes! {
    feature = "android" => {
        shim!(class "Lkotlin/io/FileTreeWalk;" implements ["Lkotlin/sequences/Sequence;"]),
        shim!(class "Lkotlin/io/FileTreeWalk$FileTreeWalkIterator;" implements ["Ljava/util/Iterator;"]),
        shim!(class "Ljava/io/Writer;" implements ["Ljava/lang/Appendable;", "Ljava/io/Closeable;", "Ljava/io/Flushable;"] flags (ACC_ABSTRACT) fields { lock: "Ljava/lang/Object;"; }),
    }
};

pub(super) const PRINT_WRITER: &[ShimDef] = shim_classes! {
    feature = "android" => {
        shim!(class "Ljava/io/PrintWriter;" extends "Ljava/io/Writer;"),
    }
};

pub(super) const TEXT_WRITERS: &[ShimDef] = shim_classes! {
    feature = "android" => {
        shim!(class "Ljava/io/FileWriter;" extends "Ljava/io/OutputStreamWriter;"),
        shim!(class "Ljava/io/BufferedWriter;" extends "Ljava/io/Writer;"),
    }
};
