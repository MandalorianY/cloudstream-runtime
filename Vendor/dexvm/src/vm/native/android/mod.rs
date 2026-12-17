//! android / androidx framework host shims (Android feature).

use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine as _;

use super::*;
use crate::permission::{FilesystemPermission, Permission};

pub(crate) mod animation;
mod application;
mod atomic_file;
pub(crate) mod browser;
pub(crate) mod bundle;
mod cache;
pub(crate) mod clipboard;
mod connectivity;
pub(crate) mod environment;
pub(crate) mod graphics;
pub(crate) mod json_reader;
mod prefs_listeners;
mod resource;
pub(crate) mod styled_text;
pub(crate) mod ui;
mod uri_query;
pub(crate) mod view_models;
pub(crate) mod widget_state;
use browser::*;
use resource::*;

// ---------------------------------------------------------------------------
// android framework
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// android framework
// ---------------------------------------------------------------------------

pub(crate) fn context_get_shared_prefs(vm: &mut Vm, args: &[JValue]) -> R {
    let name = jstr(vm, args[1])?;
    load_shared_preferences(vm)?;
    vm.shared_preferences.entry(name.clone()).or_default();
    alloc(
        vm,
        "Landroid/content/SharedPreferences;",
        Native::SharedPreferences(name),
    )
}

fn default_shared_preferences(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null_ref() {
        return Err(npe(vm));
    }
    let package = context_get_package_name(vm, args)?;
    let name = jstr(vm, package)?;
    let name = new_str(vm, &format!("{name}_preferences"));
    context_get_shared_prefs(vm, &[args[0], name, JValue::Int(0)])
}

const PREFS_MAGIC: &[u8] = b"DEXVM-PREFS\0\x01";

fn pref_u32(out: &mut Vec<u8>, value: usize) -> std::io::Result<()> {
    let value = u32::try_from(value).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "SharedPreferences value too large",
        )
    })?;
    out.extend_from_slice(&value.to_le_bytes());
    Ok(())
}

fn pref_bytes(out: &mut Vec<u8>, value: &[u8]) -> std::io::Result<()> {
    pref_u32(out, value.len())?;
    out.extend_from_slice(value);
    Ok(())
}

fn encode_shared_preferences(
    prefs: &std::collections::HashMap<String, std::collections::HashMap<String, PreferenceValue>>,
) -> std::io::Result<Vec<u8>> {
    let mut out = PREFS_MAGIC.to_vec();
    let mut names: Vec<_> = prefs.iter().collect();
    names.sort_unstable_by(|a, b| a.0.cmp(b.0));
    pref_u32(&mut out, names.len())?;
    for (name, values) in names {
        pref_bytes(&mut out, name.as_bytes())?;
        let mut entries: Vec<_> = values.iter().collect();
        entries.sort_unstable_by(|a, b| a.0.cmp(b.0));
        pref_u32(&mut out, entries.len())?;
        for (key, value) in entries {
            pref_bytes(&mut out, key.as_bytes())?;
            match value {
                PreferenceValue::Bool(value) => {
                    out.push(0);
                    out.push(u8::from(*value));
                }
                PreferenceValue::String(value) => {
                    out.push(1);
                    pref_bytes(&mut out, value.as_bytes())?;
                }
                PreferenceValue::Int(value) => {
                    out.push(2);
                    out.extend_from_slice(&value.to_le_bytes());
                }
                PreferenceValue::Long(value) => {
                    out.push(3);
                    out.extend_from_slice(&value.to_le_bytes());
                }
                PreferenceValue::Float(value) => {
                    out.push(4);
                    out.extend_from_slice(&value.to_bits().to_le_bytes());
                }
            }
        }
    }
    Ok(out)
}

struct PrefReader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> PrefReader<'a> {
    fn take(&mut self, len: usize) -> std::io::Result<&'a [u8]> {
        let end = self.pos.checked_add(len).ok_or_else(pref_invalid)?;
        let value = self.bytes.get(self.pos..end).ok_or_else(pref_invalid)?;
        self.pos = end;
        Ok(value)
    }

    fn u8(&mut self) -> std::io::Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> std::io::Result<u32> {
        Ok(u32::from_le_bytes(
            self.take(4)?.try_into().map_err(|_| pref_invalid())?,
        ))
    }

    fn string(&mut self) -> std::io::Result<String> {
        let len = self.u32()? as usize;
        String::from_utf8(self.take(len)?.to_vec()).map_err(|_| pref_invalid())
    }
}

fn pref_invalid() -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        "invalid dexvm SharedPreferences file",
    )
}

fn decode_shared_preferences(
    bytes: &[u8],
) -> std::io::Result<
    std::collections::HashMap<String, std::collections::HashMap<String, PreferenceValue>>,
> {
    let Some(rest) = bytes.strip_prefix(PREFS_MAGIC) else {
        return Err(pref_invalid());
    };
    let mut reader = PrefReader {
        bytes: rest,
        pos: 0,
    };
    let mut prefs = std::collections::HashMap::new();
    for _ in 0..reader.u32()? {
        let name = reader.string()?;
        let mut values = std::collections::HashMap::new();
        for _ in 0..reader.u32()? {
            let key = reader.string()?;
            let value = match reader.u8()? {
                0 => PreferenceValue::Bool(match reader.u8()? {
                    0 => false,
                    1 => true,
                    _ => return Err(pref_invalid()),
                }),
                1 => PreferenceValue::String(reader.string()?),
                2 => PreferenceValue::Int(i32::from_le_bytes(
                    reader.take(4)?.try_into().map_err(|_| pref_invalid())?,
                )),
                3 => PreferenceValue::Long(i64::from_le_bytes(
                    reader.take(8)?.try_into().map_err(|_| pref_invalid())?,
                )),
                4 => PreferenceValue::Float(f32::from_bits(u32::from_le_bytes(
                    reader.take(4)?.try_into().map_err(|_| pref_invalid())?,
                ))),
                _ => return Err(pref_invalid()),
            };
            values.insert(key, value);
        }
        prefs.insert(name, values);
    }
    if reader.pos != reader.bytes.len() {
        return Err(pref_invalid());
    }
    Ok(prefs)
}

pub(crate) fn load_shared_preferences(vm: &mut Vm) -> Result<(), NatErr> {
    if vm.shared_preferences_loaded {
        return Ok(());
    }
    let Some(path) = vm.shared_preferences_path.clone() else {
        vm.shared_preferences_loaded = true;
        return Ok(());
    };
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            vm.shared_preferences_loaded = true;
            return Ok(());
        }
        Err(error) => return Err(ioe(vm, format!("read {}: {error}", path.display()))),
    };
    vm.shared_preferences = decode_shared_preferences(&bytes)
        .map_err(|error| ioe(vm, format!("read {}: {error}", path.display())))?;
    vm.shared_preferences_loaded = true;
    Ok(())
}

pub(crate) fn persist_shared_preferences(
    path: &std::path::Path,
    prefs: &std::collections::HashMap<String, std::collections::HashMap<String, PreferenceValue>>,
) -> std::io::Result<()> {
    let bytes = encode_shared_preferences(prefs)?;
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)?;
    }
    let mut temp = path.as_os_str().to_os_string();
    temp.push(".tmp");
    let temp = std::path::PathBuf::from(temp);
    let result = (|| {
        use std::io::Write as _;
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        std::fs::rename(&temp, path)?;
        #[cfg(unix)]
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::File::open(parent)?.sync_all()?;
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(temp);
    }
    result
}

