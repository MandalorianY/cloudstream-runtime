use super::*;

const TEST: &str = "Ldexvm/internal/LifecycleTestObserver;";
const ACTION: &str = "(Landroidx/lifecycle/LifecycleObserver;)V";
const CALLBACK: &str = "(Landroidx/lifecycle/LifecycleOwner;)V";

fn watch(vm: &mut Vm, owner: JValue) -> JValue {
    let life = invoke(
        vm,
        owner,
        "getLifecycle",
        "()Landroidx/lifecycle/Lifecycle;",
        vec![],
    )
    .unwrap();
    let observer = allocate(vm, TEST).unwrap();
    for _ in 0..2 {
        invoke(vm, life, "addObserver", ACTION, vec![observer]).unwrap();
    }
    observer
}

#[test]
fn registered_observers_follow_their_owner_and_removal_suppresses_callbacks() {
    for setup in [super::super::install_prompt_styles, super::super::install] {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        setup(&mut vm).unwrap();
        register(&mut vm, TEST, "onDestroy", CALLBACK, true, |vm, args| {
            let count = match get(vm, args[0], "calls") {
                JValue::Int(n) => n,
                _ => 0,
            };
            set(vm, args[0], "calls", JValue::Int(count + 1));
            set(vm, args[0], "owner", args[1]);
            let life = host_events::lifecycle(vm, &[args[1]])?;
            invoke(vm, life, "removeObserver", ACTION, vec![args[0]])
        })
        .unwrap();
        let fragment = allocate(&mut vm, FRAGMENT).unwrap();
        let other = allocate(&mut vm, FRAGMENT).unwrap();
        let first = watch(&mut vm, fragment);
        let removed = watch(&mut vm, fragment);
        let sibling = watch(&mut vm, other);
        let life = host_events::lifecycle(&mut vm, &[fragment]).unwrap();
        for _ in 0..2 {
            invoke(&mut vm, life, "removeObserver", ACTION, vec![removed]).unwrap();
        }
        destroy(&mut vm, fragment).unwrap();
        destroy(&mut vm, fragment).unwrap();
        assert_eq!(get(&vm, first, "owner"), fragment);
        assert_eq!(get(&vm, first, "calls"), JValue::Int(1));
        assert!(get(&vm, removed, "calls").is_null_ref());
        assert!(get(&vm, sibling, "calls").is_null_ref());
        destroy(&mut vm, other).unwrap();
        assert_eq!(get(&vm, sibling, "owner"), other);
    }
}

fn enum_name(vm: &mut Vm, value: JValue) -> String {
    let name = invoke(vm, value, "name", "()Ljava/lang/String;", vec![]).unwrap();
    text(vm, name)
}

#[test]
fn finishing_activity_dispatches_events_newest_first_and_honors_removal() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install(&mut vm).unwrap();
    register(
        &mut vm,
        TEST,
        "onStateChanged",
        "(Landroidx/lifecycle/LifecycleOwner;Landroidx/lifecycle/Lifecycle$Event;)V",
        true,
        |vm, args| {
            let name = enum_name(vm, args[2]);
            let prior = text(vm, get(vm, args[0], "events"));
            string(vm, args[0], "events", &format!("{prior} {name}"));
            let sibling = get(vm, args[0], "remove");
            if name == "ON_PAUSE" && !sibling.is_null_ref() {
                let life = host_events::lifecycle(vm, &[args[1]])?;
                invoke(vm, life, "removeObserver", ACTION, vec![sibling])?;
            }
            Ok(JValue::Null)
        },
    )
    .unwrap();
    let owner = activity(&mut vm, &[]).unwrap();
    let first = watch(&mut vm, owner);
    let last = watch(&mut vm, owner);
    set(&mut vm, last, "remove", first);
    let life = host_events::lifecycle(&mut vm, &[owner]).unwrap();
    let state = |vm: &mut Vm| {
        let value = invoke(
            vm,
            life,
            "getCurrentState",
            "()Landroidx/lifecycle/Lifecycle$State;",
            vec![],
        )
        .unwrap();
        enum_name(vm, value)
    };
    assert_eq!(state(&mut vm), "RESUMED");
    invoke(&mut vm, owner, "finish", "()V", vec![]).unwrap();
    assert_eq!(state(&mut vm), "DESTROYED");
    assert_eq!(
        text(&vm, get(&vm, first, "events")),
        " ON_CREATE ON_START ON_RESUME"
    );
    assert_eq!(
        text(&vm, get(&vm, last, "events")),
        " ON_CREATE ON_START ON_RESUME ON_PAUSE ON_STOP ON_DESTROY"
    );
    let late = watch(&mut vm, owner);
    assert!(get(&vm, late, "events").is_null_ref());
}

#[test]
fn state_is_at_least_compares_all_real_enum_constants_in_order() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install_prompt_styles(&mut vm).unwrap();
    let states = ["DESTROYED", "INITIALIZED", "CREATED", "STARTED", "RESUMED"].map(|name| {
        let field = dexvm::vm::FieldRef {
            class_desc: vm.intern("Landroidx/lifecycle/Lifecycle$State;"),
            name: vm.intern(name),
            ty: vm.intern("Landroidx/lifecycle/Lifecycle$State;"),
        };
        vm.static_field_get(field).unwrap()
    });
    for (i, state) in states.iter().enumerate() {
        for (j, minimum) in states.iter().enumerate() {
            assert_eq!(
                invoke(
                    &mut vm,
                    *state,
                    "isAtLeast",
                    "(Landroidx/lifecycle/Lifecycle$State;)Z",
                    vec![*minimum]
                )
                .unwrap(),
                JValue::Int(i32::from(i >= j))
            );
        }
    }
}
