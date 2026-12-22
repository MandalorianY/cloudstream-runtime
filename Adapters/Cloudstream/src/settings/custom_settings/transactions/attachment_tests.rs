use super::*;

const DIALOG: &str = "Landroidx/fragment/app/DialogFragment;";
const SHEET: &str = "Lcom/google/android/material/bottomsheet/BottomSheetDialogFragment;";
const ATTACH: &str = "(Landroid/content/Context;)V";
const CHANGE: &str = "(Landroid/content/res/Configuration;)V";

#[test]
fn inherited_callbacks_link_and_deliver_context_and_child_configuration() {
    for setup in [super::super::install_prompt_styles, super::super::install] {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        setup(&mut vm).unwrap();
        let activity = installed_activity(&mut vm).unwrap_or_else(|| {
            allocate(&mut vm, "Landroidx/appcompat/app/AppCompatActivity;").unwrap()
        });
        let manager = allocate(&mut vm, MANAGER).unwrap();
        set(&mut vm, manager, "owner", activity);
        for desc in [DIALOG, SHEET] {
            let class = vm.check_class_linkage(desc).unwrap();
            for (name, signature, argument) in [
                ("onAttach", ATTACH, "Landroid/content/Context;"),
                (
                    "onConfigurationChanged",
                    CHANGE,
                    "Landroid/content/res/Configuration;",
                ),
            ] {
                let method = dexvm::vm::MethodRef {
                    class_desc: vm.intern(desc),
                    name: vm.intern(name),
                    sig: vm.intern(signature),
                    ret: vm.intern("V"),
                    args: vec![vm.intern(argument)],
                };
                assert!(vm
                    .inspect_method_linkage(class, &method)
                    .unwrap()
                    .is_native());
                assert!(vm
                    .inspect_receiver_target(class, &method)
                    .unwrap()
                    .is_native());
            }
            let fragment = allocate(&mut vm, desc).unwrap();
            invoke(&mut vm, fragment, "onAttach", ATTACH, vec![activity]).unwrap();
        }
        let parent = allocate(&mut vm, DIALOG).unwrap();
        attach(&mut vm, manager, parent, JValue::Null).unwrap();
        let child_manager = invoke(
            &mut vm,
            parent,
            "getChildFragmentManager",
            "()Landroidx/fragment/app/FragmentManager;",
            vec![],
        )
        .unwrap();
        register(&mut vm, SHEET, "onAttach", ATTACH, true, |vm, a| {
            set(vm, a[0], "observedContext", a[1]);
            Ok(JValue::Null)
        })
        .unwrap();
        register(
            &mut vm,
            SHEET,
            "onConfigurationChanged",
            CHANGE,
            true,
            |vm, a| {
                set(vm, a[0], "observedConfiguration", a[1]);
                Ok(JValue::Null)
            },
        )
        .unwrap();
        let child = allocate(&mut vm, SHEET).unwrap();
        attach(&mut vm, child_manager, child, JValue::Null).unwrap();
        assert_eq!(get(&vm, child, "observedContext"), activity);
        let config = allocate(&mut vm, "Landroid/content/res/Configuration;").unwrap();
        invoke(
            &mut vm,
            parent,
            "onConfigurationChanged",
            CHANGE,
            vec![config],
        )
        .unwrap();
        assert_eq!(get(&vm, child, "observedConfiguration"), config);
        if installed_activity(&mut vm).is_some() {
            let resources = invoke(
                &mut vm,
                parent,
                "getResources",
                "()Landroid/content/res/Resources;",
                vec![],
            )
            .unwrap();
            assert_eq!(
                invoke(
                    &mut vm,
                    resources,
                    "getConfiguration",
                    "()Landroid/content/res/Configuration;",
                    vec![]
                )
                .unwrap(),
                config
            );
        }
        detach(&mut vm, child).unwrap();
        let next = allocate(&mut vm, "Landroid/content/res/Configuration;").unwrap();
        invoke(
            &mut vm,
            parent,
            "onConfigurationChanged",
            CHANGE,
            vec![next],
        )
        .unwrap();
        assert_eq!(get(&vm, child, "observedConfiguration"), config);
    }
}