fn shared_prefs_name(vm: &mut Vm, value: JValue) -> Result<String, NatErr> {
    require_payload!(vm, value => Native::SharedPreferences(name));
    Ok(name.clone())
}

fn shared_prefs_get_all(vm: &mut Vm, args: &[JValue]) -> R {
    let name = shared_prefs_name(vm, args[0])?;
    let snapshot = vm
        .shared_preferences
        .get(&name)
        .cloned()
        .unwrap_or_default();
    let mut entries = Vec::with_capacity(snapshot.len());
    for (key, value) in snapshot {
        let value = match value {
            PreferenceValue::Bool(value) => box_value::<bool>(vm, value)?,
            PreferenceValue::String(value) => vm.alloc_owned_string(value),
            PreferenceValue::Int(value) => box_value::<i32>(vm, value)?,
            PreferenceValue::Long(value) => box_value::<i64>(vm, value)?,
            PreferenceValue::Float(value) => box_value::<f32>(vm, value)?,
        };
        entries.push((vm.alloc_owned_string(key), value));
    }
    alloc(vm, "Ljava/util/HashMap;", Native::Map(entries))
}

fn preference<'a>(vm: &'a mut Vm, args: &[JValue]) -> Result<Option<&'a PreferenceValue>, NatErr> {
    let name = shared_prefs_name(vm, args[0])?;
    let key = jstr(vm, args[1])?;
    Ok(vm
        .shared_preferences
        .get(&name)
        .and_then(|values| values.get(&key)))
}

macro_rules! preference_access {
    ($get:ident, $put:ident, $kind:ident, $ty:ty) => {
        pub(crate) fn $get(vm: &mut Vm, args: &[JValue]) -> R {
            Ok(match preference(vm, args)? {
                Some(PreferenceValue::$kind(value)) => value.register(),
                _ => args[2],
            })
        }
        pub(crate) fn $put(vm: &mut Vm, args: &[JValue]) -> R {
            let value = <$ty as Operand>::read(vm, args[2]);
            editor_put(vm, args, PreferenceValue::$kind(value))
        }
    };
}

preference_access!(shared_prefs_get_boolean, editor_put_boolean, Bool, bool);
preference_access!(shared_prefs_get_int, editor_put_int, Int, i32);
preference_access!(shared_prefs_get_long, editor_put_long, Long, i64);

// Unlike the other setters, putFloat requires a raw float register.
pub(crate) fn shared_prefs_get_float(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(match preference(vm, args)? {
        Some(PreferenceValue::Float(value)) => value.register(),
        _ => args[2],
    })
}

pub(crate) fn shared_prefs_get_string(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(PreferenceValue::String(value)) = preference(vm, args)? else {
        return Ok(args[2]);
    };
    let value = value.clone();
    Ok(new_str(vm, &value))
}

pub(crate) fn shared_prefs_contains(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(i32::from(preference(vm, args)?.is_some())))
}

/// `SharedPreferences.getStringSet`: stored values are '\n'-joined strings;
/// the default (and missing keys) fall back to `args[2]` as a real Set.
pub(crate) fn shared_prefs_get_string_set(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(PreferenceValue::String(value)) = preference(vm, args)? else {
        return Ok(args[2]);
    };
    let items = value
        .clone()
        .split('\n')
        .filter(|line| !line.is_empty())
        .map(|line| vm.alloc_string(line))
        .collect();
    set_alloc(vm, items)
}

pub(crate) fn shared_prefs_edit(vm: &mut Vm, args: &[JValue]) -> R {
    let name = shared_prefs_name(vm, args[0])?;
    alloc(
        vm,
        "Landroid/content/SharedPreferences$Editor;",
        Native::SharedPreferencesEditor {
            name,
            edits: Vec::new(),
            clear: false,
        },
    )
}

fn editor_put(vm: &mut Vm, args: &[JValue], value: PreferenceValue) -> R {
    let key = jstr(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::SharedPreferencesEditor { edits, .. });
    edits.push(PreferenceEdit::Put(key, value));
    Ok(args[0])
}

pub(crate) fn editor_put_string(vm: &mut Vm, args: &[JValue]) -> R {
    let value = jstr(vm, args[2])?;
    editor_put(vm, args, PreferenceValue::String(value))
}

pub(crate) fn editor_put_float(vm: &mut Vm, args: &[JValue]) -> R {
    let value = match args[2] {
        JValue::Float(value) => value,
        _ => return Err(iae(vm, "expected float")),
    };
    editor_put(vm, args, PreferenceValue::Float(value))
}

pub(crate) fn editor_remove(vm: &mut Vm, args: &[JValue]) -> R {
    let key = jstr(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::SharedPreferencesEditor { edits, .. });
    edits.push(PreferenceEdit::Remove(key));
    Ok(args[0])
}

pub(crate) fn editor_clear(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::SharedPreferencesEditor { clear, .. });
    *clear = true;
    Ok(args[0])
}

fn finish_editor(vm: &mut Vm, editor: JValue, commit: bool) -> R {
    require_payload!(vm, editor => Native::SharedPreferencesEditor { name, edits, clear });
    let (name, edits, clear) = (name.clone(), edits.clone(), *clear);
    let values = vm.shared_preferences.entry(name.clone()).or_default();
    let cleared = clear && !values.is_empty();
    if clear {
        values.clear();
    }
    // The host needs actual preference changes even when the guest has no listener.
    let mut previous = std::collections::BTreeMap::new();
    for edit in edits {
        let (key, before) = match edit {
            PreferenceEdit::Put(key, value) => (key.clone(), values.insert(key, value)),
            PreferenceEdit::Remove(key) => {
                let before = values.remove(&key);
                (key, before)
            }
        };
        previous.entry(key).or_insert(before);
    }
    let keys: Vec<_> = previous
        .into_iter()
        .filter_map(|(key, before)| (values.get(&key) != before.as_ref()).then_some(key))
        .collect();
    vm.preferences_dirty |= cleared || !keys.is_empty();
    let persisted = vm
        .shared_preferences_path
        .as_ref()
        .is_none_or(|path| persist_shared_preferences(path, &vm.shared_preferences).is_ok());
    if !commit || persisted {
        notify_settings_update(vm, editor);
    }
    prefs_listeners::notify(vm, &name, cleared, &keys)?;
    Ok(if commit {
        JValue::Int(i32::from(persisted))
    } else {
        JValue::Null
    })
}

pub(crate) fn editor_apply(vm: &mut Vm, args: &[JValue]) -> R {
    finish_editor(vm, args[0], false)
}

pub(crate) fn editor_commit(vm: &mut Vm, args: &[JValue]) -> R {
    finish_editor(vm, args[0], true)
}

/// Notifies the host callback of every value changed by a
/// `SharedPreferences$Editor` edit, mirroring the guest's writes back to
/// the host settings store.
fn notify_settings_update(vm: &Vm, editor: JValue) {
    let Some(cb) = &vm.settings_update else {
        return;
    };
    let Some(Native::SharedPreferencesEditor { edits, .. }) = payload(vm, editor) else {
        return;
    };
    for edit in edits {
        if let PreferenceEdit::Put(key, value) = edit {
            cb(key, value);
        }
    }
}

pub(crate) fn prefs_ctx(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(vm, "Landroid/content/Context;")
}

fn context_wrapper_init(vm: &mut Vm, args: &[JValue]) -> R {
    if let JValue::Obj(wrapper) = args[0] {
        vm.instance_field_set(wrapper, "mBase", args[1]);
        Ok(JValue::Null)
    } else {
        Err(npe(vm))
    }
}

