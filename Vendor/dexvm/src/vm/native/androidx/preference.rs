//! AndroidX preference host shims.

use crate::vm::native::*;

use crate::vm::native::android::prefs_ctx;

pub(crate) fn prefs_obj(vm: &mut Vm, args: &[JValue]) -> R {
    let this = receiver_id(vm, args)?;
    let desc = vm.str_of(vm.classes[vm.arena.objects[this as usize].class as usize].descriptor);
    vm.arena.objects[this as usize].native =
        Some(if desc == "Landroidx/preference/PreferenceScreen;" {
            Native::PreferenceScreen {
                children: Vec::new(),
                title: None,
            }
        } else {
            Native::Preference {
                key: None,
                title: None,
                summary: None,
                default_value: JValue::Null,
                enabled: true,
                visible: true,
                options: Default::default(),
            }
        });
    Ok(JValue::Null)
}

pub(crate) fn prefs_set(vm: &mut Vm, args: &[JValue]) -> R {
    let value = args.get(1).copied().unwrap_or(JValue::Null);
    let value = match payload(vm, value) {
        Some(Native::BoolBox(b)) => JValue::Int((*b).into()),
        _ => value,
    };
    require_payload!(mut vm, args[0] => Native::Preference { default_value, .. });
    *default_value = value;
    Ok(JValue::Null)
}

fn prefs_add_preference(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::PreferenceScreen { children, .. });
    children.push(args[1]);
    Ok(JValue::Int(1))
}

fn prefs_find_index_of_value(vm: &mut Vm, args: &[JValue]) -> R {
    let target = peek_str(vm, args[1]).unwrap_or_default();
    require_payload!(vm, args[0] => Native::Preference { options, .. });
    let index = options
        .entry_values
        .iter()
        .position(|&v| peek_str(vm, v).unwrap_or_default() == target);
    Ok(JValue::Int(index.map_or(-1, |i| i as i32)))
}

macro_rules! preference {
    (option $field:ident) => {
        |vm, args| {
            require_payload!(mut vm, args[0] => Native::Preference { options, .. });
            options.$field = args.get(1).copied();
            Ok(JValue::Null)
        }
    };
    (flag $field:ident) => {
        |vm, args| {
            require_payload!(mut vm, args[0] => Native::Preference { $field, .. });
            *$field = args.get(1).is_none_or(|v| v.as_int() != 0);
            Ok(JValue::Null)
        }
    };
    ($field:ident) => {
        |vm, args| {
            require_payload!(mut vm, args[0] => Native::Preference { $field, .. });
            *$field = args.get(1).copied();
            Ok(JValue::Null)
        }
    };
}

fn set_title(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::Preference { title, .. } | Native::PreferenceScreen { title, .. });
    *title = args.get(1).copied();
    Ok(JValue::Null)
}

fn choices<const VALUES: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(&array) = args.get(1) {
        let items = match payload(vm, array) {
            Some(Native::Array(ArrayData::Obj(items))) => items.clone(),
            _ => Vec::new(),
        };
        require_payload!(mut vm, args[0] => Native::Preference { options, .. });
        if VALUES {
            options.entry_values = items;
        } else {
            options.entries = items;
        }
        return Ok(JValue::Null);
    }
    require_payload!(vm, args[0] => Native::Preference { options, .. });
    let items = if VALUES {
        &options.entry_values
    } else {
        &options.entries
    };
    object_array(vm, "Ljava/lang/CharSequence;", items.clone())
}

