pub(crate) mod preference;

use crate::vm::native::*;
mod media3;
pub(crate) use media3::MEDIA3_TABLE;

fn feature_supported(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[0])?;
    Ok(JValue::Int(i32::from(
        name == "DOCUMENT_START_SCRIPT" && crate::vm::browser::available(vm)?,
    )))
}
pub(crate) const WEBKIT_TABLE:&[NativeEntry]=&[
 ne!("Landroidx/webkit/WebViewFeature;","isFeatureSupported","(Ljava/lang/String;)Z",false,feature_supported),
 ne!("Landroidx/webkit/WebViewCompat;","addDocumentStartJavaScript","(Landroid/webkit/WebView;Ljava/lang/String;Ljava/util/Set;)Landroidx/webkit/ScriptHandler;",false,rooted_native!(crate::vm::native::android::browser::add_document_script)),
 ne!("Landroidx/webkit/ScriptHandler;","remove","()V",true,rooted_native!(crate::vm::native::android::browser::remove_document_script)),
];
