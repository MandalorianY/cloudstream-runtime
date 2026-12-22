//! Synchronous child-view changes for headless fragment settings.
use super::*;

mod attachment;
mod backstack;
use JValue::{Int, Null};
pub(super) fn resume(vm: &mut Vm, fragment: JValue) -> R {
    backstack::resume(vm, fragment)
}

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
fn notify(vm: &mut Vm, fragment: JValue, view: Option<JValue>, resumed: bool) -> R {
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
        if resumed {
            invoke(
                vm,
                listener,
                "onFragmentResumed",
                DESTROYED,
                vec![manager, fragment],
            )?;
        } else if let Some(root) = view {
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
    notify(vm, fragment, Some(view), false)
}
fn lifecycle(vm: &mut Vm) -> Result<(), String> {
    vm.define_host_class(CALLBACK).map_err(|e| e.to_string())?;
    for (name, sig) in [
        ("<init>", "()V"),
        ("onFragmentViewCreated", CREATED),
        ("onFragmentResumed", DESTROYED),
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
    let suspended = get(vm, fragment, "suspendedBy");
    if (!suspended.is_null_ref() && suspended != manager)
        || !get(vm, fragment, "parentFragmentManager").is_null_ref()
        || fragments.len() >= 64
    {
        return Err(failure(
            vm,
            "fragment already added or manager capacity exceeded",
        ));
    }
    let context = attachment::host(vm, manager, fragment)?;
    if get(vm, fragment, "detached") == JValue::Int(1) {
        set(vm, fragment, "lifecycle", JValue::Null);
    }
    set(vm, fragment, "detached", JValue::Int(0));
    fragments.push(fragment);
    let values = array(vm, fragments)?;
    set(vm, manager, "activeFragments", values);
    set(vm, fragment, "parentFragmentManager", manager);
    set(vm, fragment, "fragmentTag", tag);
    if get(vm, fragment, "suspendedBy") == manager {
        set(vm, fragment, "suspendedBy", Null);
        return Ok(Null);
    }
    if let Err(error) = attachment::dispatch(vm, fragment, context) {
        let _ = detach(vm, fragment);
        set(vm, fragment, "fragmentTag", JValue::Null);
        return Err(error);
    }
    Ok(JValue::Null)
}

pub(super) fn detach(vm: &mut Vm, fragment: JValue) -> R {
    let manager = get(vm, fragment, "parentFragmentManager");
    if manager.is_null_ref() {
        return Ok(JValue::Null);
    }
    backstack::stop(vm, fragment)?;
    if get(vm, fragment, "viewActive") == JValue::Int(1) {
        set(vm, fragment, "viewActive", JValue::Int(0));
        notify(vm, fragment, None, false)?;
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
    if get(vm, fragment, "suspendedBy") == manager {
        set(vm, fragment, "parentFragmentManager", Null);
        return Ok(Null);
    }
    lifecycle::destroy(vm, fragment)?;
    set(vm, fragment, "detached", JValue::Int(1));
    let models = get(vm, fragment, "modelStore");
    if !models.is_null_ref() {
        set(vm, fragment, "modelStore", JValue::Null);
        invoke(vm, models, "clear", "()V", vec![])?;
    }
    set(vm, fragment, "parentFragmentManager", JValue::Null);
    set(vm, fragment, "attachedContext", JValue::Null);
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

#[derive(Clone, Copy)]
enum Change {
    Add,
    Replace,
    Remove,
    Detach,
    Attach,
}

fn enqueue(vm: &mut Vm, a: &[JValue], change: Change) -> R {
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
            JValue::Int(change as i32),
            a.get(3).copied().unwrap_or(JValue::Null),
            get(vm, tx, "animations"),
        ],
    )?;
    ops.push(op);
    let pending = array(vm, ops)?;
    set(vm, tx, "pending", pending);
    Ok(tx)
}

fn remove_fragment(vm: &mut Vm, manager: JValue, fragment: JValue) -> R {
    let current = get(vm, fragment, "parentFragmentManager");
    if current.is_null_ref() {
        return Ok(JValue::Null);
    }
    if current != manager {
        return Err(failure(vm, "fragment belongs to another manager"));
    }
    if !get(vm, fragment, "dialogInstance").is_null_ref() {
        return invoke(vm, fragment, "dismiss", "()V", vec![]);
    }
    let view = get(vm, fragment, "fragmentView");
    let parent = get(vm, view, "viewParent");
    if !parent.is_null_ref() {
        let children = list(vm, get(vm, parent, "children"));
        if let Some(index) = children.iter().position(|v| *v == view) {
            widgets::remove_children(vm, &[parent, JValue::Int(index as i32), JValue::Int(1)])?;
            set(vm, view, "viewParent", JValue::Null);
        }
    }
    detach(vm, fragment)?;
    set(vm, fragment, "fragmentView", JValue::Null);
    Ok(JValue::Null)
}

fn animation(vm: &mut Vm, fragment: JValue, transition: JValue, enter: bool, res: JValue) -> R {
    if transition.as_int() != 0 || res.as_int() != 0 {
        let effect = invoke(
            vm,
            fragment,
            "onCreateAnimation",
            "(IZI)Landroid/view/animation/Animation;",
            vec![
                Int(transition.as_int()),
                Int(enter.into()),
                Int(res.as_int()),
            ],
        )?;
        set(vm, fragment, "fragmentAnimation", effect);
    }
    Ok(Null)
}

fn execute(vm: &mut Vm, tx: JValue, pop: bool) -> R {
    let manager = get(vm, tx, "manager");
    if get(vm, manager, "executing") == Int(1) {
        return Err(failure(vm, "recursive fragment execution"));
    }
    set(vm, manager, "executing", Int(1));
    let result = apply(vm, tx, pop);
    set(vm, manager, "executing", Int(0));
    result
}

fn apply(vm: &mut Vm, tx: JValue, pop: bool) -> R {
    let manager = get(vm, tx, "manager");
    let owner = get(vm, manager, "owner");
    let root = get(vm, owner, "fragmentView");
    let keep = !pop && get(vm, tx, "keep") == Int(1);
    let mut inverse = vec![];
    let transition = get(vm, tx, "transition");
    let transition = if pop {
        match transition {
            Int(4097) => Int(8194),
            Int(8194) => Int(4097),
            other => other,
        }
    } else {
        transition
    };
    let mut pending = list(vm, get(vm, tx, if pop { "inverse" } else { "pending" }))
        .into_iter()
        .peekable();
    while let Some(op) = pending.next() {
        let values = list(vm, op);
        let [original_id, fragment, change, original_tag, animations] = values.as_slice() else {
            return Err(failure(vm, "invalid fragment operation"));
        };
        let reattach = *change == Int(Change::Attach as i32);
        let detaching = *change == Int(Change::Detach as i32);
        if detaching
            && get(vm, tx, "reorder") == Int(1)
            && pending.peek().is_some_and(|next| {
                let next = list(vm, *next);
                next.get(1) == Some(fragment) && next.get(2) == Some(&Int(Change::Attach as i32))
            })
        {
            pending.next();
            continue;
        }
        if reattach && get(vm, *fragment, "suspendedBy") != manager {
            continue;
        }
        let id = if reattach {
            &get(vm, *fragment, "fragmentId")
        } else {
            original_id
        };
        let tag = if reattach {
            &get(vm, *fragment, "fragmentTag")
        } else {
            original_tag
        };
        let resources = list(vm, *animations);
        let resource = |enter: bool| {
            resources
                .get(2 * usize::from(pop) + usize::from(!enter))
                .copied()
                .unwrap_or(Int(0))
        };
        let removing = *change == Int(Change::Remove as i32) || detaching;
        let replacing = *change == Int(Change::Replace as i32);
        let previous = if removing {
            *fragment
        } else if replacing {
            get(vm, manager, &format!("fragment:{}", id.as_int()))
        } else {
            Null
        };
        if replacing && previous == *fragment {
            continue;
        }
        if !previous.is_null_ref() && get(vm, previous, "parentFragmentManager") == manager {
            if keep {
                inverse.push(array(
                    vm,
                    vec![
                        get(vm, previous, "fragmentId"),
                        previous,
                        Int(Change::Attach as i32),
                        get(vm, previous, "fragmentTag"),
                        *animations,
                    ],
                )?);
                let ops = array(vm, inverse.clone())?;
                set(vm, tx, "inverse", ops);
            }
            animation(vm, previous, transition, false, resource(false))?;
            if removing && (keep || detaching) {
                set(vm, previous, "suspendedBy", manager);
            }
            if removing {
                remove_fragment(vm, manager, previous)?;
            }
        } else if removing && !get(vm, *fragment, "parentFragmentManager").is_null_ref() {
            return Err(failure(vm, "fragment belongs to another manager"));
        }
        if removing {
            continue;
        }
        if keep {
            let undo = if reattach {
                Change::Detach
            } else {
                Change::Remove
            };
            inverse.push(array(
                vm,
                vec![*id, *fragment, Int(undo as i32), *tag, *animations],
            )?);
            let ops = array(vm, inverse.clone())?;
            set(vm, tx, "inverse", ops);
        }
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
                let result = (|| {
                    if !reattach {
                        invoke(
                            vm,
                            *fragment,
                            "onCreate",
                            "(Landroid/os/Bundle;)V",
                            vec![Null],
                        )?;
                    }
                    resume(vm, *fragment)
                })();
                if let Err(error) = result {
                    let _ = remove_fragment(vm, manager, *fragment);
                    return Err(error);
                }
            }
            animation(vm, *fragment, transition, true, resource(true))?;
            continue;
        }
        let container = widgets::find(vm, &[root, *id])?;
        if container.is_null_ref() {
            return Err(failure(vm, "missing fragment container"));
        }
        let inflater = new(vm, "Landroid/view/LayoutInflater;")?;
        attach(vm, manager, *fragment, *tag)?;
        let result = (|| {
            if !reattach {
                invoke(
                    vm,
                    *fragment,
                    "onCreate",
                    "(Landroid/os/Bundle;)V",
                    vec![Null],
                )?;
            }
            let view = invoke(
                vm,
                *fragment,
                "onCreateView",
                "(Landroid/view/LayoutInflater;Landroid/view/ViewGroup;Landroid/os/Bundle;)Landroid/view/View;",
                vec![inflater, container, JValue::Null],
            )?;
            if view.is_null_ref() {
                return Err(failure(vm, "fragment did not create a view"));
            }
            if replacing && !previous.is_null_ref() {
                if keep {
                    set(vm, previous, "suspendedBy", manager);
                }
                remove_fragment(vm, manager, previous)?;
            }
            add(vm, container, view)?;
            set(vm, *fragment, "fragmentView", view);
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
            animation(vm, *fragment, transition, true, resource(true))?;
            resume(vm, *fragment)
        })();
        if let Err(error) = result {
            // Preserve the guest exception and remove any partial registration,
            // container child and ID created before the failing callback.
            let _ = remove_fragment(vm, manager, *fragment);
            return Err(error);
        }
    }
    if keep {
        inverse.reverse();
        let ops = array(vm, inverse)?;
        set(vm, tx, "inverse", ops);
    }
    Ok(Null)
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
    attachment::install(vm)?;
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
    backstack::install(vm)?;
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
    register(
        vm,
        TX,
        "remove",
        "(Landroidx/fragment/app/Fragment;)Landroidx/fragment/app/FragmentTransaction;",
        true,
        |vm, a| enqueue(vm, &[a[0], JValue::Null, a[1]], Change::Remove),
    )?;
    register(vm, TX, "add", "(Landroidx/fragment/app/Fragment;Ljava/lang/String;)Landroidx/fragment/app/FragmentTransaction;",
        true, |vm, a| enqueue(vm, &[a[0], JValue::Null, a[1], a[2]], Change::Add))?;
    for sig in ["(ILandroidx/fragment/app/Fragment;)Landroidx/fragment/app/FragmentTransaction;",
        "(ILandroidx/fragment/app/Fragment;Ljava/lang/String;)Landroidx/fragment/app/FragmentTransaction;"] {
        register(vm,TX,"add",sig,true,|vm,a|enqueue(vm,a,Change::Add))?;
        register(vm,TX,"replace",sig,true,|vm,a|enqueue(vm,a,Change::Replace))?;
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

#[cfg(test)]
mod attachment_tests;