macro_rules! choice_fields {
    ($class:expr,) => {
        binding_table! { [$class]
            instance "setEntries" "([Ljava/lang/CharSequence;)V" => choices::<false>;
            instance "setEntryValues" "([Ljava/lang/CharSequence;)V" => choices::<true>;
            instance "getEntries" "()[Ljava/lang/CharSequence;" => choices::<false>;
            instance "getEntryValues" "()[Ljava/lang/CharSequence;" => choices::<true>;
        }
    };
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Landroidx/preference/PreferenceScreen;"] instance "addPreference" "(Landroidx/preference/Preference;)Z" => prefs_add_preference;
    ["Landroidx/preference/EditTextPreference;"]
        instance "setOnPreferenceChangeListener" "(Landroidx/preference/Preference$OnPreferenceChangeListener;)V" => preference!(option change_listener);
        instance "setOnBindEditTextListener" "(Landroidx/preference/EditTextPreference$OnBindEditTextListener;)V" => preference!(option bind_listener);
        instance "setDialogMessage" "(Ljava/lang/CharSequence;)V" => preference!(option dialog_message);
        instance "setDialogTitle" "(Ljava/lang/CharSequence;)V" => preference!(option dialog_title);
        instance "setText" "(Ljava/lang/String;)V" => preference!(option text);
        instance "setEnabled" "(Z)V" => preference!(flag enabled);
    ["Landroidx/preference/ListPreference;"]
        family choice_fields ();
        instance "getKey" "()Ljava/lang/String;" => getter!(Preference { key, .. } => key.unwrap_or(JValue::Null));
        instance "findIndexOfValue" "(Ljava/lang/String;)I" => prefs_find_index_of_value;
        instance "setOnPreferenceChangeListener" "(Landroidx/preference/Preference$OnPreferenceChangeListener;)V" => preference!(option change_listener);
    ["Landroidx/preference/MultiSelectListPreference;"]
        family choice_fields ();
        instance "setOnPreferenceChangeListener" "(Landroidx/preference/Preference$OnPreferenceChangeListener;)V" => preference!(option change_listener);
        instance "setEnabled" "(Z)V" => preference!(flag enabled);
        instance "setDialogTitle" "(Ljava/lang/CharSequence;)V" => preference!(option dialog_title);
    ["Landroidx/preference/CheckBoxPreference;"]
        instance "setOnPreferenceChangeListener" "(Landroidx/preference/Preference$OnPreferenceChangeListener;)V" => preference!(option change_listener);
        instance "setVisible" "(Z)V" => preference!(flag visible);
        instance "getKey" "()Ljava/lang/String;" => getter!(Preference { key, .. } => key.unwrap_or(JValue::Null));
    ["Landroidx/preference/EditTextPreference;"]
        instance "getKey" "()Ljava/lang/String;" => getter!(Preference { key, .. } => key.unwrap_or(JValue::Null));
        instance "setOnPreferenceClickListener" "(Landroidx/preference/Preference$OnPreferenceClickListener;)V" => preference!(option click_listener);
    ["Landroidx/preference/Preference;"]
        instance "setOnPreferenceChangeListener" "(Landroidx/preference/Preference$OnPreferenceChangeListener;)V" => preference!(option change_listener);
    ["Landroidx/preference/SwitchPreferenceCompat;"]
        instance "setSummaryOff" "(Ljava/lang/CharSequence;)V" => preference!(option summary_off);
        instance "setSummaryOn" "(Ljava/lang/CharSequence;)V" => preference!(option summary_on);
        instance "setOnPreferenceChangeListener" "(Landroidx/preference/Preference$OnPreferenceChangeListener;)V" => preference!(option change_listener);
    ["Landroidx/preference/Preference;"]
        instance "<init>" "(Landroid/content/Context;)V" => prefs_obj;
        instance "setKey" "(Ljava/lang/String;)V" => preference!(key);
        instance "setTitle" "(Ljava/lang/CharSequence;)V" => set_title;
        instance "setSummary" "(Ljava/lang/CharSequence;)V" => preference!(summary);
        instance "setDefaultValue" "(Ljava/lang/Object;)V" => prefs_set;
    ["Landroidx/preference/PreferenceScreen;"]
        instance "<init>" "(Landroid/content/Context;)V" => prefs_obj;
        instance "getContext" "()Landroid/content/Context;" => prefs_ctx;
        instance "setTitle" "(Ljava/lang/CharSequence;)V" => set_title;
    ["Landroidx/preference/SwitchPreferenceCompat;"]
        instance "<init>" "(Landroid/content/Context;)V" => prefs_obj;
        instance "setKey" "(Ljava/lang/String;)V" => preference!(key);
        instance "setTitle" "(Ljava/lang/CharSequence;)V" => set_title;
        instance "setSummary" "(Ljava/lang/CharSequence;)V" => preference!(summary);
        instance "setDefaultValue" "(Ljava/lang/Object;)V" => prefs_set;
        instance "setEnabled" "(Z)V" => preference!(flag enabled);
        instance "setVisible" "(Z)V" => preference!(flag visible);
};

#[test]
fn preference_listeners_and_metadata_do_not_replace_defaults() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let pref = opaque_object(&mut vm, "Landroidx/preference/EditTextPreference;").unwrap();
    prefs_obj(&mut vm, &[pref]).unwrap();
    let initial = vm.alloc_string("initial");
    let title = vm.alloc_string("title");
    let listener = opaque_object(&mut vm, "Ljava/lang/Object;").unwrap();
    let signature = "(Landroidx/preference/Preference$OnPreferenceChangeListener;)V";
    for (name, sig, value) in [
        ("setDefaultValue", "(Ljava/lang/Object;)V", initial),
        ("setDialogTitle", "(Ljava/lang/CharSequence;)V", title),
        ("setOnPreferenceChangeListener", signature, listener),
        ("setEnabled", "(Z)V", JValue::Int(0)),
    ] {
        vm.invoke_virtual_args(pref, name, sig, vec![value])
            .unwrap();
    }
    vm.gc(&[pref.as_obj()]);
    let Some(Native::Preference {
        default_value,
        enabled,
        options,
        ..
    }) = payload(&vm, pref)
    else {
        panic!("lost preference");
    };
    assert_eq!(*default_value, initial);
    assert!(!enabled);
    assert_eq!(options.dialog_title, Some(title));
    assert_eq!(options.change_listener, Some(listener));
    assert_eq!(peek_str(&vm, title), Some("title"));
    assert!(vm.arena.is_allocated(listener.as_obj()));
    vm.invoke_virtual_args(
        pref,
        "setOnPreferenceChangeListener",
        signature,
        vec![JValue::Null],
    )
    .unwrap();
    vm.gc(&[pref.as_obj()]);
    assert!(!vm.arena.is_allocated(listener.as_obj()));
}