fn context_wrapper_base(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Obj(wrapper) = args[0] else {
        return Err(npe(vm));
    };
    if let Some((_, base)) = vm
        .instance_field_id(wrapper, "mBase")
        .filter(|(_, base)| !base.is_null_ref())
    {
        return Ok(base);
    }
    // Platform-created wrappers have a base Context, not another application wrapper.
    let base = prefs_ctx(vm, &[])?;
    vm.instance_field_set(wrapper, "mBase", base);
    Ok(base)
}

#[test]
fn application_lookup_is_scoped_to_the_current_vm() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let app = vm
        .invoke_static(
            "Landroid/app/ActivityThread;",
            "currentApplication",
            "()Landroid/app/Application;",
            vec![],
        )
        .unwrap();
    assert_eq!(app, application_context(&mut vm, &[]).unwrap());
    assert_eq!(
        vm.invoke_virtual_args(
            app,
            "getApplicationContext",
            "()Landroid/content/Context;",
            vec![]
        )
        .unwrap(),
        app
    );
}

fn log_stack_trace(vm: &mut Vm, args: &[JValue]) -> R {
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

/// A configured package keeps its cache inside its existing storage quota.
pub(crate) fn context_get_cache_dir(vm: &mut Vm, _args: &[JValue]) -> R {
    if let Some(root) = &vm.private_files_root {
        let path = format!("{root}/cache");
        super::private_files::write(vm, &path, 0, || std::fs::create_dir_all(&path))?
            .map_err(|error| ioe(vm, error.to_string()))?;
        return alloc(vm, "Ljava/io/File;", Native::File { path });
    }
    let path = vm.cache_root_path().to_string();
    alloc(vm, "Ljava/io/File;", Native::File { path })
}

fn context_get_files_dir(vm: &mut Vm, _args: &[JValue]) -> R {
    let path = vm
        .private_files_root
        .clone()
        .ok_or_else(|| uoe(vm, "host did not configure package-private files"))?;
    super::private_files::write(vm, &path, 0, || std::fs::create_dir_all(&path))?
        .map_err(|error| ioe(vm, error.to_string()))?;
    alloc(vm, "Ljava/io/File;", Native::File { path })
}

fn existing_native(vm: &mut Vm, receiver: JValue) -> Result<&mut Native, NatErr> {
    if payload(vm, receiver).is_none() {
        return Err(npe(vm));
    }
    Ok(payload_mut(vm, receiver).expect("payload checked"))
}

pub(crate) fn intent_init(vm: &mut Vm, args: &[JValue]) -> R {
    let action = args.get(1).copied().filter(|v| !v.is_null_ref());
    let action = action.map(|v| jstr(vm, v)).transpose()?;
    let data = args
        .get(2)
        .filter(|v| !v.is_null_ref())
        .map(|v| uri_string_of(vm, *v))
        .transpose()?;
    let native = existing_native(vm, args[0])?;
    *native = Native::Intent {
        flags: 0,
        action,
        data,
        extras: Vec::new(),
    };
    Ok(JValue::Null)
}

pub(crate) fn intent_put_extra_string(vm: &mut Vm, args: &[JValue]) -> R {
    let key = jstr(vm, args[1])?;
    let value = args[2];
    let native = existing_native(vm, args[0])?;
    let Native::Intent { extras, .. } = native else {
        return Err(npe(vm));
    };
    if let Some(entry) = extras.iter_mut().find(|(k, _)| *k == key) {
        entry.1 = value;
    } else {
        extras.push((key, value));
    }
    Ok(args[0])
}

pub(crate) fn intent_get_data(vm: &mut Vm, args: &[JValue]) -> R {
    let data = match existing_native(vm, args[0])? {
        Native::Intent { data, .. } => data.clone(),
        _ => return Err(npe(vm)),
    };
    match data {
        Some(value) => alloc(vm, "Landroid/net/Uri;", Native::URI(value)),
        None => Ok(JValue::Null),
    }
}

pub(crate) fn intent_set_action(vm: &mut Vm, args: &[JValue]) -> R {
    let action = jstr(vm, args[1])?;
    let native = existing_native(vm, args[0])?;
    let Native::Intent { action: slot, .. } = native else {
        return Err(npe(vm));
    };
    *slot = Some(action);
    Ok(args[0])
}

pub(crate) fn context_wrapper_start_activity(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    if vm
        .activity_launcher
        .is_some_and(|launch| launch(vm, args[1]))
    {
        return Ok(JValue::Null);
    }
    Err(guest_exception(
        vm,
        "Landroid/content/ActivityNotFoundException;",
        "no host for this intent",
    ))
}

pub(crate) fn context_get_package_name(vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(new_str(vm, "dexvm.extension"))
}

pub(crate) fn activity_init(vm: &mut Vm, args: &[JValue]) -> R {
    let intent = alloc(
        vm,
        "Landroid/content/Intent;",
        Native::Intent {
            flags: 0,
            action: None,
            data: None,
            extras: Vec::new(),
        },
    )?;
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(Native::Activity {
        intent,
        window: JValue::Null,
        content_view: JValue::Null,
        focused_view: JValue::Null,
        requested_orientation: -1,
        fragment_manager: JValue::Null,
        finished: false,
    });
    Ok(JValue::Null)
}

pub(crate) fn activity_finish(vm: &mut Vm, args: &[JValue]) -> R {
    let native = existing_native(vm, args[0])?;
    let Native::Activity { finished, .. } = native else {
        return Err(npe(vm));
    };
    *finished = true;
    Ok(JValue::Null)
}

pub(crate) fn activity_get_intent(vm: &mut Vm, args: &[JValue]) -> R {
    let existing = require_payload!(vm, args[0] => Native::Activity { intent, .. } => *intent);
    let intent = if matches!(existing, JValue::Null) {
        let created = alloc(
            vm,
            "Landroid/content/Intent;",
            Native::Intent {
                flags: 0,
                action: None,
                data: None,
                extras: Vec::new(),
            },
        )?;
        let native = existing_native(vm, args[0])?;
        let Native::Activity { intent, .. } = native else {
            return Err(npe(vm));
        };
        *intent = created;
        created
    } else {
        existing
    };
    Ok(intent)
}

fn file_path(vm: &mut Vm, arg: JValue) -> Result<String, NatErr> {
    require_payload!(vm, arg => Native::File { path });
    Ok(path.clone())
}

pub(crate) fn file_init_string(vm: &mut Vm, args: &[JValue]) -> R {
    let path = jstr(vm, args[1])?;
    require_payload!(mut vm, args[0] => Native::File { path: dst });
    *dst = path;
    Ok(JValue::Null)
}

pub(crate) fn file_init_parent_string(vm: &mut Vm, args: &[JValue]) -> R {
    let parent = file_path(vm, args[1])?;
    let child = jstr(vm, args[2])?;
    let path = std::path::PathBuf::from(parent)
        .join(child)
        .to_string_lossy()
        .into_owned();
    require_payload!(mut vm, args[0] => Native::File { path: dst });
    *dst = path;
    Ok(JValue::Null)
}

pub(crate) fn file_init_parent_strings(vm: &mut Vm, args: &[JValue]) -> R {
    let parent = jstr(vm, args[1])?;
    let child = jstr(vm, args[2])?;
    let path = std::path::PathBuf::from(parent)
        .join(child)
        .to_string_lossy()
        .into_owned();
    require_payload!(mut vm, args[0] => Native::File { path: dst });
    *dst = path;
    Ok(JValue::Null)
}

fn check_file_read(vm: &mut Vm, path: &str) -> Result<(), NatErr> {
    check_native_permission(
        vm,
        &Permission::Filesystem(FilesystemPermission::ReadPath(path.to_owned())),
    )
}

fn check_file_write(vm: &mut Vm, path: &str) -> Result<(), NatErr> {
    check_native_permission(
        vm,
        &Permission::Filesystem(FilesystemPermission::WritePath(path.to_owned())),
    )
}

/// `FileOutputStream(File)`: permission-checked, truncates/creates the file
/// immediately (matching real semantics), then buffers writes the same way
/// okio's file sink does — reusing its `flush`/`close` natives.
pub(crate) fn file_output_stream_init(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[1])?;
    let append = args.get(2).is_some_and(|flag| flag.as_int() != 0);
    super::private_files::write(vm, &path, 0, || {
        std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(!append)
            .open(&path)
    })?
    .map_err(|e| fnf(vm, e.to_string()))?;
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(Native::OkioSink {
        path,
        bytes: Vec::new(),
        closed: false,
    });
    Ok(JValue::Null)
}

