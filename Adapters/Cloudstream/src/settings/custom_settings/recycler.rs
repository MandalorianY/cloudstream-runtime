//! Headless row binding shared by browsing prompts and the settings tree.
use super::*;

const VIEW: &str = "Landroidx/recyclerview/widget/RecyclerView;";
const HOLDER: &str = "Landroidx/recyclerview/widget/RecyclerView$ViewHolder;";
const ADAPTER: &str = "Landroidx/recyclerview/widget/RecyclerView$Adapter;";
const MANAGER: &str = "Landroidx/recyclerview/widget/RecyclerView$LayoutManager;";
const LINEAR: &str = "Landroidx/recyclerview/widget/LinearLayoutManager;";
const CREATE: &str =
    "(Landroid/view/ViewGroup;I)Landroidx/recyclerview/widget/RecyclerView$ViewHolder;";
const BIND: &str = "(Landroidx/recyclerview/widget/RecyclerView$ViewHolder;I)V";

fn init(vm: &mut Vm, a: &[JValue]) -> R {
    if installed_activity(vm).is_some() {
        retain(vm, a[0])?;
    }
    set(vm, a[0], "context", a[1]);
    string(vm, a[0], "kind", "group");
    Ok(JValue::Null)
}

fn holder(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].is_null_ref() {
        return Err(failure(vm, "null holder item"));
    }
    set(vm, a[0], "item", a[1]);
    set(vm, a[0], "position", JValue::Int(-1));
    vm.instance_field_set(a[0].as_obj(), "itemView", a[1]);
    Ok(JValue::Null)
}

fn detach(vm: &mut Vm, h: JValue) {
    set(vm, h, "position", JValue::Int(-1));
    let item = get(vm, h, "item");
    set(vm, item, "viewParent", JValue::Null);
}

fn adapter(vm: &mut Vm, a: &[JValue]) -> R {
    let (view, next) = (a[0], a[1]);
    let old = get(vm, view, "adapter");
    if get(vm, view, "binding") == JValue::Int(1) {
        return Err(failure(vm, "adapter replacement during bind"));
    }
    if !old.is_null_ref() {
        let mut views = list(vm, get(vm, old, "recyclers"));
        views.retain(|v| *v != view);
        let remaining = array(vm, views)?;
        set(vm, old, "recyclers", remaining);
    }
    for h in list(vm, get(vm, view, "holders")) {
        detach(vm, h);
    }
    for field in ["holders", "children"] {
        set(vm, view, field, JValue::Null);
    }
    set(vm, view, "anchor", JValue::Int(0));
    set(vm, view, "adapter", next);
    if next.is_null_ref() {
        return Ok(JValue::Null);
    }
    let mut views = list(vm, get(vm, next, "recyclers"));
    views.push(view);
    let attached = array(vm, views)?;
    set(vm, next, "recyclers", attached);
    bind(vm, view, next)
}

fn changed(vm: &mut Vm, a: &[JValue]) -> R {
    for view in list(vm, get(vm, a[0], "recyclers")) {
        if get(vm, view, "adapter") == a[0] {
            bind(vm, view, a[0])?;
        }
    }
    Ok(JValue::Null)
}

fn bind(vm: &mut Vm, view: JValue, adapter: JValue) -> R {
    if get(vm, view, "binding") == JValue::Int(1) {
        return Err(failure(vm, "recursive row notification"));
    }
    set(vm, view, "binding", JValue::Int(1));
    let result = rows(vm, view, adapter);
    set(vm, view, "pendingHolders", JValue::Null);
    set(vm, view, "binding", JValue::Int(0));
    result
}

fn rows(vm: &mut Vm, view: JValue, adapter: JValue) -> R {
    let count = invoke(vm, adapter, "getItemCount", "()I", vec![])?.as_int();
    if !(0..=128).contains(&count) {
        return Err(failure(vm, "settings row limit"));
    }
    let old = list(vm, get(vm, view, "holders"));
    let pending = array(vm, Vec::with_capacity(count as usize))?;
    set(vm, view, "pendingHolders", pending);
    let mut children = Vec::with_capacity(count as usize);
    for index in 0..count {
        let pos = JValue::Int(index);
        let kind = invoke(vm, adapter, "getItemViewType", "(I)I", vec![pos])?;
        let h = match old.get(index as usize) {
            Some(&h) if get(vm, h, "rowType") == kind => h,
            _ => {
                let h = invoke(vm, adapter, "onCreateViewHolder", CREATE, vec![view, kind])?;
                if h.is_null_ref() || get(vm, h, "item").is_null_ref() {
                    return Err(failure(vm, "missing holder item"));
                }
                set(vm, h, "rowType", kind);
                h
            }
        };
        if let Some(Native::List(values)) = &mut vm.arena.objects[pending.as_obj() as usize].native
        {
            values.push(h);
        }
        set(vm, h, "position", pos);
        invoke(vm, adapter, "onBindViewHolder", BIND, vec![h, pos])?;
        children.push(get(vm, h, "item"));
    }
    let next = list(vm, pending);
    let items = array(vm, children)?;
    for (i, &h) in old.iter().enumerate() {
        if next.get(i) != Some(&h) {
            detach(vm, h);
        }
    }
    for h in next {
        let item = get(vm, h, "item");
        set(vm, item, "viewParent", view);
    }
    set(vm, view, "holders", pending);
    set(vm, view, "children", items);
    if get(vm, view, "anchor").as_int() >= count {
        set(vm, view, "anchor", JValue::Int((count - 1).max(0)));
    }
    Ok(JValue::Null)
}

