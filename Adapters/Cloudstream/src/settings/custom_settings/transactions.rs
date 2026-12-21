//! Synchronous child-view changes for headless fragment settings.
use super::*;

const MANAGER: &str = "Landroidx/fragment/app/FragmentManager;";
const TX: &str = "Landroidx/fragment/app/FragmentTransaction;";

const CALLBACK: &str = "Landroidx/fragment/app/FragmentManager$FragmentLifecycleCallbacks;";
const CREATED: &str = "(Landroidx/fragment/app/FragmentManager;Landroidx/fragment/app/Fragment;Landroid/view/View;Landroid/os/Bundle;)V";
const DESTROYED: &str =
    "(Landroidx/fragment/app/FragmentManager;Landroidx/fragment/app/Fragment;)V";

fn subscribe(vm: &mut Vm, a: &[JValue]) -> R {
    let mut listeners = list(vm, get(vm, a[0], "fragmentListeners"));
    if listeners.len() >= 64 {
        return Err(failure(vm, "fragment listener capacity exceeded"));
    }
    listeners.push(array(vm, vec![a[1], a[2]])?);
    let entries = array(vm, listeners)?;
    set(vm, a[0], "fragmentListeners", entries);
    Ok(JValue::Null)
}
fn unsubscribe(vm: &mut Vm, a: &[JValue]) -> R {
    let mut listeners = list(vm, get(vm, a[0], "fragmentListeners"));
    if let Some(i) = listeners
        .iter()
        .position(|v| list(vm, *v).first() == Some(&a[1]))
    {
        listeners.remove(i);
        let entries = array(vm, listeners)?;
        set(vm, a[0], "fragmentListeners", entries);
    }
    Ok(JValue::Null)
}
// Snapshot registrations before calling guest code. Only recursive listeners
// on ancestor managers receive child events. Bound malformed parent chains.
fn notify(vm: &mut Vm, fragment: JValue, view: Option<JValue>) -> R {
    let origin = get(vm, fragment, "parentFragmentManager");
    let mut manager = origin;
    let mut seen = Vec::new();
    let mut calls = Vec::new();
    while !manager.is_null_ref() && seen.len() < 64 && !seen.contains(&manager) {
        seen.push(manager);
        for entry in list(vm, get(vm, manager, "fragmentListeners"))
            .into_iter()
            .rev()
        {
            if let [listener, recursive] = list(vm, entry).as_slice() {
                if manager == origin || *recursive == JValue::Int(1) {
                    calls.push((manager, *listener));
                }
            }
        }
        let owner = get(vm, manager, "owner");
        manager = get(vm, owner, "parentFragmentManager");
    }
    for (manager, listener) in calls.into_iter().rev() {
        if let Some(root) = view {
            invoke(
                vm,
                listener,
                "onFragmentViewCreated",
                CREATED,
                vec![manager, fragment, root, JValue::Null],
            )?;
        } else {
            invoke(
                vm,
                listener,
                "onFragmentViewDestroyed",
                DESTROYED,
                vec![manager, fragment],
            )?;
        }
    }
    Ok(JValue::Null)
}
pub(super) fn created(vm: &mut Vm, fragment: JValue, view: JValue) -> R {
    set(vm, fragment, "viewActive", JValue::Int(1));
    notify(vm, fragment, Some(view))
}
fn lifecycle(vm: &mut Vm) -> Result<(), String> {
    vm.define_host_class(CALLBACK).map_err(|e| e.to_string())?;
    for (name, sig) in [
        ("<init>", "()V"),
        ("onFragmentViewCreated", CREATED),
        ("onFragmentViewDestroyed", DESTROYED),
    ] {
        register(vm, CALLBACK, name, sig, true, |_, _| Ok(JValue::Null))?;
    }
    register(
        vm,
        MANAGER,
        "registerFragmentLifecycleCallbacks",
        "(Landroidx/fragment/app/FragmentManager$FragmentLifecycleCallbacks;Z)V",
        true,
        subscribe,
    )?;
    register(
        vm,
        MANAGER,
        "unregisterFragmentLifecycleCallbacks",
        "(Landroidx/fragment/app/FragmentManager$FragmentLifecycleCallbacks;)V",
        true,
        unsubscribe,
    )
}

