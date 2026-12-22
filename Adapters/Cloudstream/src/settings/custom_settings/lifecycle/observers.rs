//! Lifecycle contracts shared by prompt and settings owners. Headless owners
//! are active while attached, matching the LiveData and coroutine adapters.
use super::*;

const LIFE: &str = "Landroidx/lifecycle/Lifecycle;";
const OBSERVER: &str = "Landroidx/lifecycle/LifecycleObserver;";
const DEFAULT: &str = "Landroidx/lifecycle/DefaultLifecycleObserver;";
const EVENT_OBSERVER: &str = "Landroidx/lifecycle/LifecycleEventObserver;";
const EVENT: &str = "Landroidx/lifecycle/Lifecycle$Event;";
const STATE: &str = "Landroidx/lifecycle/Lifecycle$State;";
const CALLBACK: &str = "(Landroidx/lifecycle/LifecycleOwner;)V";
const CHANGE: &str = "(Landroidx/lifecycle/LifecycleOwner;Landroidx/lifecycle/Lifecycle$Event;)V";
const ACTION: &str = "(Landroidx/lifecycle/LifecycleObserver;)V";
const UP: [(&str, &str); 3] = [
    ("onCreate", "ON_CREATE"),
    ("onStart", "ON_START"),
    ("onResume", "ON_RESUME"),
];
const DOWN: [(&str, &str); 3] = [
    ("onPause", "ON_PAUSE"),
    ("onStop", "ON_STOP"),
    ("onDestroy", "ON_DESTROY"),
];

fn observers(vm: &Vm, life: JValue) -> Vec<JValue> {
    list(vm, get(vm, life, "lifecycleObservers"))
}

fn remove(vm: &mut Vm, args: &[JValue]) -> R {
    let mut entries = observers(vm, args[0]);
    if let Some(pos) = entries.iter().position(|v| *v == args[1]) {
        entries.remove(pos);
        let value = array(vm, entries)?;
        set(vm, args[0], "lifecycleObservers", value);
    }
    Ok(JValue::Null)
}

fn constant(vm: &mut Vm, class: &str, name: &str) -> R {
    let field = dexvm::vm::FieldRef {
        class_desc: vm.intern(class),
        name: vm.intern(name),
        ty: vm.intern(class),
    };
    vm.static_field_get(field).map_err(NatErr::Fatal)
}

fn has_callback(vm: &mut Vm, receiver: JValue, name: &str, sig: &str) -> bool {
    let Some(class) = vm.object_class(receiver) else {
        return false;
    };
    let method = dexvm::vm::MethodRef {
        class_desc: vm.classes[class as usize].descriptor,
        name: vm.intern(name),
        sig: vm.intern(sig),
        ret: vm.intern("V"),
        args: if sig == CHANGE {
            vec![vm.intern(OWNER), vm.intern(EVENT)]
        } else {
            vec![vm.intern(OWNER)]
        },
    };
    vm.inspect_receiver_target(class, &method).is_some()
}

fn notify(vm: &mut Vm, life: JValue, observer: JValue, events: &[(&str, &str)]) -> R {
    let owner = get(vm, life, "owner");
    for &(method, name) in events {
        // A callback can remove itself or another observer, or destroy its owner.
        if !observers(vm, life).contains(&observer) {
            break;
        }
        if has_callback(vm, observer, method, CALLBACK) {
            invoke(vm, observer, method, CALLBACK, vec![owner])?;
        }
        if has_callback(vm, observer, "onStateChanged", CHANGE) {
            let event = constant(vm, EVENT, name)?;
            invoke(vm, observer, "onStateChanged", CHANGE, vec![owner, event])?;
        }
    }
    Ok(JValue::Null)
}

fn add_observer(vm: &mut Vm, args: &[JValue]) -> R {
    let (life, observer) = (args[0], args[1]);
    if observer.is_null_ref() {
        return Err(failure(vm, "null lifecycle observer"));
    }
    let mut entries = observers(vm, life);
    if get(vm, life, "destroyed") == JValue::Int(1) || entries.contains(&observer) {
        return Ok(JValue::Null);
    }
    if entries.len() >= 256 {
        return Err(failure(vm, "lifecycle observer limit"));
    }
    entries.push(observer);
    let value = array(vm, entries)?;
    set(vm, life, "lifecycleObservers", value);
    if let Err(error) = notify(vm, life, observer, &UP) {
        remove(vm, args)?;
        return Err(error);
    }
    Ok(JValue::Null)
}