/// `FileOutputStream.flush()`: appends whatever hasn't been written yet.
pub(crate) fn file_output_stream_flush(vm: &mut Vm, args: &[JValue]) -> R {
    super::okio::flush_sink(vm, args[0], false)?;
    Ok(JValue::Null)
}

/// `FileOutputStream.close()`: flush, then mark closed.
pub(crate) fn file_output_stream_close(vm: &mut Vm, args: &[JValue]) -> R {
    file_output_stream_flush(vm, args)?;
    if let Some(Native::OkioSink { closed, .. }) = payload_mut(vm, args[0]) {
        *closed = true;
    }
    Ok(JValue::Null)
}

/// `File.listFiles() -> File[]`: real directory listing.
pub(crate) fn file_list_files(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[0])?;
    if vm.resources.application_file(&path).is_some() {
        return Ok(JValue::Null);
    }
    check_file_read(vm, &path)?;
    let Ok(entries) = std::fs::read_dir(&path) else {
        return Ok(JValue::Null);
    };
    let mut items = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path().to_string_lossy().into_owned();
        let file = alloc(vm, "Ljava/io/File;", Native::File { path: p })?;
        if let Some(&filter) = args.get(1).filter(|v| !v.is_null_ref()) {
            if inv_virt(vm, filter, "accept", "(Ljava/io/File;)Z", &[file])?.as_int() == 0 {
                continue;
            }
        }
        items.push(file);
    }
    object_array(vm, "Ljava/io/File;", items)
}

/// `File.mkdirs() -> boolean`: really creates the directory tree.
pub(crate) fn file_mkdirs(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[0])?;
    Ok(JValue::Int(i32::from(
        super::private_files::write(vm, &path, 0, || std::fs::create_dir_all(&path))?.is_ok(),
    )))
}

/// `File.exists() -> boolean`: real filesystem check.
pub(crate) fn file_exists(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[0])?;
    if vm.resources.application_file(&path).is_some() {
        return Ok(JValue::Int(1));
    }
    check_file_read(vm, &path)?;
    Ok(JValue::Int(i32::from(std::fs::metadata(&path).is_ok())))
}

/// `File.lastModified() -> long`: real mtime in epoch millis (0 when the
/// file is missing, exactly like the JVM).
pub(crate) fn file_last_modified(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[0])?;
    if vm.resources.application_file(&path).is_some() {
        return Ok(JValue::Long(0));
    }
    check_file_read(vm, &path)?;
    let millis = std::fs::metadata(&path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| {
            t.duration_since(std::time::UNIX_EPOCH)
                .ok()
                .map(|d| i64::try_from(d.as_millis()).unwrap_or(0))
        })
        .unwrap_or(0);
    Ok(JValue::Long(millis))
}

/// `File.length() -> long`: real size in bytes (0 when missing).
pub(crate) fn file_length(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[0])?;
    if let Some(file) = vm.resources.application_file(&path) {
        return Ok(JValue::Long(file.as_ref().len() as i64));
    }
    check_file_read(vm, &path)?;
    let len = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    Ok(JValue::Long(len as i64))
}

/// `File.isDirectory() -> boolean`: real check.
pub(crate) fn file_is_directory(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[0])?;
    if vm.resources.application_file(&path).is_some() {
        return Ok(JValue::Int(0));
    }
    check_file_read(vm, &path)?;
    Ok(JValue::Int(i32::from(
        std::fs::metadata(&path)
            .map(|m| m.is_dir())
            .unwrap_or(false),
    )))
}

pub(crate) fn file_is_file(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[0])?;
    if vm.resources.application_file(&path).is_some() {
        return Ok(JValue::Int(1));
    }
    check_file_read(vm, &path)?;
    Ok(JValue::Int(i32::from(
        std::fs::metadata(path).is_ok_and(|m| m.is_file()),
    )))
}

pub(crate) fn file_create_new_file(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[0])?;
    if vm.resources.application_file(&path).is_some() {
        return Ok(JValue::Int(0));
    }
    match super::private_files::write(vm, &path, 0, || {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
    })? {
        Ok(_) => Ok(JValue::Int(1)),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(JValue::Int(0)),
        Err(e) => Err(fnf(vm, e.to_string())),
    }
}

/// `File.delete() -> boolean`: really removes the file or empty directory.
pub(crate) fn file_delete(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[0])?;
    if vm.resources.application_file(&path).is_some() {
        return Ok(JValue::Int(0));
    }
    check_file_write(vm, &path)?;
    Ok(JValue::Int(i32::from(
        std::fs::remove_file(&path)
            .or_else(|_| std::fs::remove_dir(&path))
            .is_ok(),
    )))
}

/// `File.getAbsolutePath() -> String` / `File.getPath()`: the real path.
pub(crate) fn file_get_path(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[0])?;
    Ok(new_str(vm, &path))
}

pub(crate) fn file_get_absolute_path(vm: &mut Vm, args: &[JValue]) -> R {
    let path = std::path::PathBuf::from(file_path(vm, args[0])?);
    let absolute = if path.is_absolute() {
        path
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| std::path::PathBuf::from("/"))
            .join(path)
    };
    Ok(new_str(vm, &absolute.to_string_lossy()))
}

pub(crate) fn file_get_canonical_path(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[0])?;
    if vm.resources.application_file(&path).is_some() {
        return Ok(new_str(vm, &path));
    }
    check_file_read(vm, &path)?;
    let canonical = std::fs::canonicalize(&path).map_err(|e| ioe(vm, e.to_string()))?;
    Ok(new_str(vm, &canonical.to_string_lossy()))
}

pub(crate) fn file_get_name(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[0])?;
    let name = std::path::Path::new(&path)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(new_str(vm, &name))
}

pub(crate) fn file_get_parent(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[0])?;
    let Some(parent) = std::path::Path::new(&path).parent() else {
        return Ok(JValue::Null);
    };
    Ok(new_str(vm, &parent.to_string_lossy()))
}

pub(crate) fn file_get_parent_file(vm: &mut Vm, args: &[JValue]) -> R {
    let path = file_path(vm, args[0])?;
    let Some(parent) = std::path::Path::new(&path).parent() else {
        return Ok(JValue::Null);
    };
    alloc(
        vm,
        "Ljava/io/File;",
        Native::File {
            path: parent.to_string_lossy().into_owned(),
        },
    )
}

/// `File.createTempFile(prefix, suffix, directory) -> File`: creates a
/// unique real file next to the given directory.
pub(crate) fn file_create_temp_file(vm: &mut Vm, args: &[JValue]) -> R {
    let prefix = jstr(vm, args[0]).unwrap_or_default();
    let suffix = jstr(vm, args[1]).unwrap_or_default();
    let dir = file_path(vm, args[2])?;
    tempfile_in(vm, &dir, &prefix, &suffix)
}

