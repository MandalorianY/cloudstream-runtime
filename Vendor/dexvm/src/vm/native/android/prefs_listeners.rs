//! Preference change observers belong to one guest VM and do not retain guest listeners.
use super::*;

const MAX_LISTENERS: usize = 256;

pub(super) fn register(vm: &mut Vm, args: &[JValue]) -> R {
    let name = shared_prefs_name(vm, args[0])?;
    let listener = args[1];
    if listener.is_null_ref()
        || vm
            .preference_listeners
            .get(&name)
            .is_some_and(|listeners| listeners.contains(&listener))
    {
        return Ok(JValue::Null);
    }
    if vm
        .preference_listeners
        .values()
        .map(Vec::len)
        .sum::<usize>()
        >= MAX_LISTENERS
    {
        return Err(iae(vm, "preference listener limit"));
    }
    vm.preference_listeners
        .entry(name)
        .or_default()
        .push(listener);
    Ok(JValue::Null)
}

pub(super) fn unregister(vm: &mut Vm, args: &[JValue]) -> R {
    let name = shared_prefs_name(vm, args[0])?;
    if let Some(listeners) = vm.preference_listeners.get_mut(&name) {
        listeners.retain(|&listener| listener != args[1]);
        if listeners.is_empty() {
            vm.preference_listeners.remove(&name);
        }
    }
    Ok(JValue::Null)
}

pub(super) fn notify(
    vm: &mut Vm,
    name: &str,
    cleared: bool,
    keys: &[String],
) -> Result<(), NatErr> {
    if !cleared && keys.is_empty() {
        return Ok(());
    }
    let Some(listeners) = vm.preference_listeners.get(name).cloned() else {
        return Ok(());
    };
    vm.with_native_roots(&listeners, |vm, listeners| {
        let prefs = alloc(
            vm,
            "Landroid/content/SharedPreferences;",
            Native::SharedPreferences(name.into()),
        )?;
        for key in cleared
            .then_some(None)
            .into_iter()
            .chain(keys.iter().map(Some))
        {
            let key = key.map_or(JValue::Null, |key| vm.alloc_string(key));
            for &listener in listeners {
                inv_virt(
                    vm,
                    listener,
                    "onSharedPreferenceChanged",
                    "(Landroid/content/SharedPreferences;Ljava/lang/String;)V",
                    &[prefs, key],
                )?;
            }
        }
        Ok(JValue::Null)
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CALLBACK: &str = "Ltest/PreferenceListener;";
    fn observe(vm: &mut Vm, args: &[JValue]) -> R {
        let name = shared_prefs_name(vm, args[1])?;
        let key = if args[2].is_null_ref() {
            "cleared".into()
        } else {
            jstr(vm, args[2])?
        };
        let value = vm
            .shared_preferences
            .get(&name)
            .and_then(|prefs| prefs.get(&key))
            .cloned();
        let count = vm
            .shared_preferences
            .entry("notifications".into())
            .or_default()
            .entry(key)
            .or_insert(PreferenceValue::Int(0));
        let PreferenceValue::Int(count) = count else {
            panic!("expected observer count")
        };
        if *count == 0 && value.is_some() {
            assert_eq!(value, Some(PreferenceValue::Bool(true)));
        }
        *count += 1;
        Ok(JValue::Null)
    }

    #[test]
    fn notifies_after_apply_and_discards_collected_listeners() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        vm.register_native(ne!(
            CALLBACK,
            "onSharedPreferenceChanged",
            "(Landroid/content/SharedPreferences;Ljava/lang/String;)V",
            true,
            observe
        ))
        .unwrap();
        let listener = alloc(&mut vm, CALLBACK, Native::Opaque).unwrap();
        let prefs = alloc(
            &mut vm,
            "Landroid/content/SharedPreferences;",
            Native::SharedPreferences("sample".into()),
        )
        .unwrap();
        let editor = shared_prefs_edit(&mut vm, &[prefs]).unwrap();
        register(&mut vm, &[prefs, listener]).unwrap();
        register(&mut vm, &[prefs, listener]).unwrap();
        let key = vm.alloc_string("enabled");
        editor_put_boolean(&mut vm, &[editor, key, JValue::Int(1)]).unwrap();
        editor_apply(&mut vm, &[editor]).unwrap();
        editor_apply(&mut vm, &[editor]).unwrap();
        assert_eq!(
            vm.shared_preferences["notifications"]["enabled"],
            PreferenceValue::Int(1)
        );
        let cleared = shared_prefs_edit(&mut vm, &[prefs]).unwrap();
        editor_clear(&mut vm, &[cleared]).unwrap();
        editor_commit(&mut vm, &[cleared]).unwrap();
        assert_eq!(
            vm.shared_preferences["notifications"]["cleared"],
            PreferenceValue::Int(1)
        );
        vm.gc(&[prefs.as_obj(), editor.as_obj()]);
        assert!(vm.preference_listeners.is_empty());
    }
}