fn layout(vm: &mut Vm, a: &[JValue]) -> R {
    let direction = a.get(2).copied().unwrap_or(JValue::Int(1));
    if !matches!(direction, JValue::Int(0 | 1)) {
        return Err(failure(vm, "invalid orientation"));
    }
    set(vm, a[0], "orientation", direction);
    set(
        vm,
        a[0],
        "reverse",
        a.get(3).copied().unwrap_or(JValue::Int(0)),
    );
    Ok(JValue::Null)
}

// The semantic renderer binds all rows. Keep the viewport anchor separate
// from adapter order; never remove earlier holders to represent scrolling.
fn scroll(vm: &mut Vm, a: &[JValue]) -> R {
    let view = a[0];
    if get(vm, view, "binding") == JValue::Int(1) {
        return Err(failure(vm, "scroll during row binding"));
    }
    let position = a[1].as_int();
    let children = list(vm, get(vm, view, "children"));
    if !(0..children.len() as i32).contains(&position) {
        return Ok(JValue::Null);
    }
    set(vm, view, "anchor", a[1]);
    let manager = get(vm, view, "layoutManager");
    let horizontal = get(vm, manager, "orientation") == JValue::Int(0);
    let reverse = get(vm, manager, "reverse") == JValue::Int(1);
    let mut offset = 0i32;
    for (i, &item) in children.iter().enumerate() {
        if (reverse && i > position as usize) || (!reverse && i < position as usize) {
            let size =
                widgets::view_dimension(vm, item, if horizontal { "width" } else { "height" })?
                    .as_int();
            offset = offset.saturating_add(size);
        }
    }
    let (x, y) = if horizontal { (offset, 0) } else { (0, offset) };
    widgets::scroll_to(vm, &[view, JValue::Int(x), JValue::Int(y)])
}

pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    for (desc, parent) in [(VIEW, "Landroid/view/ViewGroup;"), (LINEAR, MANAGER)] {
        let parent = vm.define_host_class(parent).map_err(|e| e.to_string())?;
        let id = vm.define_host_class(desc).map_err(|e| e.to_string())?;
        vm.classes[id as usize].superclass = Some(parent);
    }
    for (class, name, sig, f) in [
        (
            VIEW,
            "<init>",
            "(Landroid/content/Context;)V",
            init as fn(&mut Vm, &[JValue]) -> R,
        ),
        (
            VIEW,
            "setAdapter",
            "(Landroidx/recyclerview/widget/RecyclerView$Adapter;)V",
            adapter,
        ),
        (
            VIEW,
            "getAdapter",
            "()Landroidx/recyclerview/widget/RecyclerView$Adapter;",
            |vm, a| Ok(get(vm, a[0], "adapter")),
        ),
        (
            VIEW,
            "setLayoutManager",
            "(Landroidx/recyclerview/widget/RecyclerView$LayoutManager;)V",
            |vm, a| {
                let previous = get(vm, a[0], "layoutManager");
                let owner = get(vm, a[1], "recycler");
                if !owner.is_null_ref() && owner != a[0] {
                    return Err(failure(vm, "layout manager already attached"));
                }
                set(vm, previous, "recycler", JValue::Null);
                set(vm, a[1], "recycler", a[0]);
                set(vm, a[0], "layoutManager", a[1]);
                Ok(JValue::Null)
            },
        ),
        (
            VIEW,
            "getLayoutManager",
            "()Landroidx/recyclerview/widget/RecyclerView$LayoutManager;",
            |vm, a| Ok(get(vm, a[0], "layoutManager")),
        ),
        (
            VIEW,
            "findViewHolderForAdapterPosition",
            "(I)Landroidx/recyclerview/widget/RecyclerView$ViewHolder;",
            |vm, a| {
                Ok(list(vm, get(vm, a[0], "holders"))
                    .get(a[1].as_int() as usize)
                    .copied()
                    .unwrap_or(JValue::Null))
            },
        ),
        (VIEW, "scrollToPosition", "(I)V", scroll),
        (LINEAR, "findFirstVisibleItemPosition", "()I", |vm, a| {
            let view = get(vm, a[0], "recycler");
            Ok(JValue::Int(
                if list(vm, get(vm, view, "children")).is_empty() {
                    -1
                } else {
                    get(vm, view, "anchor").as_int()
                },
            ))
        }),
        (HOLDER, "<init>", "(Landroid/view/View;)V", holder),
        (
            "Landroid/view/View;",
            "setOverScrollMode",
            "(I)V",
            |vm, a| {
                if !(0..=2).contains(&a[1].as_int()) {
                    return Err(failure(vm, "invalid overscroll mode"));
                }
                set(vm, a[0], "overScrollMode", a[1]);
                Ok(JValue::Null)
            },
        ),
        (
            "Landroid/view/View;",
            "getOverScrollMode",
            "()I",
            |vm, a| {
                Ok(match get(vm, a[0], "overScrollMode") {
                    v @ JValue::Int(_) => v,
                    _ => JValue::Int(0),
                })
            },
        ),
        (
            "Landroid/view/ViewGroup;",
            "setClipToPadding",
            "(Z)V",
            |vm, a| {
                set(vm, a[0], "clipToPadding", a[1]);
                Ok(JValue::Null)
            },
        ),
        (
            "Landroid/view/ViewGroup;",
            "getClipToPadding",
            "()Z",
            |vm, a| {
                Ok(JValue::Int(i32::from(
                    get(vm, a[0], "clipToPadding") != JValue::Int(0),
                )))
            },
        ),
        (HOLDER, "getAdapterPosition", "()I", |vm, a| {
            Ok(get(vm, a[0], "position"))
        }),
        (HOLDER, "getBindingAdapterPosition", "()I", |vm, a| {
            Ok(get(vm, a[0], "position"))
        }),
        (HOLDER, "getItemViewType", "()I", |vm, a| {
            Ok(get(vm, a[0], "rowType"))
        }),
        (ADAPTER, "<init>", "()V", |vm, a| {
            set(vm, a[0], "recyclers", JValue::Null);
            Ok(JValue::Null)
        }),
        (ADAPTER, "getItemViewType", "(I)I", |_, _| {
            Ok(JValue::Int(0))
        }),
        (LINEAR, "<init>", "(Landroid/content/Context;)V", layout),
        (LINEAR, "<init>", "(Landroid/content/Context;IZ)V", layout),
        (LINEAR, "getOrientation", "()I", |vm, a| {
            Ok(get(vm, a[0], "orientation"))
        }),
        (LINEAR, "getReverseLayout", "()Z", |vm, a| {
            Ok(get(vm, a[0], "reverse"))
        }),
    ] {
        register(vm, class, name, sig, true, f)?;
    }
    for (name, sig) in [
        ("notifyDataSetChanged", "()V"),
        ("notifyItemMoved", "(II)V"),
        ("notifyItemChanged", "(I)V"),
        ("notifyItemInserted", "(I)V"),
        ("notifyItemRemoved", "(I)V"),
        ("notifyItemRangeRemoved", "(II)V"),
        ("notifyItemRangeInserted", "(II)V"),
        ("notifyItemRangeChanged", "(II)V"),
    ] {
        register(vm, ADAPTER, name, sig, true, changed)?;
    }
    Ok(())
}