/// `File.createTempFile(prefix, suffix) -> File`: 2-arg overload, using the
/// process's system temp directory.
pub(crate) fn file_create_temp_file_default_dir(vm: &mut Vm, args: &[JValue]) -> R {
    let prefix = jstr(vm, args[0]).unwrap_or_default();
    let suffix = jstr(vm, args[1]).unwrap_or_default();
    let dir = vm
        .private_files_root
        .clone()
        .unwrap_or_else(|| std::env::temp_dir().to_string_lossy().into_owned());
    tempfile_in(vm, &dir, &prefix, &suffix)
}

/// `File.renameTo(File) -> boolean`: real rename across the same filesystem.
pub(crate) fn file_rename_to(vm: &mut Vm, args: &[JValue]) -> R {
    let from = file_path(vm, args[0])?;
    let to = file_path(vm, args[1])?;
    if vm.resources.application_file(&from).is_some()
        || vm.resources.application_file(&to).is_some()
    {
        return Ok(JValue::Int(0));
    }
    check_file_write(vm, &from)?;
    Ok(JValue::Int(i32::from(
        super::private_files::write(vm, &to, 0, || std::fs::rename(&from, &to))?.is_ok(),
    )))
}

fn tempfile_in(vm: &mut Vm, dir: &str, prefix: &str, suffix: &str) -> R {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    if prefix.contains('/') || suffix.contains('/') {
        return Err(iae(vm, "temporary file name contains a path separator"));
    }
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let base = dir.trim_end_matches('/');
    let path = format!("{base}/{prefix}dexvm{}-{}{}", std::process::id(), n, suffix);
    super::private_files::write(vm, &path, 0, || {
        std::fs::create_dir_all(dir)?;
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
    })?
    .map_err(|error| fnf(vm, error.to_string()))?;
    alloc(vm, "Ljava/io/File;", Native::File { path })
}

/// `kotlin.io.FilesKt.resolve(File, String) -> File`: real path join.
pub(crate) fn fileskt_resolve(vm: &mut Vm, args: &[JValue]) -> R {
    let base = file_path(vm, args[0])?;
    let child = jstr(vm, args[1]).unwrap_or_default();
    let joined = {
        let mut p = std::path::PathBuf::from(&base);
        p.push(child);
        p.to_string_lossy().into_owned()
    };
    alloc(vm, "Ljava/io/File;", Native::File { path: joined })
}

/// Android ignores bytes outside the selected alphabet, not just whitespace.
/// An omitted suffix is legal; an explicit padding suffix must be complete.
/// Keep these semantics local to android.util, not java.util or Kotlin.
fn decode_android(vm: &mut Vm, mut input: Vec<u8>, flags: i32) -> R {
    use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};
    const CONFIG: GeneralPurposeConfig =
        GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true);
    const STD: GeneralPurpose = GeneralPurpose::new(&base64::alphabet::STANDARD, CONFIG);
    const URL: GeneralPurpose = GeneralPurpose::new(&base64::alphabet::URL_SAFE, CONFIG);

    let url = flags & 8 != 0;
    let pair = if url { b"-_" } else { b"+/" };
    input.retain(|b| b.is_ascii_alphanumeric() || *b == b'=' || pair.contains(b));
    if !input.ends_with(b"=") {
        match input.len() % 4 {
            2 => input.extend_from_slice(b"=="),
            3 => input.push(b'='),
            _ => {}
        }
    }
    let engine = if url { &URL } else { &STD };
    let decoded = engine
        .decode(&input)
        .map_err(|_| iae(vm, "Base64 decode failed"))?;
    drop(input);
    byte_array(vm, decoded)
}

fn base64_decode(vm: &mut Vm, args: &[JValue]) -> R {
    let input = jstr(vm, args[0])?.into_bytes();
    decode_android(vm, input, int_of(vm, args[1]))
}

/// `android.util.Base64.encodeToString(byte[], int)`.
fn base64_encode_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = bytes_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let flags = int_of(vm, args[1]);
    let url_safe = flags & 8 != 0;
    let no_padding = flags & 1 != 0;
    let raw = match (url_safe, no_padding) {
        (false, false) => STANDARD.encode(bytes),
        (false, true) => STANDARD_NO_PAD.encode(bytes),
        (true, false) => URL_SAFE.encode(bytes),
        (true, true) => URL_SAFE_NO_PAD.encode(bytes),
    };
    if flags & 2 != 0 || raw.is_empty() {
        return Ok(new_str(vm, &raw));
    }
    let newline = if flags & 4 != 0 { "\r\n" } else { "\n" };
    let mut wrapped = raw
        .as_bytes()
        .chunks(76)
        .map(|line| std::str::from_utf8(line).expect("base64 is ASCII"))
        .collect::<Vec<_>>()
        .join(newline);
    wrapped.push_str(newline);
    Ok(new_str(vm, &wrapped))
}

/// `Base64.decode(byte[], int) -> [B`: byte-input sibling of `base64_decode`.
fn base64_decode_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = bytes_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    decode_android(vm, bytes, int_of(vm, args[1]))
}

/// `Base64.encode(byte[], int) -> [B`: byte-output sibling of
/// `base64_encode_to_string` with the same flag semantics.
fn base64_encode_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = bytes_of(vm, args[0]).ok_or_else(|| npe(vm))?;
    let flags = int_of(vm, args[1]);
    let url_safe = flags & 8 != 0;
    let no_padding = flags & 1 != 0;
    let raw = match (url_safe, no_padding) {
        (false, false) => STANDARD.encode(bytes),
        (false, true) => STANDARD_NO_PAD.encode(bytes),
        (true, false) => URL_SAFE.encode(bytes),
        (true, true) => URL_SAFE_NO_PAD.encode(bytes),
    };
    let wrapped = if flags & 2 != 0 || raw.is_empty() {
        raw.into_bytes()
    } else {
        let newline: &[u8] = if flags & 4 != 0 { b"\r\n" } else { b"\n" };
        let mut out: Vec<u8> = raw.as_bytes().chunks(76).collect::<Vec<_>>().join(newline);
        out.extend_from_slice(newline);
        out
    };
    byte_array(vm, wrapped)
}

// ---------------------------------------------------------------------------
// android.widget / android.view stubs (headless host: UI never renders)
// ---------------------------------------------------------------------------

/// Generic empty-string stub for string getters.
fn ui_empty_string(vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(new_str(vm, ""))
}

/// `Toast.makeText(Context, CharSequence, int) -> Toast`.
fn toast_make_text(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(vm, "Landroid/widget/Toast;")
}

// ---------------------------------------------------------------------------
// android.os / Looper / Handler
// ---------------------------------------------------------------------------

/// `Looper.getMainLooper()` / `Looper.myLooper()`.
fn looper_instance(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(vm, "Landroid/os/Looper;")
}

/// `ParcelFileDescriptor.open(File, int)`: opaque handle (pdf renderers are
/// stubbed anyway).
fn parcel_fd_open(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(vm, "Landroid/os/ParcelFileDescriptor;")
}

// ---------------------------------------------------------------------------
// android.webkit stubs (no real webview on the host)
// ---------------------------------------------------------------------------