pub(super) fn attach(vm: &mut Vm, manager: JValue, fragment: JValue, tag: JValue) -> R {
    let mut fragments = list(vm, get(vm, manager, "activeFragments"));
    if !get(vm, fragment, "parentFragmentManager").is_null_ref() || fragments.len() >= 64 {
        return Err(failure(
            vm,
            "fragment already added or manager capacity exceeded",
        ));
    }
    if get(vm, fragment, "detached") == JValue::Int(1) {
        set(vm, fragment, "lifecycle", JValue::Null);
    }
    set(vm, fragment, "detached", JValue::Int(0));
    fragments.push(fragment);
    let values = array(vm, fragments)?;
    set(vm, manager, "activeFragments", values);
    set(vm, fragment, "parentFragmentManager", manager);
    set(vm, fragment, "fragmentTag", tag);
    Ok(JValue::Null)
}

pub(super) fn detach(vm: &mut Vm, fragment: JValue) -> R {
    let manager = get(vm, fragment, "parentFragmentManager");
    if manager.is_null_ref() {
        return Ok(JValue::Null);
    }
    if get(vm, fragment, "viewActive") == JValue::Int(1) {
        set(vm, fragment, "viewActive", JValue::Int(0));
        notify(vm, fragment, None)?;
    }
    let fragments = list(vm, get(vm, manager, "activeFragments"))
        .into_iter()
        .filter(|value| *value != fragment)
        .collect();
    let values = array(vm, fragments)?;
    set(vm, manager, "activeFragments", values);
    let id = get(vm, fragment, "fragmentId");
    let key = format!("fragment:{}", id.as_int());
    if get(vm, manager, &key) == fragment {
        set(vm, manager, &key, JValue::Null);
    }
    lifecycle::destroy_view(vm, fragment)?;
    lifecycle::destroy(vm, fragment)?;
    set(vm, fragment, "detached", JValue::Int(1));
    let models = get(vm, fragment, "modelStore");
    if !models.is_null_ref() {
        set(vm, fragment, "modelStore", JValue::Null);
        invoke(vm, models, "clear", "()V", vec![])?;
    }
    set(vm, fragment, "parentFragmentManager", JValue::Null);
    Ok(JValue::Null)
}

fn find_tag(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].is_null_ref() {
        return Ok(JValue::Null);
    }
    let requested = text(vm, a[1]);
    Ok(list(vm, get(vm, a[0], "activeFragments"))
        .into_iter()
        .rev()
        .find(|fragment| {
            let tag = get(vm, *fragment, "fragmentTag");
            !tag.is_null_ref() && text(vm, tag) == requested
        })
        .unwrap_or(JValue::Null))
}

fn enqueue(vm: &mut Vm, a: &[JValue], replace: bool) -> R {
    let tx = a[0];
    let mut ops = list(vm, get(vm, tx, "pending"));
    if ops.len() >= 64 || get(vm, tx, "committed") == JValue::Int(1) {
        return Err(failure(vm, "invalid fragment transaction"));
    }
    let op = array(
        vm,
        vec![
            a[1],
            a[2],
            JValue::Int(i32::from(replace)),
            a.get(3).copied().unwrap_or(JValue::Null),
        ],
    )?;
    ops.push(op);
    let pending = array(vm, ops)?;
    set(vm, tx, "pending", pending);
    Ok(tx)
}

