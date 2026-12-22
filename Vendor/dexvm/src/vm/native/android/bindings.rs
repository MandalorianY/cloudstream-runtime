//! Native signatures for core Android framework classes.

use super::*;
use super::{
    base64_codec::*, browser::*, context::*, headless::*, intent::*, preferences::*, resource::*,
    uri::*,
};

// These flags are local to the guest WebView, not host permissions.
macro_rules! web_interaction {
    ($class:expr, $($name:literal => $index:literal),+) => {
        &[$(
            ne!($class, concat!("is", $name), "()Z", true, webview_get_flag::<$index>),
            ne!($class, concat!("set", $name), "(Z)V", true, webview_set_flag::<$index>),
        )+]
    };
}

pub(crate) const ANDROID_TABLE: &[NativeEntry] = binding_table! {
    ["Landroid/view/KeyEvent;"]
        instance "<init>" ["(II)V","(JJIIIIIII)V"] => keyboard::init;
        instance "isCanceled" "()Z" => |vm,a| Ok(JValue::Int(i32::from(widget_state::read(vm,a,"flags")?.as_int() & 0x20 != 0)));
        instance "getAction" "()I" => |vm,a| widget_state::read(vm,a,"action");
        instance "getKeyCode" "()I" => |vm,a| widget_state::read(vm,a,"keyCode");
        instance "getRepeatCount" "()I" => |vm,a| widget_state::read(vm,a,"repeatCount");
    ["Landroid/webkit/WebView;"]
        static "setWebContentsDebuggingEnabled" "(Z)V" => rooted_native!(web_contents_debugging);
        instance "setDownloadListener" "(Landroid/webkit/DownloadListener;)V" => |vm,a| widget_state::store(vm,a,"downloadListener");
        instance "getWindowToken" "()Landroid/os/IBinder;" => keyboard::window_token;
    ["Landroid/view/inputmethod/InputMethodManager;"]
        instance "showSoftInput" "(Landroid/view/View;I)Z" => rooted_native!(keyboard::show);
        instance "hideSoftInputFromWindow" "(Landroid/os/IBinder;I)Z" => keyboard::hide;
    ["Landroid/util/AtomicFile;"]
        instance "<init>" "(Ljava/io/File;)V" => atomic_file::init;
        instance "readFully" "()[B" => atomic_file::read_fully;
        instance "delete" "()V" => atomic_file::delete;
        instance "startWrite" "()Ljava/io/FileOutputStream;" => rooted_native!(atomic_file::start);
        instance "finishWrite" "(Ljava/io/FileOutputStream;)V" => atomic_file::finish;
        instance "failWrite" "(Ljava/io/FileOutputStream;)V" => atomic_file::abort;
    ["Landroid/content/Intent;"]
        instance "<init>" ["()V", "(Ljava/lang/String;)V"] => intent_init;
        instance "putExtra" "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;" => intent_put_extra_string;
        instance "putExtra" "(Ljava/lang/String;J)Landroid/content/Intent;" => intent_put_extra_string;
        instance "getData" "()Landroid/net/Uri;" => intent_get_data;
        instance "setAction" "(Ljava/lang/String;)Landroid/content/Intent;" => intent_set_action;
    ["Landroid/content/ContextWrapper;"] instance "startActivity" "(Landroid/content/Intent;)V" => context_wrapper_start_activity;
    ["Landroid/content/Context;"] instance "getPackageName" "()Ljava/lang/String;" => context_get_package_name;
    ["Landroid/content/ContextWrapper;"] instance "getPackageName" "()Ljava/lang/String;" => context_get_package_name;
    ["Landroid/app/Activity;"]
        instance "<init>" "()V" => activity_init;
        instance "finish" "()V" => activity_finish;
        instance "getIntent" "()Landroid/content/Intent;" => activity_get_intent;
        instance "onCreate" "(Landroid/os/Bundle;)V" => return_void;
    ["Landroid/util/Log;"] static "e" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/Throwable;)I" => log_error;
    ["Landroid/app/Application;"]
        instance "registerComponentCallbacks" "(Landroid/content/ComponentCallbacks;)V" => application::register_component_callback;
        instance "unregisterComponentCallbacks" "(Landroid/content/ComponentCallbacks;)V" => application::unregister_component_callback;
        instance "registerActivityLifecycleCallbacks" "(Landroid/app/Application$ActivityLifecycleCallbacks;)V" => application::register_activity_callback;
        instance "unregisterActivityLifecycleCallbacks" "(Landroid/app/Application$ActivityLifecycleCallbacks;)V" => application::unregister_activity_callback;
    ["Landroid/content/Context;"] instance "getContentResolver" "()Landroid/content/ContentResolver;" => application::content_resolver;
    ["Landroid/provider/Settings$Secure;"]
        static "getString" "(Landroid/content/ContentResolver;Ljava/lang/String;)Ljava/lang/String;" => application::secure_setting;
    ["Landroid/os/Environment;"]
        static "getExternalStorageDirectory" "()Ljava/io/File;" => context_get_files_dir;
        static "getExternalStorageState" "()Ljava/lang/String;" => application::external_storage_state;
    ["Landroidx/preference/PreferenceManager;"]
        static "getDefaultSharedPreferences" "(Landroid/content/Context;)Landroid/content/SharedPreferences;" => default_shared_preferences;
    ["Landroid/content/Context;"]
        instance "getSharedPreferences" "(Ljava/lang/String;I)Landroid/content/SharedPreferences;" => context_get_shared_prefs;
        instance "getCacheDir" "()Ljava/io/File;" => context_get_cache_dir;
        instance "getFilesDir" "()Ljava/io/File;" => context_get_files_dir;
    ["Landroid/content/ContextWrapper;"]
        instance "getFilesDir" "()Ljava/io/File;" => context_get_files_dir;
        instance "getCacheDir" "()Ljava/io/File;" => context_get_cache_dir;
    ["Landroid/content/SharedPreferences;"]
        instance "registerOnSharedPreferenceChangeListener" "(Landroid/content/SharedPreferences$OnSharedPreferenceChangeListener;)V" => prefs_listeners::register;
        instance "unregisterOnSharedPreferenceChangeListener" "(Landroid/content/SharedPreferences$OnSharedPreferenceChangeListener;)V" => prefs_listeners::unregister;
        instance "getAll" "()Ljava/util/Map;" => shared_prefs_get_all;
        instance "getBoolean" "(Ljava/lang/String;Z)Z" => shared_prefs_get_boolean;
        instance "getString" "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;" => shared_prefs_get_string;
        instance "contains" "(Ljava/lang/String;)Z" => shared_prefs_contains;
        instance "containsKey" "(Ljava/lang/String;)Z" => shared_prefs_contains;
        instance "getStringSet" "(Ljava/lang/String;Ljava/util/Set;)Ljava/util/Set;" => shared_prefs_get_string_set;
        instance "getInt" "(Ljava/lang/String;I)I" => shared_prefs_get_int;
        instance "getLong" "(Ljava/lang/String;J)J" => shared_prefs_get_long;
        instance "getFloat" "(Ljava/lang/String;F)F" => shared_prefs_get_float;
        instance "edit" "()Landroid/content/SharedPreferences$Editor;" => shared_prefs_edit;
    ["Landroid/content/SharedPreferences$Editor;"]
        instance "putBoolean" "(Ljava/lang/String;Z)Landroid/content/SharedPreferences$Editor;" => editor_put_boolean;
        instance "putString" "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/SharedPreferences$Editor;" => editor_put_string;
        instance "remove" "(Ljava/lang/String;)Landroid/content/SharedPreferences$Editor;" => editor_remove;
        instance "putInt" "(Ljava/lang/String;I)Landroid/content/SharedPreferences$Editor;" => editor_put_int;
        instance "putLong" "(Ljava/lang/String;J)Landroid/content/SharedPreferences$Editor;" => editor_put_long;
        instance "putFloat" "(Ljava/lang/String;F)Landroid/content/SharedPreferences$Editor;" => editor_put_float;
        instance "clear" "()Landroid/content/SharedPreferences$Editor;" => editor_clear;
        instance "apply" "()V" => editor_apply;
        instance "commit" "()Z" => editor_commit;
    ["Landroid/util/Base64;"]
        static "decode" "(Ljava/lang/String;I)[B" => base64_decode;
        static "encodeToString" "([BI)Ljava/lang/String;" => base64_encode_to_string;
    ["Landroid/os/SystemClock;"]
        static "uptimeMillis" "()J" => elpased_realtime;
        static "elapsedRealtime" "()J" => elpased_realtime;
    // ---- android.widget / android.view ----
    ["Landroid/widget/TextView;"]
        instance "addTextChangedListener" "(Landroid/text/TextWatcher;)V" => return_void;
        instance "setHint" "(Ljava/lang/CharSequence;)V" => return_void;
        instance "setHorizontallyScrolling" "(Z)V" => return_void;
        instance "setInputType" "(I)V" => return_void;
        instance "getError" "()Ljava/lang/CharSequence;" => return_void;
        instance "setError" "(Ljava/lang/CharSequence;)V" => return_void;
        instance "setMovementMethod" "(Landroid/text/method/MovementMethod;)V" => |vm,a| widget_state::store(vm,a,"movementMethod");
        instance "getMovementMethod" "()Landroid/text/method/MovementMethod;" => |vm,a| widget_state::read(vm,a,"movementMethod");
        instance "setAutoLinkMask" "(I)V" => |vm,a| widget_state::store(vm,a,"autoLinkMask");
        instance "getAutoLinkMask" "()I" => |vm,a| widget_state::read(vm,a,"autoLinkMask");
    ["Landroid/widget/EditText;"] instance "selectAll" "()V" => return_void;
    ["Landroid/view/View;"]
        instance "findViewById" "(I)Landroid/view/View;" => return_void;
        instance "getRootView" "()Landroid/view/View;" => return_first;
        instance "post" "(Ljava/lang/Runnable;)Z" => runnable_post;
    ["Landroid/view/ViewGroup;"]
        instance "getChildCount" "()I" => ui::child_count;
        instance "getChildAt" "(I)Landroid/view/View;" => ui::child_at;
    ["Landroid/widget/Toast;"]
        static "makeText" "(Landroid/content/Context;Ljava/lang/CharSequence;I)Landroid/widget/Toast;" => toast_make_text;
        instance "show" "()V" => toast_visibility::<true>;
        instance "cancel" "()V" => toast_visibility::<false>;
    // ---- android.os ----
    ["Landroid/os/Looper;"]
        static "getMainLooper" "()Landroid/os/Looper;" => looper_instance;
        static "myLooper" "()Landroid/os/Looper;" => looper_instance;
    ["Landroid/os/Handler;"]
        instance "<init>" "(Landroid/os/Looper;)V" => return_void;
        instance "post" "(Ljava/lang/Runnable;)Z" => runnable_post;
        instance "postDelayed" "(Ljava/lang/Runnable;J)Z" => runnable_post;
        instance "removeCallbacks" "(Ljava/lang/Runnable;)V" => runnable_remove;
        instance "removeCallbacksAndMessages" "(Ljava/lang/Object;)V" => remove_callbacks_and_messages;
    ["Landroid/os/ParcelFileDescriptor;"] static "open" "(Ljava/io/File;I)Landroid/os/ParcelFileDescriptor;" => parcel_fd_open;
    ["Landroid/webkit/WebView;"] instance "postUrl" "(Ljava/lang/String;[B)V" => rooted_native!(webview_post_url);
    ["Landroid/app/Activity;"] instance "runOnUiThread" "(Ljava/lang/Runnable;)V" => runnable_post;
    ["Landroid/content/Context;"] instance "getResources" "()Landroid/content/res/Resources;" => resources_system;
    ["Landroid/view/View;"] instance "getResources" "()Landroid/content/res/Resources;" => resources_system;
    ["Landroid/app/Activity;"] instance "addContentView" "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V" => return_void;
    ["Landroid/net/NetworkRequest$Builder;"]
        instance "<init>" "()V" => connectivity::new_request;
        instance "addCapability" "(I)Landroid/net/NetworkRequest$Builder;" => connectivity::add_capability;
        instance "removeCapability" "(I)Landroid/net/NetworkRequest$Builder;" => connectivity::remove_capability;
        instance "build" "()Landroid/net/NetworkRequest;" => connectivity::build_request;
    ["Landroid/net/NetworkRequest;"]
        instance "hasCapability" "(I)Z" => connectivity::requested_capability;
    ["Landroid/net/ConnectivityManager$NetworkCallback;"]
        instance "<init>" "()V" => return_void;
        instance "onAvailable" "(Landroid/net/Network;)V" => return_void;
        instance "onLost" "(Landroid/net/Network;)V" => return_void;
        instance "onCapabilitiesChanged" "(Landroid/net/Network;Landroid/net/NetworkCapabilities;)V" => return_void;
    ["Landroid/net/ConnectivityManager;"]
        instance "isActiveNetworkMetered" "()Z" => rooted_native!(connectivity::metered);
        instance "registerDefaultNetworkCallback" "(Landroid/net/ConnectivityManager$NetworkCallback;)V" => rooted_native!(connectivity::register_default);
        instance "registerNetworkCallback" "(Landroid/net/NetworkRequest;Landroid/net/ConnectivityManager$NetworkCallback;)V" => rooted_native!(connectivity::register);
        instance "unregisterNetworkCallback" "(Landroid/net/ConnectivityManager$NetworkCallback;)V" => connectivity::unregister;
        instance "getActiveNetwork" "()Landroid/net/Network;" => rooted_native!(connectivity::active);
        instance "getAllNetworks" "()[Landroid/net/Network;" => rooted_native!(connectivity::all);
        instance "getNetworkCapabilities" "(Landroid/net/Network;)Landroid/net/NetworkCapabilities;" => connectivity::capabilities;
        instance "getLinkProperties" "(Landroid/net/Network;)Landroid/net/LinkProperties;" => connectivity::properties;
    ["Landroid/net/LinkProperties;"]
        instance "<init>" "()V" => connectivity::clear;
        instance "clear" "()V" => connectivity::clear;
        instance "setDnsServers" "(Ljava/util/Collection;)V" => rooted_native!(connectivity::set_dns);
        instance "getDnsServers" "()Ljava/util/List;" => connectivity::dns;
        instance "getPrivateDnsServerName" "()Ljava/lang/String;" => |vm,a|widget_state::read(vm,a,"privateDnsName");
    ["Landroid/net/NetworkCapabilities;"]
        instance "getLinkDownstreamBandwidthKbps" "()I" => |vm,a|widget_state::read(vm,a,"downstreamKbps");
        instance "hasCapability" "(I)Z" => connectivity::has_capability;
        instance "hasTransport" "(I)Z" => connectivity::has_transport;
    ["Landroid/os/Build;"] static "getSerial" "()Ljava/lang/String;" => |vm,_| Ok(vm.alloc_string("unknown"));
    ["Landroid/app/ActivityThread;"]
        static "currentApplication" "()Landroid/app/Application;" => application_context;
        static "currentPackageName" "()Ljava/lang/String;" => context_get_package_name;
    ["Landroid/app/Activity;"] instance "getApplication" "()Landroid/app/Application;" => application_context;
    ["Landroid/content/Context;"]
        instance "createPackageContext" "(Ljava/lang/String;I)Landroid/content/Context;" => application::package_context;
    ["Landroid/content/pm/PackageManager;"]
        instance "getSystemAvailableFeatures" "()[Landroid/content/pm/FeatureInfo;" => application::features;
        instance "<init>" "()V" => |vm,a| {
            vm.arena.objects[a[0].as_obj() as usize].native = Some(Native::Opaque);
            Ok(JValue::Null)
        };
    ["Landroid/content/res/Resources;"]
        instance "getConfiguration" "()Landroid/content/res/Configuration;" => rooted_native!(application::configuration);
    ["Landroid/content/res/Configuration;"] instance "getLayoutDirection" "()I" => application::direction;
    ["Landroid/content/Context;"] instance "getApplicationContext" "()Landroid/content/Context;" => application_context;
    ["Landroid/content/ContextWrapper;"]
        instance "<init>" "(Landroid/content/Context;)V" => context_wrapper_init;
        instance "getBaseContext" "()Landroid/content/Context;" => context_wrapper_base;
    ["Landroid/app/Activity;"]
        instance "isFinishing" "()Z" => activity_finishing;
        instance "isDestroyed" "()Z" => activity_finishing;
    ["Landroid/webkit/WebSettings;"]
        instance "setGeolocationEnabled" "(Z)V" => rooted_native!(web_settings_geolocation);
        instance "setMediaPlaybackRequiresUserGesture" "(Z)V" => rooted_native!(web_settings_media);
        instance "setSupportMultipleWindows" "(Z)V" => rooted_native!(web_settings_windows);
        // The host supplies the browser's layout and initial focus when presenting it.
        instance "setNeedInitialFocus" "(Z)V" => return_void;
        instance "setOffscreenPreRaster" "(Z)V" => return_void;
        instance "setJavaScriptCanOpenWindowsAutomatically" "(Z)V" => rooted_native!(web_settings_js_windows);
        instance "setCacheMode" "(I)V" => rooted_native!(web_settings_cache);
    // ---- android.webkit ----
    // Browser calls retain their argument handles while the host responds.
    ["Landroid/webkit/WebView;"]
        instance "<init>" "(Landroid/content/Context;)V" => rooted_native!(webview_init);
        static "getWebViewClassLoader" "()Ljava/lang/ClassLoader;" => class_get_class_loader;
        instance "getSettings" "()Landroid/webkit/WebSettings;" => web_settings_instance;
        instance "setAlpha" "(F)V" => rooted_native!(ui::set_alpha);
        instance "getAlpha" "()F" => rooted_native!(ui::get_alpha);
        instance "getTranslationX" "()F" => webview_get_translation::<0>;
        instance "setTranslationX" "(F)V" => webview_set_translation::<0>;
        instance "getTranslationY" "()F" => webview_get_translation::<1>;
        instance "setTranslationY" "(F)V" => webview_set_translation::<1>;
        family web_interaction (
            "Clickable" => 0, "LongClickable" => 1, "Focusable" => 2,
            "FocusableInTouchMode" => 3, "Enabled" => 4
        );
        instance "destroy" "()V" => rooted_native!(webview_destroy);
        instance "getTitle" "()Ljava/lang/String;" => webview_title;
        instance "getProgress" "()I" => webview_progress;
        instance "getUrl" "()Ljava/lang/String;" => webview_url;
        instance "draw" "(Landroid/graphics/Canvas;)V" => rooted_native!(draw_page);
        instance "onWindowVisibilityChanged" "(I)V" => webview_window_visibility;
        instance "getScrollY" "()I" => webview_viewport::<0>;
        instance "canScrollVertically" "(I)Z" => webview_viewport::<1>;
        instance "getScale" "()F" => webview_viewport::<2>;
        instance "scrollBy" "(II)V" => webview_viewport::<3>;
    ["Landroid/view/View;"]
        instance "removeCallbacks" "(Ljava/lang/Runnable;)Z" => |vm, a| {
            runnable_remove(vm, a)?;
            Ok(JValue::Int(1))
        };
        instance "postDelayed" "(Ljava/lang/Runnable;J)Z" => runnable_post;
    ["Landroid/webkit/WebSettings;"]
        instance "setTextZoom" "(I)V" => web_text_zoom;
        instance "getTextZoom" "()I" => web_text_zoom;
        instance "setSupportZoom" "(Z)V" => web_settings_zoom::<0>;
        instance "supportZoom" "()Z" => web_settings_zoom::<0>;
        instance "setBuiltInZoomControls" "(Z)V" => web_settings_zoom::<1>;
        instance "getBuiltInZoomControls" "()Z" => web_settings_zoom::<1>;
        instance "setDisplayZoomControls" "(Z)V" => web_settings_zoom::<2>;
        instance "getDisplayZoomControls" "()Z" => web_settings_zoom::<2>;
        instance "setAllowFileAccessFromFileURLs" "(Z)V" => web_settings_local_access;
        instance "getAllowFileAccessFromFileURLs" "()Z" => return_int::<0>;
        instance "setAllowUniversalAccessFromFileURLs" "(Z)V" => web_settings_local_access;
        instance "getAllowUniversalAccessFromFileURLs" "()Z" => return_int::<0>;
    ["Landroid/webkit/WebView;"]
        instance "canGoBack" "()Z" => webview_navigation::<0>;
        instance "goBack" "()V" => webview_navigation::<1>;
        instance "clearHistory" "()V" => webview_navigation::<3>;
        instance "reload" "()V" => webview_navigation::<2>;
    ["Landroid/webkit/WebSettings;"]
        instance "setMixedContentMode" "(I)V" => web_settings_mixed_content;
        instance "getMixedContentMode" "()I" => return_int::<1>;
        instance "getAllowFileAccess" "()Z" => return_int::<0>;
        instance "getAllowContentAccess" "()Z" => return_int::<0>;
    ["Landroid/webkit/WebView;"]
        instance "stopLoading" "()V" => rooted_native!(webview_stop);
        instance "evaluateJavascript" "(Ljava/lang/String;Landroid/webkit/ValueCallback;)V" => rooted_native!(webview_evaluate_js);
        instance "loadDataWithBaseURL" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V" => rooted_native!(webview_load_data);
        instance "loadUrl" ["(Ljava/lang/String;)V", "(Ljava/lang/String;Ljava/util/Map;)V"] => rooted_native!(webview_load_url);
        instance "addJavascriptInterface" "(Ljava/lang/Object;Ljava/lang/String;)V" => rooted_native!(webview_add_js_interface);
        instance "removeJavascriptInterface" "(Ljava/lang/String;)V" => rooted_native!(webview_remove_interface);
        instance "setWebViewClient" "(Landroid/webkit/WebViewClient;)V" => rooted_native!(webview_set_client);
        instance "setFindListener" "(Landroid/webkit/WebView$FindListener;)V" => find::listener;
        instance "findAllAsync" "(Ljava/lang/String;)V" => find::queue;
        instance "clearMatches" "()V" => rooted_native!(find::clear);
        instance "setWebChromeClient" "(Landroid/webkit/WebChromeClient;)V" => set_chrome;
        instance "setLayerType" "(ILandroid/graphics/Paint;)V" => return_void;
        instance "onResume" "()V" => return_void;
        instance "resumeTimers" "()V" => return_void;
    ["Landroid/webkit/WebViewClient;"]
        instance "<init>" "()V" => return_void;
        instance "shouldInterceptRequest" "(Landroid/webkit/WebView;Landroid/webkit/WebResourceRequest;)Landroid/webkit/WebResourceResponse;" => rooted_native!(intercept_request);
        instance "shouldInterceptRequest" "(Landroid/webkit/WebView;Ljava/lang/String;)Landroid/webkit/WebResourceResponse;" => return_void;
        instance "onPageFinished" "(Landroid/webkit/WebView;Ljava/lang/String;)V" => return_void;
        instance "onPageStarted" "(Landroid/webkit/WebView;Ljava/lang/String;Landroid/graphics/Bitmap;)V" => return_void;
        instance "shouldOverrideUrlLoading" "(Landroid/webkit/WebView;Landroid/webkit/WebResourceRequest;)Z" => rooted_native!(override_request);
        instance "shouldOverrideUrlLoading" "(Landroid/webkit/WebView;Ljava/lang/String;)Z" => return_int::<0>;
    ["Landroid/webkit/JsResult;"]
        instance "confirm" "()V" => rooted_native!(finish_alert);
        instance "cancel" "()V" => rooted_native!(finish_alert);
    ["Landroid/webkit/WebChromeClient;"]
        instance "onJsAlert" "(Landroid/webkit/WebView;Ljava/lang/String;Ljava/lang/String;Landroid/webkit/JsResult;)Z" => return_int::<0>;
        instance "<init>" "()V" => return_void;
        instance "onProgressChanged" "(Landroid/webkit/WebView;I)V" => return_void;
        instance "onReceivedTitle" "(Landroid/webkit/WebView;Ljava/lang/String;)V" => return_void;
    ["Landroid/webkit/WebSettings;"]
        instance "setJavaScriptEnabled" "(Z)V" => rooted_native!(web_settings_javascript);
        instance "setAllowFileAccess" "(Z)V" => web_settings_local_access;
        instance "setAllowContentAccess" "(Z)V" => web_settings_local_access;
        instance "setDomStorageEnabled" "(Z)V" => return_void;
        instance "setBlockNetworkImage" "(Z)V" => return_void;
        instance "setUserAgentString" "(Ljava/lang/String;)V" => rooted_native!(web_settings_user_agent);
        instance "setLoadWithOverviewMode" "(Z)V" => return_void;
        instance "setUseWideViewPort" "(Z)V" => return_void;
        instance "setDatabaseEnabled" "(Z)V" => return_void;
        instance "setBlockNetworkLoads" "(Z)V" => return_void;
        instance "setLoadsImagesAutomatically" "(Z)V" => return_void;
        instance "getUserAgentString" "()Ljava/lang/String;" => rooted_native!(default_user_agent);
        instance "getBlockNetworkImage" "()Z" => return_int::<0>;
        instance "getDomStorageEnabled" "()Z" => return_int::<0>;
        instance "getJavaScriptEnabled" "()Z" => return_int::<0>;
        instance "getLoadWithOverviewMode" "()Z" => return_int::<0>;
        instance "getUseWideViewPort" "()Z" => return_int::<0>;
        static "getDefaultUserAgent" "(Landroid/content/Context;)Ljava/lang/String;" => rooted_native!(default_user_agent);
    ["Landroid/webkit/ConsoleMessage$MessageLevel;"]
        static "values" "()[Landroid/webkit/ConsoleMessage$MessageLevel;" => console_message_level_values;
    ["Landroid/webkit/ConsoleMessage;"]
        instance "lineNumber" "()I" => return_int::<0>;
        instance "message" "()Ljava/lang/String;" => ui_empty_string;
        instance "messageLevel" "()Landroid/webkit/ConsoleMessage$MessageLevel;" => return_void;
        instance "sourceId" "()Ljava/lang/String;" => ui_empty_string;
    ["Landroid/webkit/RenderProcessGoneDetail;"] instance "didCrash" "()Z" => return_int::<0>;
    ["Landroid/webkit/WebResourceRequest;"]
        instance "getUrl" "()Landroid/net/Uri;" => web_request_url;
        instance "getRequestHeaders" "()Ljava/util/Map;" => web_request_headers;
        instance "getMethod" "()Ljava/lang/String;" => web_request_method;
        // Headless resource interception never originates from a user gesture.
        instance "hasGesture" "()Z" => return_int::<0>;
        instance "isForMainFrame" "()Z" => web_request_main;
    ["Landroid/webkit/WebResourceResponse;"]
        instance "<init>" "(Ljava/lang/String;Ljava/lang/String;Ljava/io/InputStream;)V" => resource_init;
        instance "<init>" "(Ljava/lang/String;Ljava/lang/String;ILjava/lang/String;Ljava/util/Map;Ljava/io/InputStream;)V" => resource_init_full;
        instance "getStatusCode" "()I" => resource_status;
    ["Landroid/webkit/SslErrorHandler;"] instance "proceed" "()V" => return_void;
    ["Landroid/webkit/URLUtil;"] static "isValidUrl" "(Ljava/lang/String;)Z" => url_util_valid_url;
    ["Landroid/webkit/WebStorage;"]
        static "getInstance" "()Landroid/webkit/WebStorage;" => web_storage_instance;
        instance "deleteAllData" "()V" => web_storage_clear;
        instance "deleteOrigin" "(Ljava/lang/String;)V" => web_storage_delete_origin;
    ["Landroid/webkit/CookieManager;"]
        static "getInstance" "()Landroid/webkit/CookieManager;" => cookie_manager_instance;
        // setCookie already awaits the host store commit. Never persist an ephemeral browser profile to disk.
        instance "flush" "()V" => return_void;
        instance "removeAllCookies" "(Landroid/webkit/ValueCallback;)V" => rooted_native!(cookie_manager_remove_all);
        instance "setCookie" "(Ljava/lang/String;Ljava/lang/String;Landroid/webkit/ValueCallback;)V" => rooted_native!(cookie_manager_set);
        instance "setCookie" "(Ljava/lang/String;Ljava/lang/String;)V" => rooted_native!(cookie_manager_set);
        instance "getCookie" "(Ljava/lang/String;)Ljava/lang/String;" => rooted_native!(cookie_manager_get);
        instance "setAcceptCookie" "(Z)V" => return_void;
        instance "setAcceptThirdPartyCookies" "(Landroid/webkit/WebView;Z)V" => return_void;
    // ---- android.text ----
    ["Landroid/text/Html;"] static "fromHtml" "(Ljava/lang/String;I)Landroid/text/Spanned;" => html_from_html;
    ["Landroid/text/StaticLayout;"] instance "getLineCount" "()I" => return_int::<0>;
    ["Landroid/text/StaticLayout$Builder;"]
        instance "setBreakStrategy" "(I)Landroid/text/StaticLayout$Builder;" => static_layout_builder_set;
        instance "setHyphenationFrequency" "(I)Landroid/text/StaticLayout$Builder;" => static_layout_builder_set;
        instance "setAlignment" "(Landroid/text/Layout$Alignment;)Landroid/text/StaticLayout$Builder;" => static_layout_builder_set;
        instance "setIncludePad" "(Z)Landroid/text/StaticLayout$Builder;" => static_layout_builder_set;
    ["Landroid/text/method/LinkMovementMethod;"]
        static "getInstance" "()Landroid/text/method/MovementMethod;" =>
            |vm, _| opaque_object(vm, "Landroid/text/method/LinkMovementMethod;");
    ["Landroid/text/util/Linkify;"] static "addLinks" "(Landroid/text/Spannable;I)Z" => return_int::<0>;
    ["Landroid/media/AudioAttributes$Builder;"]
        instance "<init>" "()V" => |vm,a| widget_state::store(vm,&[a[0],JValue::Int(0)],"usage");
        instance "setUsage" "(I)Landroid/media/AudioAttributes$Builder;" => media::set_usage;
        instance "build" "()Landroid/media/AudioAttributes;" => media::build;
    ["Landroid/media/AudioAttributes;"]
        instance "getUsage" "()I" => |vm,a| widget_state::read(vm,a,"usage");
    ["Landroid/media/RingtoneManager;"]
        static "getDefaultUri" "(I)Landroid/net/Uri;" => media::default_uri;
    ["Landroid/media/MediaScannerConnection;"]
        static "scanFile" "(Landroid/content/Context;[Ljava/lang/String;[Ljava/lang/String;Landroid/media/MediaScannerConnection$OnScanCompletedListener;)V" => rooted_native!(documents::images::scan);
    ["Landroid/os/Environment;"]
        static "getExternalStoragePublicDirectory" "(Ljava/lang/String;)Ljava/io/File;" => documents::images::directory;
    ["Landroid/content/ContentResolver;"]
        instance "insert" "(Landroid/net/Uri;Landroid/content/ContentValues;)Landroid/net/Uri;" => rooted_native!(documents::images::insert);
        instance "update" "(Landroid/net/Uri;Landroid/content/ContentValues;Ljava/lang/String;[Ljava/lang/String;)I" => rooted_native!(documents::images::publish);
        instance "delete" "(Landroid/net/Uri;Ljava/lang/String;[Ljava/lang/String;)I" => rooted_native!(documents::images::delete);
        instance "takePersistableUriPermission" "(Landroid/net/Uri;I)V" => |vm,a| documents::persist(vm,a,true);
        instance "releasePersistableUriPermission" "(Landroid/net/Uri;I)V" => |vm,a| documents::persist(vm,a,false);
        instance "openInputStream" "(Landroid/net/Uri;)Ljava/io/InputStream;" => documents::input;
        instance "openOutputStream" ["(Landroid/net/Uri;)Ljava/io/OutputStream;", "(Landroid/net/Uri;Ljava/lang/String;)Ljava/io/OutputStream;"] => rooted_native!(documents::output);
        instance "query" "(Landroid/net/Uri;[Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)Landroid/database/Cursor;" => rooted_native!(documents::query);
    ["Landroid/database/Cursor;"]
        instance "getColumnIndex" "(Ljava/lang/String;)I" => documents::index;
        instance "moveToNext" "()Z" => documents::next;
        instance "getLong" "(I)J" => |vm,a| documents::value(vm,a,true);
        instance "getString" "(I)Ljava/lang/String;" => |vm,a| documents::value(vm,a,false);
        instance "close" "()V" => documents::close;
    ["Landroid/provider/DocumentsContract;"]
        static "createDocument" "(Landroid/content/ContentResolver;Landroid/net/Uri;Ljava/lang/String;Ljava/lang/String;)Landroid/net/Uri;" => documents::create;
        static "deleteDocument" "(Landroid/content/ContentResolver;Landroid/net/Uri;)Z" => documents::delete;
        static "renameDocument" "(Landroid/content/ContentResolver;Landroid/net/Uri;Ljava/lang/String;)Landroid/net/Uri;" => documents::rename;
    ["Landroid/provider/DocumentsContract;"]
        static "getTreeDocumentId" "(Landroid/net/Uri;)Ljava/lang/String;" => tree_id;
        static "buildDocumentUriUsingTree" "(Landroid/net/Uri;Ljava/lang/String;)Landroid/net/Uri;" => |vm,a| tree_document(vm,a,false);
        static "buildChildDocumentsUriUsingTree" "(Landroid/net/Uri;Ljava/lang/String;)Landroid/net/Uri;" => |vm,a| tree_document(vm,a,true);
    // ---- android.net.Uri ----
    ["Landroid/net/Uri;"]
        static "encode" "(Ljava/lang/String;)Ljava/lang/String;" => uri_encode;
        static "encode" "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;" => uri_encode;
        static "decode" "(Ljava/lang/String;)Ljava/lang/String;" => uri_decode;
        static "fromFile" "(Ljava/io/File;)Landroid/net/Uri;" => uri_from_file;
        static "parse" "(Ljava/lang/String;)Landroid/net/Uri;" => uri_parse;
        instance "buildUpon" "()Landroid/net/Uri$Builder;" => |vm, args| {
            let s = uri_string_of(vm, args[0])?;
            alloc(vm, "Landroid/net/Uri$Builder;", Native::URI(s))
        };

        instance "getScheme" "()Ljava/lang/String;" => uri_get_scheme;
        instance "toString" "()Ljava/lang/String;" => |vm, args| {
            let value = uri_string_of(vm, args[0])?;
            Ok(new_str(vm, &value))
        };
        instance "getHost" "()Ljava/lang/String;" => |vm,a| uri_component(vm,a[0],|p| p.host_port().0,false);
        instance "getAuthority" "()Ljava/lang/String;" => |vm,a| uri_component(vm,a[0],|p| p.authority.as_deref(),false);
        instance "getPath" "()Ljava/lang/String;" => |vm,a| uri_component(vm,a[0],|p| p.path.as_deref(),false);
        instance "getEncodedPath" "()Ljava/lang/String;" => |vm,a| uri_component(vm,a[0],|p| p.path.as_deref(),true);
        instance "getLastPathSegment" "()Ljava/lang/String;" => |vm,a| uri_component(vm,a[0],|p| p.segments().next_back(),false);
        instance "getQuery" "()Ljava/lang/String;" => |vm,a| uri_component(vm,a[0],|p| p.query.as_deref(),false);
        instance "getEncodedQuery" "()Ljava/lang/String;" => |vm,a| uri_component(vm,a[0],|p| p.query.as_deref(),true);
        instance "hashCode" "()I" => uri_hash;
        instance "equals" "(Ljava/lang/Object;)Z" => uri_equals;
        instance "getEncodedFragment" "()Ljava/lang/String;" => |vm,a| uri_component(vm,a[0],|p| p.fragment.as_deref(),true);
        instance "getFragment" "()Ljava/lang/String;" => |vm,a| uri_component(vm,a[0],|p| p.fragment.as_deref(),false);
        instance "getPort" "()I" => uri_port;
        instance "getPathSegments" "()Ljava/util/List;" => uri_path_segments;
        instance "getQueryParameter" "(Ljava/lang/String;)Ljava/lang/String;" => uri_get_query_parameter;
        instance "getQueryParameterNames" "()Ljava/util/Set;" => uri_query::parameter_names;
        instance "getQueryParameters" "(Ljava/lang/String;)Ljava/util/List;" => uri_query::parameter_values;
    ["Landroid/net/Uri$Builder;"]
        instance "appendQueryParameter" "(Ljava/lang/String;Ljava/lang/String;)Landroid/net/Uri$Builder;" => uri_builder_append_query;
        instance "appendPath" "(Ljava/lang/String;)Landroid/net/Uri$Builder;" => |vm, args| uri_builder_append_segment(vm, args, false);
        instance "appendEncodedPath" "(Ljava/lang/String;)Landroid/net/Uri$Builder;" => |vm, args| uri_builder_append_segment(vm, args, true);
        instance "fragment" "(Ljava/lang/String;)Landroid/net/Uri$Builder;" => uri_builder_fragment;
        instance "build" "()Landroid/net/Uri;" => |vm, args| {
            let s = uri_string_of(vm, args[0])?;
            alloc(vm, "Landroid/net/Uri;", Native::URI(s))
        };
        instance "toString" "()Ljava/lang/String;" => |vm, args| {
            let s = uri_string_of(vm, args[0])?;
            Ok(new_str(vm, &s))
        };
    // ---- android.content ----
    ["Landroid/content/SharedPreferences$Editor;"]
        instance "putStringSet" "(Ljava/lang/String;Ljava/util/Set;)Landroid/content/SharedPreferences$Editor;" => editor_put_string_set;
    ["Landroid/content/ComponentName;"] instance "<init>" "(Landroid/content/Context;Ljava/lang/String;)V" => environment::component_init;
    ["Landroid/content/ContextWrapper;"]
        instance "getExternalCacheDir" "()Ljava/io/File;" => context_wrapper_external_cache_dir;
        instance "getApplicationInfo" "()Landroid/content/pm/ApplicationInfo;" => context_wrapper_application_info;
    ["Landroid/content/Context;"]
        instance "getApplicationInfo" "()Landroid/content/pm/ApplicationInfo;" => context_wrapper_application_info;
        instance "getPackageManager" "()Landroid/content/pm/PackageManager;" => context_package_manager;
    ["Landroid/content/pm/PackageManager;"]
        instance "getApplicationInfo" "(Ljava/lang/String;I)Landroid/content/pm/ApplicationInfo;" => |vm, args| {
            check_own_package(vm, args[1])?;
            context_wrapper_application_info(vm, &[])
        };
        instance "getPackageInfo" "(Ljava/lang/String;I)Landroid/content/pm/PackageInfo;" => package_info;
        instance "getInstalledPackages" "(I)Ljava/util/List;" => |vm, args| {
            let name = context_get_package_name(vm, &[])?;
            let own = package_info(vm, &[args[0], name, args[1]])?;
            list_alloc(vm, vec![own])
        };
        instance "hasSystemFeature" "(Ljava/lang/String;)Z" => package_has_system_feature;
    ["Landroid/content/pm/ApplicationInfo;"]
        instance "loadLabel" "(Landroid/content/pm/PackageManager;)Ljava/lang/CharSequence;" => application_label;
    ["Landroid/content/pm/PackageInfo;"] instance "getLongVersionCode" "()J" => package_long_version_code;
    ["Landroid/content/Context;"] instance "getSystemService" "(Ljava/lang/String;)Ljava/lang/Object;" => context_system_service;
    ["Landroid/content/Intent;"]
        instance "addFlags" "(I)Landroid/content/Intent;" => intent_flags::<true>;
        instance "setFlags" "(I)Landroid/content/Intent;" => intent_flags::<false>;
        instance "getFlags" "()I" => |vm, a| {
            match existing_native(vm, a[0])? {
                Native::Intent { flags, .. } => Ok(JValue::Int(*flags)),
                _ => Err(npe(vm)),
            }
        };
        instance "<init>" "(Ljava/lang/String;Landroid/net/Uri;)V" => intent_init;
        instance "getAction" "()Ljava/lang/String;" => |vm, a| {
            let action = match existing_native(vm, a[0])? {
                Native::Intent { action, .. } => action.clone(),
                _ => return Err(npe(vm)),
            };
            Ok(action.map(|value| new_str(vm, &value)).unwrap_or(JValue::Null))
        };
        instance "setData" "(Landroid/net/Uri;)Landroid/content/Intent;" => |vm, a| intent_data_type(vm, a[0], a[1], JValue::Null);
        instance "setType" "(Ljava/lang/String;)Landroid/content/Intent;" => |vm, a| intent_data_type(vm, a[0], JValue::Null, a[1]);
        instance "getType" "()Ljava/lang/String;" => |vm, a| widget_state::read(vm, a, "mimeType");
        instance "setDataAndType" "(Landroid/net/Uri;Ljava/lang/String;)Landroid/content/Intent;" => |vm, a| intent_data_type(vm, a[0], a[1], a[2]);
        instance "setComponent" "(Landroid/content/ComponentName;)Landroid/content/Intent;" => intent_set_component;
    // ---- android.util ----
    ["Landroid/util/Log;"]
        static "getStackTraceString" "(Ljava/lang/Throwable;)Ljava/lang/String;" => log_stack_trace;
        static "i" "(Ljava/lang/String;Ljava/lang/String;)I" => log_error;
        static "w" "(Ljava/lang/String;Ljava/lang/String;)I" => log_error;
        static "v" "(Ljava/lang/String;Ljava/lang/String;)I" => log_error;
        static "i" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/Throwable;)I" => log_error;
        static "w" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/Throwable;)I" => log_error;
        static "v" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/Throwable;)I" => log_error;
        static "e" "(Ljava/lang/String;Ljava/lang/String;)I" => log_error;
        static "d" "(Ljava/lang/String;Ljava/lang/String;)I" => log_error;
        static "d" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/Throwable;)I" => log_error;
        static "wtf" "(Ljava/lang/String;Ljava/lang/String;)I" => log_error;
        static "println" "(ILjava/lang/String;Ljava/lang/String;)I" => log_error;
    ["Landroid/util/Base64;"]
        static "decode" "([BIII)[B" => base64_decode_bytes;
        static "encode" "([BIII)[B" => base64_encode_bytes;
        static "encodeToString" "([BIII)Ljava/lang/String;" => base64_encode_to_string;
        static "decode" "([BI)[B" => base64_decode_bytes;
        static "encode" "([BI)[B" => base64_encode_bytes;
    ["Landroid/util/Base64InputStream;"] instance "<init>" "(Ljava/io/InputStream;I)V" => base64_input_stream_init;
    ["Landroid/util/JsonToken;"] static "values" "()[Landroid/util/JsonToken;" => json_reader::values;
    ["Landroid/util/JsonReader;"]
        instance "<init>" "(Ljava/io/Reader;)V" => rooted_native!(json_reader::init);
        instance "peek" "()Landroid/util/JsonToken;" => rooted_native!(json_reader::peek);
        instance "hasNext" "()Z" => rooted_native!(json_reader::has_next);
        instance "nextBoolean" "()Z" => rooted_native!(json_reader::boolean);
        instance "nextName" "()Ljava/lang/String;" => rooted_native!(json_reader::name);
        instance "nextString" "()Ljava/lang/String;" => rooted_native!(json_reader::string);
        instance "nextNull" "()V" => rooted_native!(json_reader::null);
        instance "nextDouble" "()D" => rooted_native!(json_reader::double);
        instance "nextLong" "()J" => rooted_native!(json_reader::long);
        instance "nextInt" "()I" => rooted_native!(json_reader::int);
        instance "beginArray" "()V" => rooted_native!(json_reader::begin_array);
        instance "endArray" "()V" => rooted_native!(json_reader::end_array);
        instance "beginObject" "()V" => rooted_native!(json_reader::begin_object);
        instance "endObject" "()V" => rooted_native!(json_reader::end_object);
        instance "skipValue" "()V" => rooted_native!(json_reader::skip);
        instance "close" "()V" => rooted_native!(json_reader::close);
    ["Landroid/util/LruCache;"]
        instance "<init>" "(I)V" => cache::init;
        instance "get" "(Ljava/lang/Object;)Ljava/lang/Object;" => cache::get;
        instance "put" "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;" => cache::put;
        instance "remove" "(Ljava/lang/Object;)Ljava/lang/Object;" => cache::remove;
        instance "size" "()I" => cache::size;
        instance "maxSize" "()I" => cache::max_size;
        instance "resize" "(I)V" => cache::resize;
        instance "trimToSize" "(I)V" => cache::trim;
        instance "snapshot" "()Ljava/util/Map;" => cache::snapshot;
        instance "evictAll" "()V" => cache::clear;
    // ---- android.content.res / android.app ----
    ["Landroid/content/res/Resources;"]
        static "getSystem" "()Landroid/content/res/Resources;" => resources_system;
        instance "getDisplayMetrics" "()Landroid/util/DisplayMetrics;" => resources_display_metrics;
    ["Landroid/app/ActivityManager$MemoryInfo;"] instance "<init>" "()V" => return_void;
    ["Landroid/app/ActivityManager;"]
        instance "getMemoryInfo" "(Landroid/app/ActivityManager$MemoryInfo;)V" => activity_manager_memory_info;
        instance "isLowRamDevice" "()Z" => |vm, _| {
            Ok(JValue::Int(i32::from(vm.execution.memory_pressure.is_some())))
        };
    ["Landroid/app/UiModeManager;"]
        instance "getCurrentModeType" "()I" => |vm, _| {
            Ok(JValue::Int(ui_mode_type(vm)))
        };
    // ---- android.graphics leftovers ----
    ["Landroid/graphics/Typeface;"] static "createFromFile" "(Ljava/io/File;)Landroid/graphics/Typeface;" => typeface_create_from_file;
    ["Landroid/graphics/ImageDecoder;"]
        static "createSource" "([B)Landroid/graphics/ImageDecoder$Source;" =>
            |vm, _args| opaque_object(vm, "Landroid/graphics/ImageDecoder$Source;");
        instance "setAllocator" "(I)V" => return_void;
    ["Landroid/graphics/pdf/PdfRenderer;"]
        instance "<init>" "(Landroid/os/ParcelFileDescriptor;)V" => return_void;
        instance "getPageCount" "()I" => return_int::<0>;
        instance "openPage" "(I)Landroid/graphics/pdf/PdfRenderer$Page;" =>
            |vm, _| opaque_object(vm, "Landroid/graphics/pdf/PdfRenderer$Page;");
    ["Landroid/graphics/pdf/PdfRenderer$Page;"]
        instance "getWidth" "()I" => return_int::<0>;
        instance "getHeight" "()I" => return_int::<0>;
    // ---- android.icu.text ----
    ["Landroid/icu/text/BreakIterator;"]
        static "getCharacterInstance" "()Landroid/icu/text/BreakIterator;" => break_iterator_instance;
        static "getWordInstance" "()Landroid/icu/text/BreakIterator;" => break_iterator_instance;
        instance "first" "()I" => break_iterator_first;
        instance "next" "()I" => break_iterator_next;
        instance "getRuleStatus" "()I" => return_int::<0>;
        instance "setText" "(Ljava/text/CharacterIterator;)V" => return_void;
    ["Landroid/icu/text/Collator;"]
        static "getInstance" "()Landroid/icu/text/Collator;" => |vm, _| opaque_object(vm, "Landroid/icu/text/Collator;");
    ["Landroid/icu/text/RuleBasedCollator;"]
        instance "setCaseLevel" "(Z)V" => return_void;
        instance "setDecomposition" "(I)V" => return_void;
        instance "setStrength" "(I)V" => return_void;
    ["Landroid/icu/text/Normalizer2;"]
        static "getNFKCCasefoldInstance" "()Landroid/icu/text/Normalizer2;" =>
            |vm, _args| opaque_object(vm, "Landroid/icu/text/Normalizer2;");
        instance "normalize" "(Ljava/lang/CharSequence;)Ljava/lang/String;" => normalizer2_normalize;
    ["Landroid/icu/text/SearchIterator;"]
        instance "first" "()I" => search_iterator_done;
        instance "next" "()I" => search_iterator_done;
        instance "getMatchedText" "()Ljava/lang/String;" => return_void;
        instance "setOverlapping" "(Z)V" => return_void;
    ["Landroid/icu/text/StringSearch;"]
        instance "<init>" "(Ljava/lang/String;Ljava/text/CharacterIterator;Landroid/icu/text/RuleBasedCollator;)V" => return_void;
        instance "setPattern" "(Ljava/lang/String;)V" => return_void;
        instance "setTarget" "(Ljava/text/CharacterIterator;)V" => return_void;
    // ---- android.text java.lang.CharSequence variants ----
    ["Landroid/text/StaticLayout;"]
        instance "<init>" "(Ljava/lang/CharSequence;Landroid/text/TextPaint;ILandroid/text/Layout$Alignment;FFZ)V" => return_void;
    ["Landroid/text/StaticLayout$Builder;"]
        static "obtain" "(Ljava/lang/CharSequence;IILandroid/text/TextPaint;I)Landroid/text/StaticLayout$Builder;" => static_layout_builder_obtain_cs;
    // ---- headless Android platform surfaces ----
    ["Landroid/app/Instrumentation;"]
        instance "<init>" "()V" => return_void;
        instance "newApplication" "(Ljava/lang/ClassLoader;Ljava/lang/String;Landroid/content/Context;)Landroid/app/Application;" => |vm, _| application_context(vm, &[]);
        instance "callApplicationOnCreate" "(Landroid/app/Application;)V" => return_void;
    ["Landroid/os/Process;"]
        static "myUid" "()I" => |_, _| Ok(JValue::Int(10_000));
        static "myPid" "()I" => |_, _| Ok(JValue::Int(10_000));
    ["Landroid/content/pm/PackageManager;"]
        instance "getPackagesForUid" "(I)[Ljava/lang/String;" => |vm, _| {
            let package = context_get_package_name(vm, &[])?;
            let len = 1;
            alloc_arr(vm, "Ljava/lang/String;", len, || ArrayData::Obj(vec![package]))
        };
    ["Landroid/content/Context;"]
        instance "getClassLoader" "()Ljava/lang/ClassLoader;" => |vm, _| opaque_object(vm, "Ljava/lang/ClassLoader;");
    ["Landroid/content/ContextWrapper;"]
        instance "getClassLoader" "()Ljava/lang/ClassLoader;" => |vm, _| opaque_object(vm, "Ljava/lang/ClassLoader;");
    ["Landroid/webkit/ServiceWorkerClient;"] instance "<init>" "()V" => return_void;
    ["Landroid/webkit/ServiceWorkerController;"]
        static "getInstance" "()Landroid/webkit/ServiceWorkerController;" => |vm, _| opaque_object(vm, "Landroid/webkit/ServiceWorkerController;");
        instance "setServiceWorkerClient" "(Landroid/webkit/ServiceWorkerClient;)V" => return_void;
        instance "getServiceWorkerWebSettings" "()Landroid/webkit/ServiceWorkerWebSettings;" => |vm, _| opaque_object(vm, "Landroid/webkit/ServiceWorkerWebSettings;");
    ["Landroid/webkit/ServiceWorkerWebSettings;"]
        instance "setAllowContentAccess" "(Z)V" => return_void;
        instance "setAllowFileAccess" "(Z)V" => return_void;
        instance "setBlockNetworkLoads" "(Z)V" => return_void;
        instance "setCacheMode" "(I)V" => return_void;
        instance "getAllowContentAccess" "()Z" => return_int::<0>;
        instance "getAllowFileAccess" "()Z" => return_int::<0>;
    ["Landroid/security/keystore/KeyGenParameterSpec;"]
        instance "isUserAuthenticationRequired" "()Z" => |vm,a| widget_state::read(vm,a,"authenticationRequired");
    ["Landroid/security/keystore/KeyGenParameterSpec$Builder;"]
        instance "setUserAuthenticationRequired" "(Z)Landroid/security/keystore/KeyGenParameterSpec$Builder;" => |vm,a| {
            widget_state::store(vm,a,"authenticationRequired")?;
            Ok(a[0])
        };
        instance "<init>" "(Ljava/lang/String;I)V" => |vm, a| {
            let id = a[0].as_obj();
            vm.instance_field_set(id, "alias", a[1]);
            vm.instance_field_set(id, "purposes", a[2]);
            Ok(JValue::Null)
        };
        instance "setAlgorithmParameterSpec" "(Ljava/security/spec/AlgorithmParameterSpec;)Landroid/security/keystore/KeyGenParameterSpec$Builder;" => |vm, a| {
            vm.instance_field_set(a[0].as_obj(), "algorithm", a[1]);
            Ok(a[0])
        };
        instance "setDigests" "([Ljava/lang/String;)Landroid/security/keystore/KeyGenParameterSpec$Builder;" => |vm, a| {
            vm.instance_field_set(a[0].as_obj(), "digests", a[1]);
            Ok(a[0])
        };
        instance "setAttestationChallenge" "([B)Landroid/security/keystore/KeyGenParameterSpec$Builder;" => |vm, a| {
            vm.instance_field_set(a[0].as_obj(), "challenge", a[1]);
            Ok(a[0])
        };
        instance "setDevicePropertiesAttestationIncluded" "(Z)Landroid/security/keystore/KeyGenParameterSpec$Builder;" => |vm, a| {
            vm.instance_field_set(a[0].as_obj(), "includeDeviceProperties", a[1]);
            Ok(a[0])
        };
        instance "setIsStrongBoxBacked" "(Z)Landroid/security/keystore/KeyGenParameterSpec$Builder;" => |vm, a| {
            vm.instance_field_set(a[0].as_obj(), "strongBox", a[1]);
            Ok(a[0])
        };
        instance "build" "()Landroid/security/keystore/KeyGenParameterSpec;" => |vm, a| {
            let spec = opaque_object(vm, "Landroid/security/keystore/KeyGenParameterSpec;")?;
            let id = spec.as_obj();
            for field in ["alias", "purposes","authenticationRequired"] {
                if let Some(value) = vm.instance_field(a[0].as_obj(), field) {
                    vm.instance_field_set(id, field, value);
                }
            }
            Ok(spec)
        };
};