/// `ConsoleMessage$MessageLevel.values()`: the real five levels.
fn console_message_level_values(vm: &mut Vm, _args: &[JValue]) -> R {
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
fn url_util_valid_url(vm: &mut Vm, args: &[JValue]) -> R {
    let url = jstr(vm, args[0]).unwrap_or_default().to_ascii_lowercase();
    let valid = ["http://", "https://", "file://", "content://", "ftp://"]
        .iter()
        .any(|prefix| url.starts_with(prefix));
    Ok(JValue::Int(i32::from(valid)))
}

/// `CookieManager.getInstance() -> CookieManager`.
fn cookie_manager_instance(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(vm, "Landroid/webkit/CookieManager;")
}

// ---------------------------------------------------------------------------
// android.net.Uri real bridge
// ---------------------------------------------------------------------------

/// Percent-encode like `Uri.encode`: everything but letters, digits and
/// `-_.!~*'()` becomes %XX.
fn uri_encode_impl(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(percent_encoding::percent_encode_byte(b));
        }
    }
    out
}

pub(crate) fn percent_decode(s: &str) -> String {
    percent_encoding::percent_decode_str(s)
        .decode_utf8_lossy()
        .into_owned()
}

fn uri_string_of(vm: &mut Vm, v: JValue) -> Result<String, NatErr> {
    require_payload!(vm, v => Native::URI(s));
    Ok(s.clone())
}

/// Mutable access to a `Uri$Builder`'s accumulated string; fresh objects
/// (plain `new-instance`) get an empty payload on first use.
fn uri_builder_mut(vm: &mut Vm, v: JValue) -> Result<&mut Native, NatErr> {
    if !matches!(payload(vm, v), Some(Native::URI(_))) {
        let JValue::Obj(id) = v else {
            return Err(npe(vm));
        };
        let Some(object) = vm.arena.get_mut(id) else {
            return Err(npe(vm));
        };
        object.native = Some(Native::URI(String::new()));
    }
    existing_native(vm, v)
}

fn uri_builder_append_query(vm: &mut Vm, args: &[JValue]) -> R {
    let key = uri_encode_impl(&jstr(vm, args[1])?);
    let value = uri_encode_impl(&jstr(vm, args[2])?);
    let Native::URI(s) = uri_builder_mut(vm, args[0])? else {
        unreachable!("payload installed by uri_builder_mut")
    };
    if s.contains('?') {
        s.push('&');
    } else {
        s.push('?');
    }
    s.push_str(&key);
    s.push('=');
    s.push_str(&value);
    Ok(args[0])
}

fn uri_builder_append_segment(vm: &mut Vm, args: &[JValue], encoded: bool) -> R {
    let segment = jstr(vm, args[1])?;
    let segment = if encoded {
        segment
    } else {
        uri_encode_impl(&segment)
    };
    let Native::URI(s) = uri_builder_mut(vm, args[0])? else {
        unreachable!("payload installed by uri_builder_mut")
    };
    if !s.is_empty() && !s.ends_with('/') {
        s.push('/');
    }
    s.push_str(&segment);
    Ok(args[0])
}

fn uri_builder_fragment(vm: &mut Vm, args: &[JValue]) -> R {
    let fragment = uri_encode_impl(&jstr(vm, args[1])?);
    let Native::URI(s) = uri_builder_mut(vm, args[0])? else {
        unreachable!("payload installed by uri_builder_mut")
    };
    if let Some(idx) = s.find('#') {
        s.truncate(idx);
    }
    s.push('#');
    s.push_str(&fragment);
    Ok(args[0])
}

/// `Uri.parse(String) -> Uri`.
fn uri_parse(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[0])?;
    alloc(vm, "Landroid/net/Uri;", Native::URI(s))
}

fn uri_decode(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null_ref() {
        return Ok(JValue::Null);
    }
    let text = jstr(vm, args[0])?;
    Ok(vm.alloc_owned_string(percent_decode(&text)))
}

fn uri_from_file(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::File { path });
    let encoded = path
        .split('/')
        .map(uri_encode_impl)
        .collect::<Vec<_>>()
        .join("/");
    let prefix = if encoded.starts_with('/') {
        "file://"
    } else {
        "file:///"
    };
    alloc(
        vm,
        "Landroid/net/Uri;",
        Native::URI(format!("{prefix}{encoded}")),
    )
}

struct UriParts {
    host: Option<String>,
    path: String,
    query: Option<String>,
}

fn uri_parts_of(vm: &mut Vm, v: JValue) -> Result<UriParts, NatErr> {
    let s = uri_string_of(vm, v)?;
    let before_fragment = s.split_once('#').map_or(&*s, |(a, _)| a);
    let (before_query, query) = match before_fragment.split_once('?') {
        Some((a, b)) => (a, Some(b.to_string())),
        None => (before_fragment, None),
    };
    let rest = before_query
        .split_once(':')
        .map_or(before_query, |(_, b)| b);
    let (host, path) = match rest.strip_prefix("//") {
        Some(r) => match r.split_once('/') {
            Some((h, p)) => (Some(h.to_string()), format!("/{p}")),
            None => (Some(r.to_string()), String::new()),
        },
        None => (None, rest.to_string()),
    };
    Ok(UriParts { host, path, query })
}

fn uri_get_scheme(vm: &mut Vm, args: &[JValue]) -> R {
    let source = uri_string_of(vm, args[0])?;
    match source.split_once(':') {
        Some((scheme, _)) if !scheme.contains(['/', '?', '#']) => Ok(new_str(vm, scheme)),
        _ => Ok(JValue::Null),
    }
}

fn uri_get_host(vm: &mut Vm, args: &[JValue]) -> R {
    match uri_parts_of(vm, args[0])?.host {
        Some(host) => Ok(new_str(vm, &host)),
        None => Ok(JValue::Null),
    }
}

fn uri_get_encoded_query(vm: &mut Vm, args: &[JValue]) -> R {
    match uri_parts_of(vm, args[0])?.query {
        Some(query) => Ok(new_str(vm, &query)),
        None => Ok(JValue::Null),
    }
}

fn uri_get_query_parameter(vm: &mut Vm, args: &[JValue]) -> R {
    let uri = uri_string_of(vm, args[0])?;
    if uri
        .split_once(':')
        .is_some_and(|(_, rest)| !rest.starts_with('/'))
    {
        return Err(uoe(vm, "query parameters require a hierarchical URI"));
    }
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    let key = uri_encode_impl(&jstr(vm, args[1])?);
    let Some(query) = uri_parts_of(vm, args[0])?
        .query
        .filter(|value| !value.is_empty())
    else {
        return Ok(JValue::Null);
    };
    for pair in query.split('&') {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        if name == key {
            return Ok(new_str(vm, &percent_decode(&value.replace('+', " "))));
        }
    }
    Ok(JValue::Null)
}

// ---------------------------------------------------------------------------
// android.content leftovers
// ---------------------------------------------------------------------------

/// `SharedPreferences$Editor.putStringSet`: stored as a '\n'-joined string
/// (the host preference store has no set type).
fn editor_put_string_set(vm: &mut Vm, args: &[JValue]) -> R {
    let values = coll_elems(vm, args[2])?
        .into_iter()
        .map(|v| jstr(vm, v))
        .collect::<Result<Vec<_>, NatErr>>()?
        .join("\n");
    editor_put(vm, args, PreferenceValue::String(values))
}

/// `ContextWrapper.getExternalCacheDir() -> File`: a real per-VM host dir.
fn context_wrapper_external_cache_dir(vm: &mut Vm, _args: &[JValue]) -> R {
    let path = std::path::Path::new(vm.cache_root_path())
        .join("external")
        .to_string_lossy()
        .into_owned();
    alloc(vm, "Ljava/io/File;", Native::File { path })
}

