//! Settings menus and adapter rows share the existing checked-choice renderer.
use super::*;
use JValue::{Int, Null};
const MENU: &str = "Lapp/cloudstream/SettingsMenu;";
const ITEM: &str = "Lapp/cloudstream/SettingsMenuItem;";
const LIST: &str = "Landroid/widget/ListView;";

fn popup(vm: &mut Vm, a: &[JValue]) -> R {
    let menu = allocate(vm, MENU)?;
    set(vm, a[0], "menu", menu);
    set(vm, a[0], "context", a[1]);
    set(vm, a[0], "anchor", a[2]);
    string(vm, a[0], "kind", "group");
    set(vm, menu, "popup", a[0]);
    Ok(Null)
}
fn add_item(vm: &mut Vm, a: &[JValue]) -> R {
    let owner = get(vm, a[0], "popup");
    let mut items = list(vm, get(vm, owner, "children"));
    if items.len() >= 512 {
        return Err(failure(vm, "menu item limit"));
    }
    let item = new(vm, ITEM)?;
    for (key, value) in [
        ("popup", owner),
        ("group", a[1]),
        ("itemId", a[2]),
        ("order", a[3]),
        ("text", a[4]),
    ] {
        set(vm, item, key, value);
    }
    string(vm, item, "kind", "button");
    let index = items.partition_point(|&v| get(vm, v, "order").as_int() <= a[3].as_int());
    items.insert(index, item);
    let values = array(vm, items)?;
    set(vm, owner, "children", values);
    Ok(item)
}
fn checkable(vm: &mut Vm, a: &[JValue]) -> R {
    string(
        vm,
        a[0],
        "kind",
        if a[1].is_zero() { "button" } else { "choice" },
    );
    Ok(a[0])
}
fn group(vm: &mut Vm, a: &[JValue]) -> R {
    let owner = get(vm, a[0], "popup");
    for item in list(vm, get(vm, owner, "children")) {
        if get(vm, item, "group") == a[1] {
            checkable(vm, &[item, a[2]])?;
            set(vm, item, "exclusive", a[3]);
        }
    }
    Ok(Null)
}
fn checked(vm: &mut Vm, a: &[JValue]) -> R {
    if get(vm, a[0], "exclusive") == Int(1) && a[1] == Int(1) {
        let owner = get(vm, a[0], "popup");
        for item in list(vm, get(vm, owner, "children")) {
            if get(vm, item, "group") == get(vm, a[0], "group")
                && get(vm, item, "exclusive") == Int(1)
            {
                set(vm, item, "checked", Int(0));
            }
        }
    }
    set(vm, a[0], "checked", a[1]);
    Ok(a[0])
}
fn clear(vm: &mut Vm, a: &[JValue]) -> R {
    for row in list(vm, get(vm, a[0], "children")) {
        set(vm, row, "checked", Int(0));
    }
    Ok(Null)
}
fn mark(vm: &mut Vm, a: &[JValue]) -> R {
    let rows = list(vm, get(vm, a[0], "children"));
    let Some(&row) = rows.get(a[1].as_int() as usize) else {
        return Ok(Null);
    };
    match get(vm, a[0], "mode") {
        Int(1) if a[2] == Int(1) => {
            clear(vm, a)?;
        }
        Int(1..=3) => {}
        _ => return Ok(Null),
    }
    set(vm, row, "checked", a[2]);
    Ok(Null)
}
pub(super) fn refresh(vm: &mut Vm, owner: JValue) -> R {
    let adapter = get(vm, owner, "listAdapter");
    if adapter.is_null_ref() {
        return Ok(Null);
    }
    let count = invoke(vm, adapter, "getCount", "()I", vec![])?.as_int();
    if !(0..=512).contains(&count) {
        return Err(failure(vm, "list item limit"));
    }
    let mut rows = list(vm, get(vm, owner, "children"));
    rows.truncate(count as usize);
    for i in 0..count {
        let index = Int(i);
        let value = invoke(vm, adapter, "getItem", "(I)Ljava/lang/Object;", vec![index])?;
        let row = if let Some(&row) = rows.get(i as usize) {
            row
        } else {
            let row = if installed_activity(vm).is_some() {
                new(vm, "Landroid/widget/TextView;")?
            } else {
                allocate(vm, "Landroid/widget/TextView;")?
            };
            rows.push(row);
            set(vm, row, "listOwner", owner);
            set(vm, row, "position", index);
            row
        };
        let label = invoke(vm, value, "toString", "()Ljava/lang/String;", vec![])?;
        set(vm, row, "text", label);
        string(
            vm,
            row,
            "kind",
            if get(vm, owner, "mode").as_int() == 0 {
                "button"
            } else {
                "choice"
            },
        );
    }
    let children = array(vm, rows)?;
    set(vm, owner, "children", children);
    Ok(Null)
}

