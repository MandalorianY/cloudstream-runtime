//! Per-VM observable values. Host owners are active from attachment until destruction.
use super::*;

const LIVE: &str = "Landroidx/lifecycle/LiveData;";
const MUTABLE: &str = "Landroidx/lifecycle/MutableLiveData;";
const TASK: &str = "Ldexvm/internal/LiveDataPost;";
const LINK: &str = "Ldexvm/internal/LiveDataSubscription;";

fn links(vm: &Vm, owner: JValue) -> Vec<JValue> {
    list(vm, get(vm, owner, "subscriptions"))
}
fn attach(vm: &mut Vm, owner: JValue, entry: JValue) -> R {
    let mut items = links(vm, owner);
    if items.len() >= 256 {
        return Err(failure(vm, "observer limit"));
    }
    items.push(entry);
    let value = array(vm, items)?;
    set(vm, owner, "subscriptions", value);
    Ok(JValue::Null)
}
fn unlink(vm: &mut Vm, owner: JValue, entry: JValue) -> R {
    if owner.is_null_ref() {
        return Ok(JValue::Null);
    }
    let mut items = links(vm, owner);
    items.retain(|v| *v != entry);
    let value = array(vm, items)?;
    set(vm, owner, "subscriptions", value);
    Ok(JValue::Null)
}
fn remove(vm: &mut Vm, entry: JValue) -> R {
    let data = get(vm, entry, "data");
    let life = get(vm, entry, "life");
    if get(vm, data, "dispatching") == JValue::Int(1) {
        set(vm, data, "restart", JValue::Int(1));
    }
    unlink(vm, data, entry)?;
    unlink(vm, life, entry)?;
    set(vm, entry, "observer", JValue::Null);
    Ok(JValue::Null)
}
pub(super) fn destroy(vm: &mut Vm, life: JValue) -> R {
    for entry in links(vm, life) {
        remove(vm, entry)?;
    }
    Ok(JValue::Null)
}
fn lifecycle_of(vm: &mut Vm, owner: JValue) -> R {
    let life = invoke(
        vm,
        owner,
        "getLifecycle",
        "()Landroidx/lifecycle/Lifecycle;",
        vec![],
    )?;
    if life.is_null_ref() {
        return Err(failure(vm, "missing observer lifecycle"));
    }
    Ok(life)
}
fn observe(vm: &mut Vm, a: &[JValue]) -> R {
    let data = a[0];
    let observer = a[a.len() - 1];
    if observer.is_null_ref() {
        return Err(failure(vm, "null observer"));
    }
    let life = if a.len() == 3 {
        lifecycle_of(vm, a[1])?
    } else {
        JValue::Null
    };
    if get(vm, life, "destroyed") == JValue::Int(1) {
        return Ok(JValue::Null);
    }
    for entry in links(vm, data) {
        if get(vm, entry, "observer") == observer {
            if get(vm, entry, "life") != life {
                return Err(failure(
                    vm,
                    "observer already registered with different owner",
                ));
            }
            return Ok(JValue::Null);
        }
    }
    let entry = allocate(vm, LINK)?;
    set(vm, entry, "data", data);
    set(vm, entry, "life", life);
    set(vm, entry, "observer", observer);
    attach(vm, data, entry)?;
    if !life.is_null_ref() {
        if let Err(e) = attach(vm, life, entry) {
            unlink(vm, data, entry)?;
            return Err(e);
        }
    }
    dispatch(vm, data)
}
fn dispatch(vm: &mut Vm, data: JValue) -> R {
    if get(vm, data, "dispatching") == JValue::Int(1) {
        set(vm, data, "restart", JValue::Int(1));
        return Ok(JValue::Null);
    }
    set(vm, data, "dispatching", JValue::Int(1));
    let result = deliver(vm, data);
    set(vm, data, "dispatching", JValue::Int(0));
    result
}
fn deliver(vm: &mut Vm, data: JValue) -> R {
    for _ in 0..256 {
        let version = get(vm, data, "version");
        set(vm, data, "restart", JValue::Int(0));
        for entry in links(vm, data) {
            let observer = get(vm, entry, "observer");
            if observer.is_null_ref() || get(vm, entry, "seen") == version {
                continue;
            }
            set(vm, entry, "seen", version);
            let value = get(vm, data, "value");
            invoke(
                vm,
                observer,
                "onChanged",
                "(Ljava/lang/Object;)V",
                vec![value],
            )?;
            if get(vm, data, "restart") == JValue::Int(1) {
                break;
            }
        }
        if get(vm, data, "restart") != JValue::Int(1) {
            return Ok(JValue::Null);
        }
    }
    Err(failure(vm, "recursive observable update limit"))
}
fn publish(vm: &mut Vm, a: &[JValue]) -> R {
    let version = match get(vm, a[0], "version") {
        JValue::Int(i) => i.wrapping_add(1),
        _ => 0,
    };
    set(vm, a[0], "version", JValue::Int(version));
    set(vm, a[0], "value", a[1]);
    dispatch(vm, a[0])
}
fn post(vm: &mut Vm, a: &[JValue]) -> R {
    if get(vm, a[0], "queued") != JValue::Int(1) {
        let handler = allocate(vm, "Landroid/os/Handler;")?;
        let task = allocate(vm, TASK)?;
        set(vm, task, "target", a[0]);
        if invoke(vm, handler, "post", "(Ljava/lang/Runnable;)Z", vec![task])?.as_int() == 0 {
            return Err(failure(vm, "post rejected"));
        }
        set(vm, a[0], "queued", JValue::Int(1));
    }
    set(vm, a[0], "pending", a[1]);
    Ok(JValue::Null)
}
fn run(vm: &mut Vm, a: &[JValue]) -> R {
    let data = get(vm, a[0], "target");
    let value = get(vm, data, "pending");
    set(vm, data, "pending", JValue::Null);
    set(vm, data, "queued", JValue::Int(0));
    publish(vm, &[data, value])
}
pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    vm.define_host_class(LINK).map_err(|e| e.to_string())?;
    let task = vm.define_host_class(TASK).map_err(|e| e.to_string())?;
    let runnable = vm
        .ensure_class_by_desc("Ljava/lang/Runnable;")
        .map_err(|e| e.to_string())?;
    let interfaces = &mut vm.classes[task as usize].interfaces;
    if !interfaces.contains(&runnable) {
        interfaces.push(runnable);
    }
    register(vm, TASK, "run", "()V", true, run)?;
    for class in [LIVE, MUTABLE] {
        register(vm, class, "<init>", "()V", true, |vm, a| {
            set(vm, a[0], "version", JValue::Null);
            Ok(JValue::Null)
        })?;
        register(vm, class, "<init>", "(Ljava/lang/Object;)V", true, publish)?;
        register(
            vm,
            class,
            "setValue",
            "(Ljava/lang/Object;)V",
            true,
            publish,
        )?;
        register(vm, class, "postValue", "(Ljava/lang/Object;)V", true, post)?;
    }
    for (name, sig, f) in [
        (
            "observe",
            "(Landroidx/lifecycle/LifecycleOwner;Landroidx/lifecycle/Observer;)V",
            observe as fn(&mut Vm, &[JValue]) -> R,
        ),
        (
            "observeForever",
            "(Landroidx/lifecycle/Observer;)V",
            observe,
        ),
        (
            "removeObserver",
            "(Landroidx/lifecycle/Observer;)V",
            |vm, a| {
                for entry in links(vm, a[0]) {
                    if get(vm, entry, "observer") == a[1] {
                        remove(vm, entry)?;
                    }
                }
                Ok(JValue::Null)
            },
        ),
        (
            "removeObservers",
            "(Landroidx/lifecycle/LifecycleOwner;)V",
            |vm, a| {
                let life = lifecycle_of(vm, a[1])?;
                for entry in links(vm, a[0]) {
                    if get(vm, entry, "life") == life {
                        remove(vm, entry)?;
                    }
                }
                Ok(JValue::Null)
            },
        ),
        ("isInitialized", "()Z", |vm, a| {
            Ok(JValue::Int(i32::from(matches!(
                get(vm, a[0], "version"),
                JValue::Int(_)
            ))))
        }),
        ("getValue", "()Ljava/lang/Object;", |vm, a| {
            Ok(get(vm, a[0], "value"))
        }),
    ] {
        register(vm, LIVE, name, sig, true, f)?;
    }
    for name in ["hasObservers", "hasActiveObservers"] {
        register(vm, LIVE, name, "()Z", true, |vm, a| {
            Ok(JValue::Int(i32::from(!links(vm, a[0]).is_empty())))
        })?;
    }
    Ok(())
}