fn context_wrapper_application_info(vm: &mut Vm, _args: &[JValue]) -> R {
    let class = vm
        .ensure_class_by_desc("Landroid/content/pm/ApplicationInfo;")
        .map_err(nat_fatal)?;
    let info = vm.alloc_instance(class).map_err(nat_fatal)?;
    let package = context_get_package_name(vm, &[])?;
    vm.instance_field_set(info, "packageName", package);
    if let Some(directory) = vm.private_files_root.clone() {
        let directory = new_str(vm, &directory);
        vm.instance_field_set(info, "dataDir", directory);
    }
    Ok(JValue::Obj(info))
}

fn context_package_manager(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(vm, "Landroid/content/pm/PackageManager;")
}

fn check_own_package(vm: &mut Vm, value: JValue) -> Result<JValue, NatErr> {
    let own = context_get_package_name(vm, &[])?;
    if jstr(vm, value)? != jstr(vm, own)? {
        return Err(guest_exception(
            vm,
            "Landroid/content/pm/PackageManager$NameNotFoundException;",
            "package is outside the guest context",
        ));
    }
    Ok(own)
}

fn application_label(vm: &mut Vm, _args: &[JValue]) -> R {
    let name = vm
        .read_resource("manifest.json")
        .map_err(nat_fatal)?
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|manifest| manifest["name"].as_str().map(str::to_owned));
    match name {
        Some(name) => Ok(vm.alloc_owned_string(name)),
        None => context_get_package_name(vm, &[]),
    }
}

fn package_info(vm: &mut Vm, args: &[JValue]) -> R {
    let package = check_own_package(vm, args[1])?;
    let application = context_wrapper_application_info(vm, &[])?;
    let class = vm
        .ensure_class_by_desc("Landroid/content/pm/PackageInfo;")
        .map_err(nat_fatal)?;
    let info = vm.alloc_instance(class).map_err(nat_fatal)?;
    vm.instance_field_set(info, "packageName", package);
    vm.instance_field_set(info, "applicationInfo", application);
    if let Some(version) = vm
        .read_resource("manifest.json")
        .map_err(nat_fatal)?
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|manifest| manifest["version"].as_i64())
        .and_then(|version| i32::try_from(version).ok())
    {
        let name = new_str(vm, &version.to_string());
        vm.instance_field_set(info, "versionCode", JValue::Int(version));
        vm.instance_field_set(info, "versionName", name);
    }
    Ok(JValue::Obj(info))
}

fn package_long_version_code(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Obj(info) = args[0] else {
        return Err(npe(vm));
    };
    let version = vm
        .instance_field_id(info, "versionCode")
        .map_or(0, |(_, value)| value.as_int());
    Ok(JValue::Long(i64::from(version)))
}

fn package_has_system_feature(vm: &mut Vm, args: &[JValue]) -> R {
    let supported = match jstr(vm, args[1])?.as_str() {
        "android.software.leanback" | "android.hardware.type.television" => vm.device.television,
        "android.hardware.touchscreen" => vm.device.touchscreen,
        _ => false,
    };
    Ok(JValue::Int(i32::from(supported)))
}

fn context_system_service(vm: &mut Vm, args: &[JValue]) -> R {
    match jstr(vm, args[1])?.as_str() {
        "clipboard" => clipboard::service(vm),
        "activity" => opaque_object(vm, "Landroid/app/ActivityManager;"),
        "connectivity" if vm.environment.is_some() => {
            alloc(vm, "Landroid/net/ConnectivityManager;", Native::Map(Vec::new()))
        }
        "window" => opaque_object(vm, "Landroid/view/WindowManager;"),
        "uimode" => opaque_object(vm, "Landroid/app/UiModeManager;"),
        _ => Ok(JValue::Null),
    }
}

fn ui_mode_type(vm: &Vm) -> i32 {
    const NORMAL: i32 = 1;
    const TELEVISION: i32 = 4;
    if vm.device.television {
        TELEVISION
    } else {
        NORMAL
    }
}

fn activity_manager_memory_info(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Obj(info) = args[1] else {
        return Err(npe(vm));
    };
    // Report the guest's allocation budget, independent of host system RAM.
    let available = vm.arena.remaining_charged_bytes();
    let low = available == 0 || vm.execution.check_allocation(0).is_err();
    for (field, value) in [
        ("totalMem", JValue::Long(vm.arena.limits.bytes as i64)),
        ("availMem", JValue::Long(available as i64)),
        ("threshold", JValue::Long(0)),
        ("lowMemory", JValue::Int(i32::from(low))),
    ] {
        if !vm.instance_field_set(info, field, value) {
            return Err(iae(vm, "expected ActivityManager.MemoryInfo"));
        }
    }
    Ok(JValue::Null)
}

fn intent_flags<const ADD: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    match existing_native(vm, args[0])? {
        Native::Intent { flags, .. } => {
            *flags = if ADD {
                *flags | args[1].as_int()
            } else {
                args[1].as_int()
            };
            Ok(args[0])
        }
        _ => Err(npe(vm)),
    }
}

fn intent_set_component(vm: &mut Vm, args: &[JValue]) -> R {
    existing_native(vm, args[0])?;
    widget_state::store(vm, args, "component")?;
    Ok(args[0])
}

// ---------------------------------------------------------------------------
// android.util extras
// ---------------------------------------------------------------------------

/// `Base64InputStream.<init>`: the decode stream is not implemented.
fn base64_input_stream_init(_vm: &mut Vm, _args: &[JValue]) -> R {
    log::warn!("Base64InputStream is not implemented on the host; it reads nothing");
    Ok(JValue::Null)
}

// ---------------------------------------------------------------------------
// android.content.res / android.app stubs
// ---------------------------------------------------------------------------

fn resources_system(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(vm, "Landroid/content/res/Resources;")
}

fn resources_display_metrics(vm: &mut Vm, _args: &[JValue]) -> R {
    let result = opaque_object(vm, "Landroid/util/DisplayMetrics;")?;
    let id = result.as_obj();
    if vm.environment.is_some() {
        let values = crate::vm::browser::request(vm, serde_json::json!({"op":"displayMetrics"}))?;
        for name in ["widthPixels", "heightPixels", "densityDpi"] {
            vm.instance_field_set(
                id,
                name,
                JValue::Int(
                    values[name]
                        .as_i64()
                        .and_then(|n| i32::try_from(n).ok())
                        .unwrap_or(0),
                ),
            );
        }
        for name in ["density", "scaledDensity", "xdpi", "ydpi"] {
            vm.instance_field_set(
                id,
                name,
                JValue::Float(values[name].as_f64().unwrap_or(0.0) as f32),
            );
        }
    } else {
        vm.instance_field_set(id, "density", JValue::Float(1.0));
        vm.instance_field_set(id, "scaledDensity", JValue::Float(1.0));
    }
    Ok(result)
}

// ---------------------------------------------------------------------------
// android.text stubs
// ---------------------------------------------------------------------------

/// `Html.fromHtml(String, int)`: returns the tag-stripped text as a String.
fn html_from_html(vm: &mut Vm, args: &[JValue]) -> R {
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
fn static_layout_builder_set(_vm: &mut Vm, args: &[JValue]) -> R {
    Ok(args[0])
}

/// `StaticLayout$Builder.obtain(CharSequence, int, int, TextPaint, int)`:
/// a fresh opaque builder (the host renders no text).
fn static_layout_builder_obtain_cs(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(vm, "Landroid/text/StaticLayout$Builder;")
}

// ---------------------------------------------------------------------------
// android.graphics leftovers (not in graphics.rs)
// ---------------------------------------------------------------------------

fn typeface_create_from_file(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(vm, "Landroid/graphics/Typeface;")
}

// ---------------------------------------------------------------------------
// android.icu.text stubs
// ---------------------------------------------------------------------------

fn break_iterator_instance(vm: &mut Vm, _args: &[JValue]) -> R {
    opaque_object(vm, "Landroid/icu/text/BreakIterator;")
}

/// `BreakIterator.first()`: text boundaries are not computed; 0 = start.
fn break_iterator_first(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Int(0))
}