fn commit(vm: &mut Vm, a: &[JValue]) -> R {
    let tx = a[0];
    if get(vm, tx, "committed") == JValue::Int(1) {
        return Err(failure(vm, "transaction already committed"));
    }
    set(vm, tx, "committed", JValue::Int(1));
    let manager = get(vm, tx, "manager");
    let owner = get(vm, manager, "owner");
    let root = get(vm, owner, "fragmentView");
    for op in list(vm, get(vm, tx, "pending")) {
        let values = list(vm, op);
        let [id, fragment, replace, tag] = values.as_slice() else {
            return Err(failure(vm, "invalid fragment operation"));
        };
        if id.is_null_ref() {
            let class = vm
                .object_class(*fragment)
                .ok_or_else(|| failure(vm, "missing fragment"))?;
            let dialog = vm
                .ensure_class_by_desc("Landroidx/fragment/app/DialogFragment;")
                .map_err(NatErr::Fatal)?;
            if vm.is_assignable(class, dialog).map_err(NatErr::Fatal)? {
                invoke(
                    vm,
                    *fragment,
                    "show",
                    "(Landroidx/fragment/app/FragmentManager;Ljava/lang/String;)V",
                    vec![manager, *tag],
                )?;
            } else {
                attach(vm, manager, *fragment, *tag)?;
            }
            continue;
        }
        let container = widgets::find(vm, &[root, *id])?;
        if container.is_null_ref() {
            return Err(failure(vm, "missing fragment container"));
        }
        let inflater = new(vm, "Landroid/view/LayoutInflater;")?;
        let view=invoke(vm,*fragment,"onCreateView","(Landroid/view/LayoutInflater;Landroid/view/ViewGroup;Landroid/os/Bundle;)Landroid/view/View;",vec![inflater,container,JValue::Null])?;
        if view.is_null_ref() {
            return Err(failure(vm, "fragment did not create a view"));
        }
        if *replace == JValue::Int(1) {
            let previous = get(vm, manager, &format!("fragment:{}", id.as_int()));
            detach(vm, previous)?;
            set(vm, container, "children", JValue::Null);
        }
        add(vm, container, view)?;
        set(vm, *fragment, "fragmentView", view);
        attach(vm, manager, *fragment, *tag)?;
        set(vm, *fragment, "fragmentId", *id);
        set(vm, manager, &format!("fragment:{}", id.as_int()), *fragment);
        invoke(
            vm,
            *fragment,
            "onViewCreated",
            "(Landroid/view/View;Landroid/os/Bundle;)V",
            vec![view, JValue::Null],
        )?;
        created(vm, *fragment, view)?;
    }
    Ok(JValue::Int(-1))
}

fn is_destroyed(vm: &mut Vm, args: &[JValue]) -> R {
    let owner = get(vm, args[0], "owner");
    if let JValue::Obj(id) = owner {
        if let Some(Native::Activity { finished, .. }) = &vm.arena.objects[id as usize].native {
            return Ok(JValue::Int(i32::from(*finished)));
        }
    }
    let finished = get(vm, owner, "finished") == JValue::Int(1);
    let detached = get(vm, owner, "detached") == JValue::Int(1);
    Ok(JValue::Int(i32::from(finished || detached)))
}

pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    lifecycle::install(vm)?;
    lifecycle(vm)?;
    register(
        vm,
        MANAGER,
        "getFragments",
        "()Ljava/util/List;",
        true,
        |vm, a| {
            let active = list(vm, get(vm, a[0], "activeFragments"));
            array(vm, active)
        },
    )?;
    // Only non-back-stack transactions are supported; active fragments aren't entries.
    register(vm, MANAGER, "getBackStackEntryCount", "()I", true, |_, _| {
        Ok(JValue::Int(0))
    })?;
    register(vm, MANAGER, "isDestroyed", "()Z", true, is_destroyed)?;
    register(
        vm,
        MANAGER,
        "findFragmentByTag",
        "(Ljava/lang/String;)Landroidx/fragment/app/Fragment;",
        true,
        find_tag,
    )?;
    let fragment = "Landroidx/fragment/app/Fragment;";
    register(
        vm,
        fragment,
        "setArguments",
        "(Landroid/os/Bundle;)V",
        true,
        |vm, a| {
            set(vm, a[0], "arguments", a[1]);
            Ok(JValue::Null)
        },
    )?;
    register(
        vm,
        fragment,
        "getArguments",
        "()Landroid/os/Bundle;",
        true,
        |vm, a| Ok(get(vm, a[0], "arguments")),
    )?;
    register(
        vm,
        fragment,
        "requireArguments",
        "()Landroid/os/Bundle;",
        true,
        |vm, a| {
            let bundle = get(vm, a[0], "arguments");
            if bundle.is_null_ref() {
                return Err(NatErr::Throw(vm.throwable_of(
                    "Ljava/lang/IllegalStateException;",
                    "fragment has no arguments",
                )));
            }
            Ok(bundle)
        },
    )?;
    register(
        vm,
        "Landroidx/fragment/app/Fragment;",
        "getTag",
        "()Ljava/lang/String;",
        true,
        |vm, a| Ok(get(vm, a[0], "fragmentTag")),
    )?;
    register(
        vm,
        "Landroidx/fragment/app/Fragment;",
        "isAdded",
        "()Z",
        true,
        |vm, a| {
            Ok(JValue::Int(i32::from(
                !get(vm, a[0], "parentFragmentManager").is_null_ref(),
            )))
        },
    )?;

    register(
        vm,
        MANAGER,
        "beginTransaction",
        "()Landroidx/fragment/app/FragmentTransaction;",
        true,
        |vm, a| {
            let tx = allocate(vm, TX)?;
            set(vm, tx, "manager", a[0]);
            Ok(tx)
        },
    )?;
    register(
        vm,
        MANAGER,
        "findFragmentById",
        "(I)Landroidx/fragment/app/Fragment;",
        true,
        |vm, a| Ok(get(vm, a[0], &format!("fragment:{}", a[1].as_int()))),
    )?;
    register(vm, TX, "add", "(Landroidx/fragment/app/Fragment;Ljava/lang/String;)Landroidx/fragment/app/FragmentTransaction;",
        true, |vm, a| enqueue(vm, &[a[0], JValue::Null, a[1], a[2]], false))?;
    for sig in ["(ILandroidx/fragment/app/Fragment;)Landroidx/fragment/app/FragmentTransaction;",
        "(ILandroidx/fragment/app/Fragment;Ljava/lang/String;)Landroidx/fragment/app/FragmentTransaction;"] {
        register(vm,TX,"add",sig,true,|vm,a|enqueue(vm,a,false))?;
        register(vm,TX,"replace",sig,true,|vm,a|enqueue(vm,a,true))?;
    }
    for method in ["commit", "commitAllowingStateLoss"] {
        register(vm, TX, method, "()I", true, commit)?;
    }
    for method in ["commitNow", "commitNowAllowingStateLoss"] {
        register(vm, TX, method, "()V", true, |vm, a| {
            commit(vm, a)?;
            Ok(JValue::Null)
        })?;
    }
    Ok(())
}