#[test]
fn failed_attach_releases_the_manager_and_tag() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install(&mut vm).unwrap();
    register(&mut vm, SHEET, "onAttach", ATTACH, true, |vm, _| {
        Err(failure(vm, "cannot attach"))
    })
    .unwrap();
    let manager = allocate(&mut vm, MANAGER).unwrap();
    let child = allocate(&mut vm, SHEET).unwrap();
    let tag = vm.alloc_string("rollback");
    assert!(matches!(
        attach(&mut vm, manager, child, tag),
        Err(NatErr::Throw(_))
    ));
    assert_eq!(find_tag(&mut vm, &[manager, tag]).unwrap(), JValue::Null);
    assert!(get(&vm, child, "parentFragmentManager").is_null_ref());
}

#[test]
fn view_creation_sees_the_attachment_and_failing_callback_removes_partial_view() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install(&mut vm).unwrap();
    let host = activity(&mut vm, &[]).unwrap();
    let container = allocate(&mut vm, "Landroid/widget/FrameLayout;").unwrap();
    let id = JValue::Int(34);
    set(&mut vm, container, "viewId", id);
    set(&mut vm, host, "fragmentView", container);
    let manager = allocate(&mut vm, MANAGER).unwrap();
    set(&mut vm, manager, "owner", host);
    let child = allocate(&mut vm, SHEET).unwrap();
    register(&mut vm,SHEET,"onCreateView","(Landroid/view/LayoutInflater;Landroid/view/ViewGroup;Landroid/os/Bundle;)Landroid/view/View;",true,|vm,a|{
        let owner=invoke(vm,a[0],"getParentFragmentManager","()Landroidx/fragment/app/FragmentManager;",vec![])?;
        set(vm,a[0],"managerDuringCreate",owner);
        allocate(vm,"Landroid/view/View;")
    }).unwrap();
    register(
        &mut vm,
        SHEET,
        "onViewCreated",
        "(Landroid/view/View;Landroid/os/Bundle;)V",
        true,
        |vm, _| Err(failure(vm, "cannot bind control")),
    )
    .unwrap();
    let tx = allocate(&mut vm, TX).unwrap();
    set(&mut vm, tx, "manager", manager);
    enqueue(&mut vm, &[tx, id, child], Change::Add).unwrap();
    assert!(matches!(
        backstack::commit(&mut vm, &[tx], false, false),
        Err(NatErr::Throw(_))
    ));
    assert_eq!(get(&vm, child, "managerDuringCreate"), manager);
    assert!(list(&vm, get(&vm, container, "children")).is_empty());
    assert!(get(&vm, child, "parentFragmentManager").is_null_ref());
    assert!(get(&vm, manager, "fragment:34").is_null_ref());
}