/// `BreakIterator.next()`: no boundary past the start (DONE = -1).
fn break_iterator_next(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Int(-1))
}

/// `Normalizer2.normalize(CharSequence)`: without normalization, identity.
fn normalizer2_normalize(vm: &mut Vm, args: &[JValue]) -> R {
    let s = jstr(vm, args[1])?;
    Ok(new_str(vm, &s))
}

/// `SearchIterator.first()` / `next()`: no matches ever (DONE = -1).
fn search_iterator_done(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Int(-1))
}

// ---------------------------------------------------------------------------
// android native table
// ---------------------------------------------------------------------------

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
    ["Landroid/util/AtomicFile;"]
        instance "<init>" "(Ljava/io/File;)V" => atomic_file::init;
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
        instance "layout" "(IIII)V" => return_void;
        instance "measure" "(II)V" => return_void;
    ["Landroid/view/ViewGroup;"]
        instance "getChildCount" "()I" => ui::child_count;
        instance "getChildAt" "(I)Landroid/view/View;" => ui::child_at;
    ["Landroid/view/ViewGroup$LayoutParams;"] instance "<init>" "(II)V" => return_void;
    ["Landroid/view/View$MeasureSpec;"] static "makeMeasureSpec" "(II)I" => typed!(|size: i32, mode: i32| size + mode);
    ["Landroid/widget/Toast;"]
        static "makeText" "(Landroid/content/Context;Ljava/lang/CharSequence;I)Landroid/widget/Toast;" => toast_make_text;
        instance "show" "()V" => |_vm, _args| {
            log::warn!("Toast.show is a no-op on the headless host");
            Ok(JValue::Null)
        };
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
        instance "registerNetworkCallback" "(Landroid/net/NetworkRequest;Landroid/net/ConnectivityManager$NetworkCallback;)V" => rooted_native!(connectivity::register);
        instance "unregisterNetworkCallback" "(Landroid/net/ConnectivityManager$NetworkCallback;)V" => connectivity::unregister;
        instance "getActiveNetwork" "()Landroid/net/Network;" => rooted_native!(connectivity::active);
        instance "getAllNetworks" "()[Landroid/net/Network;" => rooted_native!(connectivity::all);
        instance "getNetworkCapabilities" "(Landroid/net/Network;)Landroid/net/NetworkCapabilities;" => connectivity::capabilities;
    ["Landroid/net/NetworkCapabilities;"]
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
        instance "getUrl" "()Ljava/lang/String;" => webview_url;
    ["Landroid/view/View;"] instance "postDelayed" "(Ljava/lang/Runnable;J)Z" => runnable_post;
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
        instance "setWebChromeClient" "(Landroid/webkit/WebChromeClient;)V" => return_void;
        instance "setLayerType" "(ILandroid/graphics/Paint;)V" => return_void;
        instance "onResume" "()V" => return_void;
        instance "resumeTimers" "()V" => return_void;
    ["Landroid/webkit/WebViewClient;"]
        instance "<init>" "()V" => return_void;
        instance "shouldInterceptRequest" "(Landroid/webkit/WebView;Landroid/webkit/WebResourceRequest;)Landroid/webkit/WebResourceResponse;" => rooted_native!(intercept_request);
        instance "shouldInterceptRequest" "(Landroid/webkit/WebView;Ljava/lang/String;)Landroid/webkit/WebResourceResponse;" => return_void;
        instance "onPageFinished" "(Landroid/webkit/WebView;Ljava/lang/String;)V" => return_void;
        instance "onPageStarted" "(Landroid/webkit/WebView;Ljava/lang/String;Landroid/graphics/Bitmap;)V" => return_void;
    ["Landroid/webkit/WebChromeClient;"] instance "<init>" "()V" => return_void;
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
    ["Landroid/text/Layout;"] instance "getHeight" "()I" => return_int::<0>;
    ["Landroid/text/StaticLayout$Builder;"]
        instance "setBreakStrategy" "(I)Landroid/text/StaticLayout$Builder;" => static_layout_builder_set;
        instance "setHyphenationFrequency" "(I)Landroid/text/StaticLayout$Builder;" => static_layout_builder_set;
        instance "setAlignment" "(Landroid/text/Layout$Alignment;)Landroid/text/StaticLayout$Builder;" => static_layout_builder_set;
        instance "setIncludePad" "(Z)Landroid/text/StaticLayout$Builder;" => static_layout_builder_set;
    ["Landroid/text/method/LinkMovementMethod;"]
        static "getInstance" "()Landroid/text/method/MovementMethod;" =>
            |vm, _| opaque_object(vm, "Landroid/text/method/LinkMovementMethod;");
    ["Landroid/text/util/Linkify;"] static "addLinks" "(Landroid/text/Spannable;I)Z" => return_int::<0>;
    // ---- android.net.Uri ----
    ["Landroid/net/Uri;"]
        static "encode" "(Ljava/lang/String;)Ljava/lang/String;" => typed!(|s: str| uri_encode_impl(s));
        static "decode" "(Ljava/lang/String;)Ljava/lang/String;" => uri_decode;
        static "fromFile" "(Ljava/io/File;)Landroid/net/Uri;" => uri_from_file;
        static "parse" "(Ljava/lang/String;)Landroid/net/Uri;" => uri_parse;
        instance "buildUpon" "()Landroid/net/Uri$Builder;" => |vm, args| {
            let s = uri_string_of(vm, args[0])?;
            alloc(vm, "Landroid/net/Uri$Builder;", Native::URI(s))
        };
        instance "getHost" "()Ljava/lang/String;" => uri_get_host;
        instance "getScheme" "()Ljava/lang/String;" => uri_get_scheme;
        instance "toString" "()Ljava/lang/String;" => |vm, args| {
            let value = uri_string_of(vm, args[0])?;
            Ok(new_str(vm, &value))
        };
        instance "getPath" "()Ljava/lang/String;" => |vm, args| {
            let path = uri_parts_of(vm, args[0])?.path;
            Ok(new_str(vm, &percent_decode(&path)))
        };
        instance "getEncodedPath" "()Ljava/lang/String;" => |vm, args| {
            let path = uri_parts_of(vm, args[0])?.path;
            Ok(new_str(vm, &path))
        };
        instance "getEncodedQuery" "()Ljava/lang/String;" => uri_get_encoded_query;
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
        instance "setData" "(Landroid/net/Uri;)Landroid/content/Intent;" => |vm, a| {
            let value = if a[1].is_null_ref() { None } else { Some(uri_string_of(vm, a[1])?) };
            match existing_native(vm, a[0])? {
                Native::Intent { data, .. } => {
                    *data = value;
                    Ok(a[0])
                }
                _ => Err(npe(vm)),
            }
        };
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
    ["Landroid/security/keystore/KeyGenParameterSpec$Builder;"]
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
            for field in ["alias", "purposes"] {
                if let Some(value) = vm.instance_field(a[0].as_obj(), field) {
                    vm.instance_field_set(id, field, value);
                }
            }
            Ok(spec)
        };
};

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