#[test]
fn nested_fragment_callbacks_follow_registration_and_removal() {
    let mut runtime = crate::Runtime::prepare(
        include_bytes!("../../../../../Tests/Fixtures/custom-settings.cs3"),
        crate::bundled_sdk::BUNDLED_SDK,
    )
    .unwrap();
    let vm = runtime.context.vm();
    super::install(vm).unwrap();
    register(
        vm,
        CALLBACK,
        "onFragmentViewCreated",
        CREATED,
        true,
        |vm, a| {
            set(vm, a[0], "seen", a[3]);
            Ok(JValue::Null)
        },
    )
    .unwrap();
    register(
        vm,
        CALLBACK,
        "onFragmentViewDestroyed",
        DESTROYED,
        true,
        |vm, a| {
            set(vm, a[0], "destroyed", a[2]);
            Ok(JValue::Null)
        },
    )
    .unwrap();
    let outer = new(vm, MANAGER).unwrap();
    let inner = new(vm, MANAGER).unwrap();
    let parent = new(vm, "Landroidx/fragment/app/Fragment;").unwrap();
    let child = new(vm, "Landroidx/fragment/app/Fragment;").unwrap();
    let listener = new(vm, CALLBACK).unwrap();
    let view = new(vm, "Landroid/view/View;").unwrap();
    attach(vm, outer, parent, JValue::Null).unwrap();
    set(vm, inner, "owner", parent);
    attach(vm, inner, child, JValue::Null).unwrap();
    let snapshot = invoke(vm, inner, "getFragments", "()Ljava/util/List;", vec![]).unwrap();
    assert_eq!(list(vm, snapshot), vec![child]);
    subscribe(vm, &[outer, listener, JValue::Int(0)]).unwrap();
    created(vm, child, view).unwrap();
    assert!(get(vm, listener, "seen").is_null_ref());
    unsubscribe(vm, &[outer, listener]).unwrap();
    subscribe(vm, &[outer, listener, JValue::Int(1)]).unwrap();
    created(vm, child, view).unwrap();
    assert_eq!(get(vm, listener, "seen"), view);
    detach(vm, child).unwrap();
    assert_eq!(get(vm, listener, "destroyed"), child);
    let current = invoke(vm, inner, "getFragments", "()Ljava/util/List;", vec![]).unwrap();
    assert!(list(vm, current).is_empty());
    assert_eq!(list(vm, snapshot), vec![child]);
    unsubscribe(vm, &[outer, listener]).unwrap();
    assert!(list(vm, get(vm, outer, "fragmentListeners")).is_empty());
}
