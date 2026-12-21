//! Guest preference maps, editor transactions, and the standalone preference file.

use super::*;
use std::collections::BTreeSet;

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

pub(super) fn default_shared_preferences(vm: &mut Vm, args: &[JValue]) -> R {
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
                PreferenceValue::StringSet(items) => {
                    out.push(5);
                    pref_u32(&mut out, items.len())?;
                    for item in items {
                        pref_bytes(&mut out, item.as_bytes())?;
                    }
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
                5 => {
                    let mut items = BTreeSet::new();
                    for _ in 0..reader.u32()? {
                        items.insert(reader.string()?);
                    }
                    PreferenceValue::StringSet(items)
                }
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

pub(super) fn shared_prefs_name(vm: &mut Vm, value: JValue) -> Result<String, NatErr> {
    require_payload!(vm, value => Native::SharedPreferences(name));
    Ok(name.clone())
}

pub(super) fn shared_prefs_get_all(vm: &mut Vm, args: &[JValue]) -> R {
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
            PreferenceValue::StringSet(values) => string_set(vm, values)?,

            PreferenceValue::Int(value) => box_value::<i32>(vm, value)?,
            PreferenceValue::Long(value) => box_value::<i64>(vm, value)?,
            PreferenceValue::Float(value) => box_value::<f32>(vm, value)?,
        };
        entries.push((vm.alloc_owned_string(key), value));
    }
    alloc(vm, "Ljava/util/HashMap;", Native::Map(entries))
}

pub(super) fn preference<'a>(
    vm: &'a mut Vm,
    args: &[JValue],
) -> Result<Option<&'a PreferenceValue>, NatErr> {
    let name = shared_prefs_name(vm, args[0])?;
    let key = jstr(vm, args[1])?;
    Ok(vm
        .shared_preferences
        .get(&name)
        .and_then(|values| values.get(&key)))
}

fn wrong_type(vm: &mut Vm) -> NatErr {
    guest_exception(
        vm,
        "Ljava/lang/ClassCastException;",
        "Preference type mismatch",
    )
}

fn string_set(vm: &mut Vm, values: BTreeSet<String>) -> R {
    let items = values
        .into_iter()
        .map(|value| vm.alloc_owned_string(value))
        .collect();
    set_alloc(vm, items)
}

macro_rules! preference_access {
    ($get:ident, $put:ident, $kind:ident, $ty:ty) => {
        pub(crate) fn $get(vm: &mut Vm, args: &[JValue]) -> R {
            Ok(match preference(vm, args)? {
                Some(PreferenceValue::$kind(value)) => value.register(),
                None => args[2],
                Some(_) => return Err(wrong_type(vm)),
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
        None => args[2],
        Some(_) => return Err(wrong_type(vm)),
    })
}

pub(crate) fn shared_prefs_get_string(vm: &mut Vm, args: &[JValue]) -> R {
    match preference(vm, args)? {
        None => Ok(args[2]),
        Some(PreferenceValue::String(value)) => {
            let value = value.clone();
            Ok(vm.alloc_owned_string(value))
        }
        Some(_) => Err(wrong_type(vm)),
    }
}

pub(crate) fn shared_prefs_contains(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(i32::from(preference(vm, args)?.is_some())))
}

pub(crate) fn shared_prefs_get_string_set(vm: &mut Vm, args: &[JValue]) -> R {
    match preference(vm, args)? {
        None => Ok(args[2]),
        Some(PreferenceValue::StringSet(values)) => {
            let values = values.clone();
            string_set(vm, values)
        }
        Some(_) => Err(wrong_type(vm)),
    }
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
    if args[2].is_null_ref() {
        return editor_remove(vm, args);
    }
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
    // A listener can reuse this editor immediately. Only subsequent writes
    // belong to its next transaction.
    require_payload!(mut vm, editor => Native::SharedPreferencesEditor { edits, clear, .. });
    edits.clear();
    *clear = false;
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
pub(super) fn editor_put_string_set(vm: &mut Vm, args: &[JValue]) -> R {
    if args[2].is_null_ref() {
        return editor_remove(vm, args);
    }
    let values = coll_elems(vm, args[2])?
        .into_iter()
        .map(|v| jstr(vm, v))
        .collect::<Result<BTreeSet<_>, NatErr>>()?;
    editor_put(vm, args, PreferenceValue::StringSet(values))
}

#[test]
fn string_set_round_trip_keeps_distinct_values_and_type() {
    with_vm(|vm| {
        let name = vm.alloc_string("prefs");
        let prefs = context_get_shared_prefs(vm, &[JValue::Null, name, JValue::Int(0)]).unwrap();
        let key = vm.alloc_string("choices");
        let editor = shared_prefs_edit(vm, &[prefs]).unwrap();
        let items = ["", "a\nb", "c"].map(|s| vm.alloc_string(s));
        let set = set_alloc(vm, items.to_vec()).unwrap();
        editor_put_string_set(vm, &[editor, key, set]).unwrap();
        editor_apply(vm, &[editor]).unwrap();
        let encoded = encode_shared_preferences(&vm.shared_preferences).unwrap();
        vm.shared_preferences = decode_shared_preferences(&encoded).unwrap();
        let read = shared_prefs_get_string_set(vm, &[prefs, key, JValue::Null]).unwrap();
        let mut values: Vec<_> = coll_elems(vm, read)
            .unwrap()
            .into_iter()
            .map(|v| jstr(vm, v).unwrap())
            .collect();
        values.sort();
        assert_eq!(values, ["", "a\nb", "c"]);
        assert!(matches!(
            shared_prefs_get_string(vm, &[prefs, key, JValue::Null]),
            Err(NatErr::Throw(_))
        ));
        editor_put_string_set(vm, &[editor, key, JValue::Null]).unwrap();
        editor_apply(vm, &[editor]).unwrap();
        assert_eq!(
            shared_prefs_get_string_set(vm, &[prefs, key, set]).unwrap(),
            set
        );
    });
}

#[test]
fn reused_editor_does_not_replay_clear_or_overwrite_newer_writes() {
    with_vm(|vm| {
        let name = vm.alloc_string("prefs");
        let prefs = context_get_shared_prefs(vm, &[JValue::Null, name, JValue::Int(0)]).unwrap();
        let [key, other, old, new] = ["key", "other", "old", "new"].map(|s| vm.alloc_string(s));
        let first = shared_prefs_edit(vm, &[prefs]).unwrap();
        let second = shared_prefs_edit(vm, &[prefs]).unwrap();
        editor_clear(vm, &[first]).unwrap();
        editor_put_string(vm, &[first, key, old]).unwrap();
        editor_apply(vm, &[first]).unwrap();
        editor_put_string(vm, &[second, key, new]).unwrap();
        editor_put_string(vm, &[second, other, new]).unwrap();
        editor_commit(vm, &[second]).unwrap();
        editor_commit(vm, &[first]).unwrap();
        for k in [key, other] {
            let value = shared_prefs_get_string(vm, &[prefs, k, JValue::Null]).unwrap();
            assert_eq!(jstr(vm, value).unwrap(), "new");
        }
    });
}