fn row_click(vm: &mut Vm, owner: JValue, row: JValue) -> R {
    let position = get(vm, row, "position");
    let adapter = get(vm, owner, "listAdapter");
    let id = invoke(vm, adapter, "getItemId", "(I)J", vec![position])?;
    let selected = get(vm, owner, "mode") == Int(1) || get(vm, row, "checked") != Int(1);
    mark(vm, &[owner, position, Int(selected.into())])?;
    invoke(
        vm,
        get(vm, owner, "itemListener"),
        "onItemClick",
        "(Landroid/widget/AdapterView;Landroid/view/View;IJ)V",
        vec![owner, row, position, id],
    )?;
    Ok(Int(1))
}
pub(super) fn click(vm: &mut Vm, row: JValue) -> Option<R> {
    let owner = get(vm, row, "listOwner");
    if !owner.is_null_ref() {
        return Some(row_click(vm, owner, row));
    }
    let popup = get(vm, row, "popup");
    if popup.is_null_ref() {
        return None;
    }
    if get(vm, row, "enabled") == Int(0) {
        return Some(Ok(Int(0)));
    }
    Some(
        invoke(
            vm,
            get(vm, popup, "itemListener"),
            "onMenuItemClick",
            "(Landroid/view/MenuItem;)Z",
            vec![row],
        )
        .and_then(|_| dialogs::dismiss(vm, &[popup]))
        .map(|_| Int(1)),
    )
}
fn listener(vm: &mut Vm, a: &[JValue]) -> R {
    set(vm, a[0], "itemListener", a[1]);
    Ok(Null)
}
pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    for (class, interface) in [
        (MENU, "Landroid/view/Menu;"),
        (ITEM, "Landroid/view/MenuItem;"),
    ] {
        let ty = vm.define_host_class(class).map_err(|e| e.to_string())?;
        let iface = vm
            .ensure_class_by_desc(interface)
            .map_err(|e| e.to_string())?;
        vm.classes[ty as usize].interfaces.push(iface);
    }
    for (class, sig) in [
        (
            "Landroid/widget/PopupMenu;",
            "(Landroid/widget/PopupMenu$OnMenuItemClickListener;)V",
        ),
        (
            "Landroidx/appcompat/widget/PopupMenu;",
            "(Landroidx/appcompat/widget/PopupMenu$OnMenuItemClickListener;)V",
        ),
    ] {
        register_methods(
            vm,
            class,
            true,
            &[
                (
                    "<init>",
                    "(Landroid/content/Context;Landroid/view/View;)V",
                    popup,
                ),
                ("getMenu", "()Landroid/view/Menu;", |vm, a| {
                    Ok(get(vm, a[0], "menu"))
                }),
                ("setOnMenuItemClickListener", sig, listener),
                ("show", "()V", |vm, a| {
                    retain(vm, a[0])?;
                    screen(vm, a[0])?;
                    Ok(Null)
                }),
                ("dismiss", "()V", dialogs::dismiss),
            ],
        )?;
    }
    for class in [MENU, "Landroid/view/Menu;"] {
        register_methods(
            vm,
            class,
            true,
            &[
                (
                    "add",
                    "(IIILjava/lang/CharSequence;)Landroid/view/MenuItem;",
                    add_item,
                ),
                ("setGroupCheckable", "(IZZ)V", group),
            ],
        )?;
    }
    for class in [ITEM, "Landroid/view/MenuItem;"] {
        register_methods(
            vm,
            class,
            true,
            &[
                ("getItemId", "()I", |vm, a| Ok(get(vm, a[0], "itemId"))),
                ("setChecked", "(Z)Landroid/view/MenuItem;", checked),
                ("setCheckable", "(Z)Landroid/view/MenuItem;", checkable),
                ("setEnabled", "(Z)Landroid/view/MenuItem;", |vm, a| {
                    set(vm, a[0], "enabled", a[1]);
                    Ok(a[0])
                }),
            ],
        )?;
    }
    install_list(vm)
}

pub(super) fn install_list(vm: &mut Vm) -> Result<(), String> {
    register_methods(
        vm,
        LIST,
        true,
        &[
            ("<init>", "(Landroid/content/Context;)V", |vm, a| {
                if installed_activity(vm).is_some() {
                    return widgets::init(vm, a);
                }
                set(vm, a[0], "context", a[1]);
                string(vm, a[0], "kind", "group");
                Ok(Null)
            }),
            ("setAdapter", "(Landroid/widget/ListAdapter;)V", |vm, a| {
                set(vm, a[0], "children", Null);
                set(vm, a[0], "listAdapter", a[1]);
                refresh(vm, a[0])
            }),
            ("setChoiceMode", "(I)V", |vm, a| {
                set(vm, a[0], "mode", a[1]);
                refresh(vm, a[0])
            }),
            (
                "setOnItemClickListener",
                "(Landroid/widget/AdapterView$OnItemClickListener;)V",
                listener,
            ),
            ("clearChoices", "()V", clear),
            ("setItemChecked", "(IZ)V", mark),
            ("isItemChecked", "(I)Z", |vm, a| {
                let rows = list(vm, get(vm, a[0], "children"));
                Ok(Int(rows
                    .get(a[1].as_int() as usize)
                    .is_some_and(|&row| get(vm, row, "checked") == Int(1))
                    .into()))
            }),
        ],
    )
}

#[cfg(test)]
mod tests;
