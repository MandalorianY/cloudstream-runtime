//! Settings are a semantic tree without a Coil renderer. Execute the builder
//! and cancel the optional decoration without sending headers or claiming a load.
use super::*;

const BUILDER: &str = "Lcoil3/request/ImageRequest$Builder;";
const REQUEST: &str = "Lcoil3/request/ImageRequest;";
const LOADER: &str = "Lcoil3/ImageLoader;";
const DISPOSABLE: &str = "Lcoil3/request/Disposable;";

fn enqueue(vm: &mut Vm, a: &[JValue]) -> R {
    let request = a[1];
    let listener = get(vm, request, "listener");
    invoke(
        vm,
        listener,
        "onCancel",
        "(Lcoil3/request/ImageRequest;)V",
        vec![request],
    )?;
    allocate(vm, DISPOSABLE)
}

pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    vm.define_host_class(REQUEST).map_err(|e| e.to_string())?;
    vm.define_host_class("Lcoil3/request/ImageRequest$Listener;")
        .map_err(|e| e.to_string())?;
    register(
        vm,
        "Lcoil3/util/CoilUtils;",
        "dispose",
        "(Landroid/view/View;)V",
        false,
        noop,
    )?;
    register(
        vm,
        "Lcoil3/SingletonImageLoader;",
        "get",
        "(Landroid/content/Context;)Lcoil3/ImageLoader;",
        false,
        |vm, _| allocate(vm, LOADER),
    )?;
    register(
        vm,
        LOADER,
        "enqueue",
        "(Lcoil3/request/ImageRequest;)Lcoil3/request/Disposable;",
        true,
        enqueue,
    )?;
    register_methods(
        vm,
        DISPOSABLE,
        true,
        &[
            ("isDisposed", "()Z", |_, _| Ok(JValue::Int(1))),
            ("dispose", "()V", noop),
        ],
    )?;
    register_methods(
        vm,
        BUILDER,
        true,
        &[
            ("<init>", "(Landroid/content/Context;)V", noop),
            (
                "data",
                "(Ljava/lang/Object;)Lcoil3/request/ImageRequest$Builder;",
                |vm, a| {
                    set(vm, a[0], "data", a[1]);
                    Ok(a[0])
                },
            ),
            (
                "listener",
                "(Lcoil3/request/ImageRequest$Listener;)Lcoil3/request/ImageRequest$Builder;",
                |vm, a| {
                    set(vm, a[0], "listener", a[1]);
                    Ok(a[0])
                },
            ),
            ("build", "()Lcoil3/request/ImageRequest;", |vm, a| {
                let request = allocate(vm, REQUEST)?;
                for key in ["data", "listener", "target"] {
                    let value = get(vm, a[0], key);
                    set(vm, request, key, value);
                }
                Ok(request)
            }),
        ],
    )?;
    register(
        vm,
        REQUEST,
        "getData",
        "()Ljava/lang/Object;",
        true,
        |vm, a| Ok(get(vm, a[0], "data")),
    )?;
    register(vm,"Lcoil3/request/ImageRequests_androidKt;","target","(Lcoil3/request/ImageRequest$Builder;Landroid/widget/ImageView;)Lcoil3/request/ImageRequest$Builder;",false,|vm,a|{
        set(vm,a[0],"target",a[1]);Ok(a[0])
    })?;
    vm.define_host_class("Lcoil3/network/NetworkHeaders;")
        .map_err(|e| e.to_string())?;
    register_methods(
        vm,
        "Lcoil3/network/NetworkHeaders$Builder;",
        true,
        &[
            ("<init>", "()V", noop),
            (
                "set",
                "(Ljava/lang/String;Ljava/lang/String;)Lcoil3/network/NetworkHeaders$Builder;",
                |_, a| Ok(a[0]),
            ),
            ("build", "()Lcoil3/network/NetworkHeaders;", |vm, _| {
                allocate(vm, "Lcoil3/network/NetworkHeaders;")
            }),
        ],
    )?;
    register(vm,"Lcoil3/network/ImageRequestsKt;","httpHeaders","(Lcoil3/request/ImageRequest$Builder;Lcoil3/network/NetworkHeaders;)Lcoil3/request/ImageRequest$Builder;",false,|_,a|Ok(a[0]))
}

#[test]
fn headless_decoration_cancels_the_original_request_and_returns_disposed() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install(&mut vm).unwrap();
    let class = "Lcoil3/request/ImageRequest$Listener;";
    register(
        &mut vm,
        class,
        "onCancel",
        "(Lcoil3/request/ImageRequest;)V",
        true,
        |vm, a| {
            set(vm, a[0], "cancelled", a[1]);
            Ok(JValue::Null)
        },
    )
    .unwrap();
    let listener = new(&mut vm, class).unwrap();
    let builder = new(&mut vm, BUILDER).unwrap();
    invoke(
        &mut vm,
        builder,
        "listener",
        "(Lcoil3/request/ImageRequest$Listener;)Lcoil3/request/ImageRequest$Builder;",
        vec![listener],
    )
    .unwrap();
    let request = vm
        .invoke_virtual(builder, "build", "()Lcoil3/request/ImageRequest;")
        .unwrap();
    let loader = new(&mut vm, LOADER).unwrap();
    let disposable = invoke(
        &mut vm,
        loader,
        "enqueue",
        "(Lcoil3/request/ImageRequest;)Lcoil3/request/Disposable;",
        vec![request],
    )
    .unwrap();
    assert_eq!(get(&vm, listener, "cancelled"), request);
    assert_eq!(
        vm.invoke_virtual(disposable, "isDisposed", "()Z").unwrap(),
        JValue::Int(1)
    );
}