pub(super) fn destroy(vm: &mut Vm, life: JValue) -> R {
    let result = observers(vm, life)
        .into_iter()
        .rev()
        .try_for_each(|observer| notify(vm, life, observer, &DOWN).map(|_| ()));
    set(vm, life, "lifecycleObservers", JValue::Null);
    set(vm, life, "owner", JValue::Null);
    result.map(|_| JValue::Null)
}

fn install_enum(vm: &mut Vm, desc: &str, constants: &[&str]) -> Result<(), String> {
    let class = vm.define_host_class(desc).map_err(|e| e.to_string())?;
    let base = vm
        .ensure_class_by_desc("Ljava/lang/Enum;")
        .map_err(|e| e.to_string())?;
    vm.classes[class as usize].superclass = Some(base);
    for (ordinal, &name) in constants.iter().enumerate() {
        let key = (vm.intern(name), vm.intern(desc));
        if vm.classes[class as usize].static_fields.contains_key(&key) {
            continue;
        }
        let value = vm
            .alloc_native(
                desc,
                Native::Enum {
                    name: name.into(),
                    ordinal: ordinal as i32,
                },
            )
            .map_err(|e| e.to_string())?;
        let owner = &mut vm.classes[class as usize];
        owner
            .static_fields
            .insert(key, (class, owner.statics.len() as u32));
        owner.statics.push(value);
        owner.statics_lazy.push(None);
    }
    Ok(())
}

pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    let base = vm.define_host_class(OBSERVER).map_err(|e| e.to_string())?;
    for desc in [OBSERVER, DEFAULT, EVENT_OBSERVER] {
        let class = vm.define_host_class(desc).map_err(|e| e.to_string())?;
        let defined = &mut vm.classes[class as usize];
        defined.is_interface = true;
        defined.is_abstract = true;
        if class != base && !defined.interfaces.contains(&base) {
            defined.interfaces.push(base);
        }
    }
    install_enum(
        vm,
        EVENT,
        &[
            "ON_CREATE",
            "ON_START",
            "ON_RESUME",
            "ON_PAUSE",
            "ON_STOP",
            "ON_DESTROY",
            "ON_ANY",
        ],
    )?;
    install_enum(
        vm,
        STATE,
        &["DESTROYED", "INITIALIZED", "CREATED", "STARTED", "RESUMED"],
    )?;
    register(
        vm,
        STATE,
        "isAtLeast",
        "(Landroidx/lifecycle/Lifecycle$State;)Z",
        true,
        |vm, args| {
            let state = invoke(vm, args[0], "ordinal", "()I", vec![])?;
            let minimum = invoke(vm, args[1], "ordinal", "()I", vec![])?;
            match (state, minimum) {
                (JValue::Int(actual), JValue::Int(required)) => {
                    Ok(JValue::Int(i32::from(actual >= required)))
                }
                _ => Err(failure(vm, "invalid lifecycle state")),
            }
        },
    )?;
    register(
        vm,
        LIFE,
        "getCurrentState",
        "()Landroidx/lifecycle/Lifecycle$State;",
        true,
        |vm, args| {
            let state = if get(vm, args[0], "destroyed") == JValue::Int(1) {
                "DESTROYED"
            } else {
                "RESUMED"
            };
            constant(vm, STATE, state)
        },
    )?;
    register(vm, LIFE, "addObserver", ACTION, true, add_observer)?;
    register(vm, LIFE, "removeObserver", ACTION, true, remove)?;
    // D8 moves Java interface defaults to a companion class. These callbacks
    // have empty default bodies; overrides remain on the guest observer.
    for name in [
        "$default$onCreate",
        "$default$onStart",
        "$default$onResume",
        "$default$onPause",
        "$default$onStop",
        "$default$onDestroy",
    ] {
        register(
            vm,
            "Landroidx/lifecycle/DefaultLifecycleObserver$-CC;",
            name,
            "(Landroidx/lifecycle/DefaultLifecycleObserver;Landroidx/lifecycle/LifecycleOwner;)V",
            false,
            |_, _| Ok(JValue::Null),
        )?;
    }
    Ok(())
}