#[test]
fn initialized_null_coalescing_and_lifecycle_detach() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::install_prompt_styles(&mut vm).unwrap();
    const TEST: &str = "Ldexvm/internal/TestObserver;";
    register(
        &mut vm,
        TEST,
        "onChanged",
        "(Ljava/lang/Object;)V",
        true,
        |vm, a| {
            let n = match get(vm, a[0], "calls") {
                JValue::Int(i) => i,
                _ => 0,
            };
            set(vm, a[0], "calls", JValue::Int(n + 1));
            set(vm, a[0], "last", a[1]);
            Ok(JValue::Null)
        },
    )
    .unwrap();
    let data = allocate(&mut vm, MUTABLE).unwrap();
    let guest = allocate(&mut vm, TEST).unwrap();
    let other = allocate(&mut vm, TEST).unwrap();
    let owner = allocate(&mut vm, "Landroidx/fragment/app/Fragment;").unwrap();
    let initialized = |vm: &mut Vm| invoke(vm, data, "isInitialized", "()Z", vec![]).unwrap();
    assert_eq!(initialized(&mut vm), JValue::Int(0));
    invoke(
        &mut vm,
        data,
        "observe",
        "(Landroidx/lifecycle/LifecycleOwner;Landroidx/lifecycle/Observer;)V",
        vec![owner, guest],
    )
    .unwrap();
    assert!(get(&vm, guest, "calls").is_null_ref());
    invoke(
        &mut vm,
        data,
        "setValue",
        "(Ljava/lang/Object;)V",
        vec![JValue::Null],
    )
    .unwrap();
    assert_eq!(initialized(&mut vm), JValue::Int(1));
    observe(&mut vm, &[data, other]).unwrap();
    assert_eq!(get(&vm, other, "calls"), JValue::Int(1));
    assert!(observe(&mut vm, &[data, guest]).is_err());
    let last = vm.alloc_string("last");
    for value in [JValue::Null, last] {
        invoke(
            &mut vm,
            data,
            "postValue",
            "(Ljava/lang/Object;)V",
            vec![value],
        )
        .unwrap();
    }
    assert!(
        invoke(&mut vm, data, "getValue", "()Ljava/lang/Object;", vec![])
            .unwrap()
            .is_null_ref()
    );
    lifecycle::destroy(&mut vm, owner).unwrap();
    dexvm::vm::browser::pump(&mut vm).unwrap();
    assert_eq!(get(&vm, other, "last"), last);
    assert_eq!(get(&vm, other, "calls"), JValue::Int(2));
    assert_eq!(get(&vm, guest, "calls"), JValue::Int(1));
    observe(&mut vm, &[data, owner, guest]).unwrap();
    assert_eq!(links(&vm, data).len(), 1);
    invoke(
        &mut vm,
        data,
        "removeObserver",
        "(Landroidx/lifecycle/Observer;)V",
        vec![other],
    )
    .unwrap();
    assert!(links(&vm, data).is_empty());
}
