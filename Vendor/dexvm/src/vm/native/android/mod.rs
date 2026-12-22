//! Android and AndroidX framework host shims (Android feature).

use super::*;
use base64::{engine::general_purpose::STANDARD, Engine as _};

pub(crate) mod animation;
pub(crate) mod view_animation;
pub(crate) mod callbacks;
mod application;
mod atomic_file;
mod base64_codec;
mod bindings;
pub(crate) mod browser;
pub(crate) mod bundle;
mod cache;
pub(crate) mod clipboard;
mod connectivity;
mod documents;
mod context;
pub(crate) mod environment;
mod files;
pub(crate) mod graphics;
mod headless;
mod intent;
pub(crate) mod json_reader;
mod keyboard;
mod media;
pub(crate) mod notifications;
pub(crate) mod video_codecs;
mod preferences;
mod prefs_listeners;
mod resource;
pub(crate) mod styled_text;
pub(crate) mod ui;
mod uri;
mod uri_query;
pub(crate) mod values;
pub(crate) mod view_models;
pub(crate) mod widget_state;

pub(crate) use bindings::ANDROID_TABLE;
use browser::application_context;
pub(crate) use context::prefs_ctx;
use context::{
    check_own_package, context_get_package_name, package_has_system_feature,
    resources_display_metrics, resources_system, ui_mode_type,
};
use files::{check_file_write, file_path, tempfile_in};
pub(crate) use files::{
    file_create_new_file, file_create_temp_file, file_create_temp_file_default_dir, file_delete,
    file_exists, file_get_absolute_path, file_get_canonical_path, file_get_name, file_get_parent,
    file_get_parent_file, file_get_path, file_init_parent_string, file_init_parent_strings,
    file_init_string, file_is_directory, file_is_file, file_last_modified, file_length,
    file_list_files, file_mkdirs, file_output_stream_close, file_output_stream_flush,
    file_output_stream_init, file_rename_to, file_set_last_modified, fileskt_resolve,
};
pub(crate) use intent::activity_init;
use intent::{context_wrapper_start_activity, intent_set_component};
use preferences::shared_prefs_name;
pub(crate) use preferences::{load_shared_preferences, persist_shared_preferences};
pub(crate) use uri::percent_decode;
use uri::{uri_parse, uri_parts_of, uri_string_of};
#[cfg(test)]
use {
    base64_codec::{base64_decode, base64_decode_bytes, base64_encode_to_string},
    context::{
        context_get_cache_dir, context_get_files_dir, context_package_manager,
        context_system_service,
    },
    intent::{intent_get_data, intent_init},
    preferences::{
        context_get_shared_prefs, editor_apply, editor_clear, editor_commit, editor_put_boolean,
        editor_put_int, editor_put_string, editor_remove, shared_prefs_edit,
        shared_prefs_get_boolean, shared_prefs_get_int, shared_prefs_get_long,
        shared_prefs_get_string,
    },
};
#[cfg(test)]
mod tests;

#[test]
fn parsed_uri_exposes_the_original_scheme() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    vm.register_natives();
    for (input, expected) in [
        ("HTTPS://example.org/item", Some("HTTPS")),
        ("mailto:name@example.org", Some("mailto")),
        ("/path?next=https://example.org/", None),
        ("//example.org:8080/", None),
    ] {
        let uri = alloc(&mut vm, "Landroid/net/Uri;", Native::URI(input.into())).unwrap();
        let scheme = vm
            .invoke_virtual_args(uri, "getScheme", "()Ljava/lang/String;", vec![])
            .unwrap();
        assert_eq!(peek_str(&vm, scheme).as_deref(), expected);
    }
}