#[test]
fn named_pop_restores_replaced_fragment_without_recreating_model() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install(&mut vm).unwrap();
    let host = activity(&mut vm, &[]).unwrap();
    let root = allocate(&mut vm, "Landroid/widget/FrameLayout;").unwrap();
    set(&mut vm, root, "viewId", Int(16));
    set(&mut vm, host, "fragmentView", root);
    let manager = allocate(&mut vm, MANAGER).unwrap();
    set(&mut vm, manager, "owner", host);
    let name = vm.alloc_string("page");
    let first = allocate(&mut vm, SHEET).unwrap();
    let second = allocate(&mut vm, SHEET).unwrap();
    register(&mut vm,SHEET,"onCreateView","(Landroid/view/LayoutInflater;Landroid/view/ViewGroup;Landroid/os/Bundle;)Landroid/view/View;",true,|vm,_|allocate(vm,"Landroid/view/View;")).unwrap();
    register(
        &mut vm,
        SHEET,
        "onCreateAnimation",
        "(IZI)Landroid/view/animation/Animation;",
        true,
        |vm, a| {
            set(vm, a[0], "lastAnim", a[3]);
            Ok(Null)
        },
    )
    .unwrap();
    let listener = allocate(&mut vm, CALLBACK).unwrap();
    register(
        &mut vm,
        CALLBACK,
        "onFragmentResumed",
        DESTROYED,
        true,
        |vm, a| {
            set(vm, a[0], "current", a[2]);
            Ok(Null)
        },
    )
    .unwrap();
    subscribe(&mut vm, &[manager, listener, Int(0)]).unwrap();
    for (index, f) in [first, second].into_iter().enumerate() {
        let tx = allocate(&mut vm, TX).unwrap();
        set(&mut vm, tx, "manager", manager);
        invoke(
            &mut vm,
            tx,
            "setCustomAnimations",
            "(IIII)Landroidx/fragment/app/FragmentTransaction;",
            vec![Int(11), Int(12), Int(13), Int(14)],
        )
        .unwrap();
        enqueue(&mut vm, &[tx, Int(16), f], Change::Replace).unwrap();
        invoke(
            &mut vm,
            tx,
            "addToBackStack",
            "(Ljava/lang/String;)Landroidx/fragment/app/FragmentTransaction;",
            vec![if index == 0 { name } else { Null }],
        )
        .unwrap();
        assert_eq!(
            invoke(&mut vm, tx, "commit", "()I", vec![]).unwrap(),
            Int(index as i32)
        );
        assert_eq!(get(&vm, listener, "current"), f);
        assert_eq!(get(&vm, f, "lastAnim"), Int(11));
        if index == 0 {
            set(&mut vm, f, "modelMarker", Int(42));
        }
    }
    assert_eq!(get(&vm, first, "resumed"), Int(0));
    assert_eq!(get(&vm, first, "lastAnim"), Int(12));
    for (flag, expected) in [(0, 1), (0, 0), (1, 1)] {
        assert_eq!(
            invoke(
                &mut vm,
                manager,
                "popBackStackImmediate",
                "(Ljava/lang/String;I)Z",
                vec![name, Int(flag)]
            )
            .unwrap(),
            Int(expected)
        );
        if flag == 0 {
            assert_eq!(get(&vm, manager, "fragment:16"), first);
            assert_eq!(get(&vm, first, "modelMarker"), Int(42));
            assert_eq!(get(&vm, first, "lastAnim"), Int(13));
            assert_eq!(get(&vm, second, "lastAnim"), Int(14));
        }
    }
    assert!(list(&vm, get(&vm, root, "children")).is_empty());
}

#[test]
fn saved_state_guards_child_commits_until_resume() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install(&mut vm).unwrap();
    let owner = allocate(&mut vm, SHEET).unwrap();
    let manager = invoke(
        &mut vm,
        owner,
        "getChildFragmentManager",
        "()Landroidx/fragment/app/FragmentManager;",
        vec![],
    )
    .unwrap();
    let bundle = allocate(&mut vm, "Landroid/os/Bundle;").unwrap();
    invoke(
        &mut vm,
        owner,
        "onSaveInstanceState",
        "(Landroid/os/Bundle;)V",
        vec![bundle],
    )
    .unwrap();
    assert_eq!(
        invoke(&mut vm, manager, "isStateSaved", "()Z", vec![]).unwrap(),
        Int(1)
    );
    let tx = invoke(
        &mut vm,
        manager,
        "beginTransaction",
        "()Landroidx/fragment/app/FragmentTransaction;",
        vec![],
    )
    .unwrap();
    assert!(matches!(
        backstack::commit(&mut vm, &[tx], false, false),
        Err(NatErr::Throw(_))
    ));
    invoke(&mut vm, owner, "onResume", "()V", vec![]).unwrap();
    assert_eq!(
        invoke(&mut vm, manager, "isStateSaved", "()Z", vec![]).unwrap(),
        Int(0)
    );
    assert_eq!(
        backstack::commit(&mut vm, &[tx], false, false).unwrap(),
        Int(-1)
    );
}
