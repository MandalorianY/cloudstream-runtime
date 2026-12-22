use super::*;

#[test]
fn popup_orders_choices_rejects_disabled_items_and_returns_to_owner() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install(&mut vm).unwrap();
    let owner = new(&mut vm, "Landroid/widget/LinearLayout;").unwrap();
    screen(&mut vm, owner).unwrap();
    let listener_class = "Lruntime/MenuTest;";
    vm.define_host_class(listener_class).unwrap();
    register(
        &mut vm,
        listener_class,
        "onMenuItemClick",
        "(Landroid/view/MenuItem;)Z",
        true,
        |vm, a| {
            let selected = invoke(vm, a[1], "getItemId", "()I", vec![])?;
            set(vm, a[0], "selected", selected);
            Ok(Int(1))
        },
    )
    .unwrap();
    let listener = new(&mut vm, listener_class).unwrap();
    let popup = new(&mut vm, "Landroid/widget/PopupMenu;").unwrap();
    let context = new(&mut vm, "Landroid/content/Context;").unwrap();
    invoke(
        &mut vm,
        popup,
        "<init>",
        "(Landroid/content/Context;Landroid/view/View;)V",
        vec![context, owner],
    )
    .unwrap();
    invoke(
        &mut vm,
        popup,
        "setOnMenuItemClickListener",
        "(Landroid/widget/PopupMenu$OnMenuItemClickListener;)V",
        vec![listener],
    )
    .unwrap();
    let menu = invoke(&mut vm, popup, "getMenu", "()Landroid/view/Menu;", vec![]).unwrap();
    for i in [2, 1] {
        let label = vm.alloc_string(&i.to_string());
        let item = invoke(
            &mut vm,
            menu,
            "add",
            "(IIILjava/lang/CharSequence;)Landroid/view/MenuItem;",
            vec![Int(0), Int(i), Int(i), label],
        )
        .unwrap();
        invoke(
            &mut vm,
            item,
            "setEnabled",
            "(Z)Landroid/view/MenuItem;",
            vec![Int(i - 1)],
        )
        .unwrap();
    }
    invoke(
        &mut vm,
        menu,
        "setGroupCheckable",
        "(IZZ)V",
        vec![Int(0), Int(1), Int(1)],
    )
    .unwrap();
    invoke(&mut vm, popup, "show", "()V", vec![]).unwrap();
    let tree = snapshot(&mut vm).unwrap();
    let rows = &tree["children"];
    assert_eq!(rows[0]["title"], "1");
    assert_eq!(rows[1]["kind"], "choice");
    assert!(act(
        &mut vm,
        &json!({"kind":"click","id":rows[0]["id"],"title":rows[0]["title"]})
    )
    .is_err());
    act(
        &mut vm,
        &json!({"kind":"click","id":rows[1]["id"],"title":rows[1]["title"]}),
    )
    .unwrap();
    assert_eq!(get(&vm, listener, "selected"), Int(2));
    assert_eq!(visible_screen(&mut vm).unwrap(), owner);
}

#[test]
fn list_checks_single_and_multiple_and_refreshes_after_adapter_change() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install(&mut vm).unwrap();
    let view = new(&mut vm, LIST).unwrap();
    let adapter = new(&mut vm, "Landroid/widget/ArrayAdapter;").unwrap();
    let context = new(&mut vm, "Landroid/content/Context;").unwrap();
    let labels = vec![vm.alloc_string("A"), vm.alloc_string("B")];
    let items = array(&mut vm, labels).unwrap();
    invoke(
        &mut vm,
        adapter,
        "<init>",
        "(Landroid/content/Context;ILjava/util/List;)V",
        vec![context, Int(0), items],
    )
    .unwrap();
    invoke(
        &mut vm,
        view,
        "<init>",
        "(Landroid/content/Context;)V",
        vec![context],
    )
    .unwrap();
    invoke(
        &mut vm,
        view,
        "setAdapter",
        "(Landroid/widget/ListAdapter;)V",
        vec![adapter],
    )
    .unwrap();
    let class = "Lruntime/ListTest;";
    vm.define_host_class(class).unwrap();
    register(
        &mut vm,
        class,
        "onItemClick",
        "(Landroid/widget/AdapterView;Landroid/view/View;IJ)V",
        true,
        |vm, a| {
            set(vm, a[0], "last", a[4]);
            Ok(Null)
        },
    )
    .unwrap();
    let callback = new(&mut vm, class).unwrap();
    invoke(
        &mut vm,
        view,
        "setOnItemClickListener",
        "(Landroid/widget/AdapterView$OnItemClickListener;)V",
        vec![callback],
    )
    .unwrap();
    screen(&mut vm, view).unwrap();
    for mode in [1, 2] {
        invoke(&mut vm, view, "setChoiceMode", "(I)V", vec![Int(mode)]).unwrap();
        invoke(&mut vm, view, "clearChoices", "()V", vec![]).unwrap();
        let tree = snapshot(&mut vm).unwrap();
        for row in tree["children"].as_array().unwrap() {
            act(
                &mut vm,
                &json!({"kind":"click","id":row["id"],"title":row["title"]}),
            )
            .unwrap();
        }
        assert_eq!(
            invoke(&mut vm, view, "isItemChecked", "(I)Z", vec![Int(0)]).unwrap(),
            Int(mode - 1)
        );
    }
    assert_eq!(get(&vm, callback, "last"), JValue::Long(1));
    invoke(&mut vm, adapter, "clear", "()V", vec![]).unwrap();
    refresh_spinners(&mut vm).unwrap();
    assert_eq!(snapshot(&mut vm).unwrap()["children"], json!([]));
}

#[test]
fn prompt_list_choice_state_does_not_require_a_settings_activity() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install_prompt_styles(&mut vm).unwrap();
    let list = allocate(&mut vm, LIST).unwrap();
    invoke(
        &mut vm,
        list,
        "<init>",
        "(Landroid/content/Context;)V",
        vec![Null],
    )
    .unwrap();
    let row = allocate(&mut vm, "Landroid/widget/TextView;").unwrap();
    add(&mut vm, list, row).unwrap();
    invoke(&mut vm, list, "setChoiceMode", "(I)V", vec![Int(1)]).unwrap();
    invoke(
        &mut vm,
        list,
        "setItemChecked",
        "(IZ)V",
        vec![Int(0), Int(1)],
    )
    .unwrap();
    assert_eq!(
        invoke(&mut vm, list, "isItemChecked", "(I)Z", vec![Int(0)]).unwrap(),
        Int(1)
    );
    invoke(&mut vm, list, "clearChoices", "()V", vec![]).unwrap();
    assert_eq!(
        invoke(&mut vm, list, "isItemChecked", "(I)Z", vec![Int(0)]).unwrap(),
        Int(0)
    );
}