#[test]
fn prompt_rows_follow_type_count_replacement_and_peer_notifications() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::install_prompt_styles(&mut vm).unwrap();
    assert!(installed_activity(&mut vm).is_none());
    register(&mut vm, ADAPTER, "getItemCount", "()I", true, |vm, a| {
        Ok(get(vm, a[0], "count"))
    })
    .unwrap();
    register(
        &mut vm,
        ADAPTER,
        "getItemViewType",
        "(I)I",
        true,
        |vm, a| {
            Ok(JValue::Int(
                (a[1].as_int() + get(vm, a[0], "offset").as_int()) % 2,
            ))
        },
    )
    .unwrap();
    register(
        &mut vm,
        ADAPTER,
        "onCreateViewHolder",
        CREATE,
        true,
        |vm, a| {
            let h = allocate(vm, HOLDER)?;
            let item = allocate(vm, "Landroid/view/View;")?;
            holder(vm, &[h, item])?;
            set(vm, h, "createdType", a[2]);
            Ok(h)
        },
    )
    .unwrap();
    register(&mut vm, ADAPTER, "onBindViewHolder", BIND, true, |vm, a| {
        assert_eq!(get(vm, a[1], "position"), a[2]);
        assert_eq!(get(vm, a[1], "createdType"), get(vm, a[1], "rowType"));
        Ok(JValue::Null)
    })
    .unwrap();
    let view = allocate(&mut vm, VIEW).unwrap();
    let peer = allocate(&mut vm, VIEW).unwrap();
    let data = allocate(&mut vm, ADAPTER).unwrap();
    set(&mut vm, data, "offset", JValue::Int(0));
    set(&mut vm, data, "count", JValue::Int(2));
    let attach = |vm: &mut Vm, v, d| {
        invoke(
            vm,
            v,
            "setAdapter",
            "(Landroidx/recyclerview/widget/RecyclerView$Adapter;)V",
            vec![d],
        )
        .unwrap()
    };
    let at = |vm: &mut Vm, v, i| {
        invoke(
            vm,
            v,
            "findViewHolderForAdapterPosition",
            "(I)Landroidx/recyclerview/widget/RecyclerView$ViewHolder;",
            vec![JValue::Int(i)],
        )
        .unwrap()
    };
    attach(&mut vm, view, data);
    attach(&mut vm, peer, data);
    let manager = allocate(&mut vm, LINEAR).unwrap();
    invoke(
        &mut vm,
        view,
        "setLayoutManager",
        "(Landroidx/recyclerview/widget/RecyclerView$LayoutManager;)V",
        vec![manager],
    )
    .unwrap();
    invoke(
        &mut vm,
        view,
        "scrollToPosition",
        "(I)V",
        vec![JValue::Int(1)],
    )
    .unwrap();
    assert_eq!(
        invoke(
            &mut vm,
            manager,
            "findFirstVisibleItemPosition",
            "()I",
            vec![]
        )
        .unwrap(),
        JValue::Int(1)
    );
    let first = at(&mut vm, view, 0);
    let second = at(&mut vm, view, 1);
    assert_ne!(first, at(&mut vm, peer, 0));
    assert_eq!(get(&vm, second, "createdType"), JValue::Int(1));
    set(&mut vm, data, "count", JValue::Int(1));
    invoke(
        &mut vm,
        data,
        "notifyItemRemoved",
        "(I)V",
        vec![JValue::Int(1)],
    )
    .unwrap();
    assert_eq!(
        invoke(
            &mut vm,
            manager,
            "findFirstVisibleItemPosition",
            "()I",
            vec![]
        )
        .unwrap(),
        JValue::Int(0)
    );
    assert_eq!(get(&vm, second, "position"), JValue::Int(-1));
    assert!(at(&mut vm, peer, 1).is_null_ref());
    assert_eq!(at(&mut vm, view, 0), first);
    set(&mut vm, data, "offset", JValue::Int(1));
    changed(&mut vm, &[data]).unwrap();
    assert_ne!(at(&mut vm, view, 0), first);
    let replacement = allocate(&mut vm, ADAPTER).unwrap();
    set(&mut vm, replacement, "count", JValue::Int(0));
    attach(&mut vm, view, replacement);
    assert_eq!(
        invoke(
            &mut vm,
            view,
            "getAdapter",
            "()Landroidx/recyclerview/widget/RecyclerView$Adapter;",
            vec![]
        )
        .unwrap(),
        replacement
    );
    attach(&mut vm, peer, JValue::Null);
    assert!(list(&vm, get(&vm, data, "recyclers")).is_empty());
    assert!(at(&mut vm, peer, 0).is_null_ref());
    assert!(installed_activity(&mut vm).is_none());
}

#[test]
fn scrolling_state_is_independent_in_prompt_and_settings() {
    for setup in [super::install_prompt_styles, super::install] {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        setup(&mut vm).unwrap();
        let a = allocate(&mut vm, VIEW).unwrap();
        let b = allocate(&mut vm, VIEW).unwrap();
        invoke(&mut vm, a, "setClipToPadding", "(Z)V", vec![JValue::Int(0)]).unwrap();
        invoke(
            &mut vm,
            a,
            "setOverScrollMode",
            "(I)V",
            vec![JValue::Int(2)],
        )
        .unwrap();
        assert!(invoke(
            &mut vm,
            a,
            "setOverScrollMode",
            "(I)V",
            vec![JValue::Int(3)]
        )
        .is_err());
        for (view, clip, mode) in [(a, 0, 2), (b, 1, 0)] {
            assert_eq!(
                invoke(&mut vm, view, "getClipToPadding", "()Z", vec![]).unwrap(),
                JValue::Int(clip)
            );
            assert_eq!(
                invoke(&mut vm, view, "getOverScrollMode", "()I", vec![]).unwrap(),
                JValue::Int(mode)
            );
        }
    }
}
