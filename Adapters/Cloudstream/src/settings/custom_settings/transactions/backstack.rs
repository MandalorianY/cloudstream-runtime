//! Bounded synchronous AndroidX transactions. Store inverse operations in guest
//! lists so fragments, tags and animation resources remain reachable across GC.
use super::*;
use JValue::{Int, Null};
const FRAGMENT: &str = "Landroidx/fragment/app/Fragment;";
const FACTORY: &str = "Landroidx/fragment/app/FragmentFactory;";
const DIALOG: &str = "Landroidx/fragment/app/DialogFragment;";

pub(super) fn resume(vm: &mut Vm, fragment: JValue) -> R {
    invoke(vm, fragment, "onStart", "()V", vec![])?;
    if get(vm, fragment, "parentFragmentManager").is_null_ref() {
        return Ok(Null);
    }
    set(vm, fragment, "resumed", Int(1));
    let child = get(vm, fragment, "fragmentManager");
    set(vm, child, "saved", Int(0));
    invoke(vm, fragment, "onResume", "()V", vec![])?;
    if get(vm, fragment, "resumed") == Int(1) {
        notify(vm, fragment, None, true)?;
    }
    Ok(Null)
}
pub(super) fn stop(vm: &mut Vm, fragment: JValue) -> R {
    if get(vm, fragment, "resumed") == Int(1) {
        set(vm, fragment, "resumed", Int(0));
        invoke(vm, fragment, "onPause", "()V", vec![])?;
        invoke(vm, fragment, "onStop", "()V", vec![])?;
    }
    Ok(Null)
}
fn saved(vm: &Vm, manager: JValue) -> bool {
    get(vm, manager, "saved") == Int(1)
}
fn option(vm: &mut Vm, a: &[JValue], key: &str) -> R {
    if get(vm, a[0], "committed") == Int(1) {
        return Err(failure(vm, "transaction already committed"));
    }
    set(vm, a[0], key, a[1]);
    Ok(a[0])
}
fn factory(vm: &mut Vm, a: &[JValue]) -> R {
    let current = get(vm, a[0], "factory");
    if !current.is_null_ref() {
        return Ok(current);
    }
    let obj = allocate(vm, FACTORY)?;
    set(vm, a[0], "factory", obj);
    Ok(obj)
}
fn instantiate(vm: &mut Vm, a: &[JValue]) -> R {
    let descriptor = format!("L{};", text(vm, a[2]).replace('.', "/"));
    let class = vm
        .ensure_class_by_desc(&descriptor)
        .map_err(NatErr::Fatal)?;
    let base = vm.ensure_class_by_desc(FRAGMENT).map_err(NatErr::Fatal)?;
    if !vm.is_assignable(class, base).map_err(NatErr::Fatal)? {
        return Err(failure(vm, "not a fragment"));
    }
    let fragment = JValue::Obj(vm.alloc_instance(class).map_err(NatErr::Fatal)?);
    invoke(vm, fragment, "<init>", "()V", vec![])?;
    Ok(fragment)
}

fn pop(vm: &mut Vm, a: &[JValue]) -> R {
    let manager = a[0];
    if saved(vm, manager) {
        return Err(failure(vm, "fragment state already saved"));
    }
    let mut stack = list(vm, get(vm, manager, "stack"));
    let name = a.get(1).copied().unwrap_or(Null);
    let inclusive = a.get(2).is_some_and(|v| v.as_int() & 1 != 0);
    let index = if name.is_null_ref() {
        if inclusive {
            0
        } else {
            stack.len().saturating_sub(1)
        }
    } else {
        let target = text(vm, name);
        let matches = |tx: &JValue| {
            let v = get(vm, *tx, "name");
            !v.is_null_ref() && text(vm, v) == target
        };
        let Some(mut i) = stack.iter().rposition(matches) else {
            return Ok(Int(0));
        };
        if inclusive {
            while i > 0 && matches(&stack[i - 1]) {
                i -= 1;
            }
            i
        } else {
            i + 1
        }
    };
    let changed = index < stack.len();
    while stack.len() > index {
        let tx = stack
            .pop()
            .ok_or_else(|| failure(vm, "invalid back stack"))?;
        execute(vm, tx, true)?;
        let entries = array(vm, stack.clone())?;
        set(vm, manager, "stack", entries);
    }
    Ok(Int(changed.into()))
}
pub(super) fn commit(vm: &mut Vm, a: &[JValue], now: bool, allow_loss: bool) -> R {
    let tx = a[0];
    let manager = get(vm, tx, "manager");
    let keep = get(vm, tx, "keep") == Int(1);
    if get(vm, tx, "committed") == Int(1) || (keep && now) || (!allow_loss && saved(vm, manager)) {
        return Err(failure(vm, "invalid fragment transaction state"));
    }
    let mut stack = list(vm, get(vm, manager, "stack"));
    if keep && stack.len() >= 64 {
        return Err(failure(vm, "fragment back stack capacity exceeded"));
    }
    set(vm, tx, "committed", Int(1));
    execute(vm, tx, false)?;
    if keep {
        stack.push(tx);
        let entries = array(vm, stack)?;
        set(vm, manager, "stack", entries);
        let id = get(vm, manager, "nextId").as_int();
        set(vm, manager, "nextId", Int(id.saturating_add(1)));
        return Ok(Int(id));
    }
    Ok(if now { Null } else { Int(-1) })
}

pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    vm.define_host_class(FACTORY).map_err(|e| e.to_string())?;
    register_methods(
        vm,
        FACTORY,
        true,
        &[
            ("<init>", "()V", |_, _| Ok(Null)),
            (
                "instantiate",
                "(Ljava/lang/ClassLoader;Ljava/lang/String;)Landroidx/fragment/app/Fragment;",
                instantiate,
            ),
        ],
    )?;
    register_methods(
        vm,
        MANAGER,
        true,
        &[
            (
                "getFragmentFactory",
                "()Landroidx/fragment/app/FragmentFactory;",
                factory,
            ),
            (
                "setFragmentFactory",
                "(Landroidx/fragment/app/FragmentFactory;)V",
                |vm, a| {
                    set(vm, a[0], "factory", a[1]);
                    Ok(Null)
                },
            ),
            ("isStateSaved", "()Z", |vm, a| {
                Ok(Int(saved(vm, a[0]).into()))
            }),
            ("getBackStackEntryCount", "()I", |vm, a| {
                Ok(Int(list(vm, get(vm, a[0], "stack")).len() as i32))
            }),
            ("popBackStack", "()V", |vm, a| pop(vm, a).map(|_| Null)),
            ("popBackStack", "(Ljava/lang/String;I)V", |vm, a| {
                pop(vm, a).map(|_| Null)
            }),
            ("popBackStackImmediate", "(Ljava/lang/String;I)Z", pop),
            ("popBackStackImmediate", "()Z", pop),
        ],
    )?;
    register_methods(
        vm,
        TX,
        true,
        &[
            (
                "addToBackStack",
                "(Ljava/lang/String;)Landroidx/fragment/app/FragmentTransaction;",
                |vm, a| {
                    option(vm, a, "name")?;
                    set(vm, a[0], "keep", Int(1));
                    Ok(a[0])
                },
            ),
            (
                "setReorderingAllowed",
                "(Z)Landroidx/fragment/app/FragmentTransaction;",
                |vm, a| option(vm, a, "reorder"),
            ),
            (
                "setCustomAnimations",
                "(IIII)Landroidx/fragment/app/FragmentTransaction;",
                |vm, a| {
                    let anim = array(vm, a[1..].to_vec())?;
                    option(vm, &[a[0], anim], "animations")
                },
            ),
            (
                "setTransition",
                "(I)Landroidx/fragment/app/FragmentTransaction;",
                |vm, a| option(vm, a, "transition"),
            ),
            (
                "attach",
                "(Landroidx/fragment/app/Fragment;)Landroidx/fragment/app/FragmentTransaction;",
                |vm, a| enqueue(vm, &[a[0], Null, a[1]], Change::Attach),
            ),
            (
                "detach",
                "(Landroidx/fragment/app/Fragment;)Landroidx/fragment/app/FragmentTransaction;",
                |vm, a| enqueue(vm, &[a[0], Null, a[1]], Change::Detach),
            ),
            ("commit", "()I", |vm, a| commit(vm, a, false, false)),
            ("commitNow", "()V", |vm, a| commit(vm, a, true, false)),
            ("commitAllowingStateLoss", "()I", |vm, a| {
                commit(vm, a, false, true)
            }),
            ("commitNowAllowingStateLoss", "()V", |vm, a| {
                commit(vm, a, true, true)
            }),
        ],
    )?;
    register_methods(
        vm,
        DIALOG,
        true,
        &[
            ("setShowsDialog", "(Z)V", |vm, a| {
                set(vm, a[0], "showsDialog", a[1]);
                Ok(Null)
            }),
            ("getShowsDialog", "()Z", |vm, a| {
                Ok(Int((get(vm, a[0], "showsDialog") != Int(0)).into()))
            }),
        ],
    )?;
    register_methods(
        vm,
        FRAGMENT,
        true,
        &[
            ("onResume", "()V", |vm, a| {
                let child = get(vm, a[0], "fragmentManager");
                set(vm, child, "saved", Int(0));
                set(vm, a[0], "resumed", Int(1));
                Ok(Null)
            }),
            ("onPause", "()V", |vm, a| {
                set(vm, a[0], "resumed", Int(0));
                Ok(Null)
            }),
            ("onStop", "()V", |vm, a| {
                let child = get(vm, a[0], "fragmentManager");
                set(vm, child, "saved", Int(1));
                set(vm, a[0], "resumed", Int(0));
                Ok(Null)
            }),
            ("onSaveInstanceState", "(Landroid/os/Bundle;)V", |vm, a| {
                let child = get(vm, a[0], "fragmentManager");
                set(vm, child, "saved", Int(1));
                set(vm, a[0], "savedInstanceState", a[1]);
                Ok(Null)
            }),
            ("isResumed", "()Z", |vm, a| {
                Ok(Int((get(vm, a[0], "resumed") == Int(1)).into()))
            }),
            (
                "onCreateAnimation",
                "(IZI)Landroid/view/animation/Animation;",
                |_, _| Ok(Null),
            ),
        ],
    )
}
