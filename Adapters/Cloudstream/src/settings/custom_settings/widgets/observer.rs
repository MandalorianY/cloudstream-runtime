//! Settings controls have map-backed state, not runtime Android view payloads.
//! Retain listener registrations without inventing host focus or layout events.
use super::*;

const OBSERVER: &str = "Landroid/view/ViewTreeObserver;";

fn observer(vm: &mut Vm, a: &[JValue]) -> R {
    let existing = get(vm, a[0], "observer");
    if !existing.is_null_ref() {
        return Ok(existing);
    }
    let value = allocate(vm, OBSERVER)?;
    set(vm, a[0], "observer", value);
    Ok(value)
}

fn change(vm: &mut Vm, a: &[JValue], key: &str, add: bool) -> R {
    let mut listeners = list(vm, get(vm, a[0], key));
    if add {
        if listeners.len() >= 32 || a[1].is_null_ref() {
            return Err(failure(vm, "invalid view observer listener"));
        }
        listeners.push(a[1]);
    } else if let Some(index) = listeners.iter().position(|v| *v == a[1]) {
        listeners.remove(index);
    } else {
        return Ok(JValue::Null);
    }
    let updated = array(vm, listeners)?;
    set(vm, a[0], key, updated);
    Ok(JValue::Null)
}

pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    register(
        vm,
        "Landroid/view/View;",
        "getViewTreeObserver",
        "()Landroid/view/ViewTreeObserver;",
        true,
        observer,
    )?;
    register(vm, OBSERVER, "isAlive", "()Z", true, |_, _| {
        Ok(JValue::Int(1))
    })?;
    macro_rules! listeners {
        ($name:literal) => {
            vm.define_host_class(concat!(
                "Landroid/view/ViewTreeObserver$On",
                $name,
                "Listener;"
            ))
            .map_err(|e| e.to_string())?;
            register(
                vm,
                OBSERVER,
                concat!("addOn", $name, "Listener"),
                concat!("(Landroid/view/ViewTreeObserver$On", $name, "Listener;)V"),
                true,
                |vm, a| change(vm, a, $name, true),
            )?;
            register(
                vm,
                OBSERVER,
                concat!("removeOn", $name, "Listener"),
                concat!("(Landroid/view/ViewTreeObserver$On", $name, "Listener;)V"),
                true,
                |vm, a| change(vm, a, $name, false),
            )?;
        };
    }
    listeners!("GlobalFocusChange");
    listeners!("WindowFocusChange");
    listeners!("GlobalLayout");
    Ok(())
}

#[test]
fn observers_preserve_controls_and_remove_only_the_requested_registration() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install(&mut vm).unwrap();
    let view = new(&mut vm, "Landroid/view/View;").unwrap();
    set(&mut vm, view, "selected", JValue::Int(1));
    let owner = vm
        .invoke_virtual(
            view,
            "getViewTreeObserver",
            "()Landroid/view/ViewTreeObserver;",
        )
        .unwrap();
    assert_eq!(owner, observer(&mut vm, &[view]).unwrap());
    assert_eq!(get(&vm, view, "selected"), JValue::Int(1));
    let listener = new(
        &mut vm,
        "Landroid/view/ViewTreeObserver$OnGlobalFocusChangeListener;",
    )
    .unwrap();
    for method in [
        "addOnGlobalFocusChangeListener",
        "addOnGlobalFocusChangeListener",
        "removeOnGlobalFocusChangeListener",
    ] {
        invoke(
            &mut vm,
            owner,
            method,
            "(Landroid/view/ViewTreeObserver$OnGlobalFocusChangeListener;)V",
            vec![listener],
        )
        .unwrap();
    }
    assert_eq!(list(&vm, get(&vm, owner, "GlobalFocusChange")), [listener]);
}
