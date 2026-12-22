//! Only a host-provisioned private folder is available without a system picker.
use super::*;

const LAUNCHER: &str = "Landroidx/activity/result/ActivityResultLauncher;";
const FRAGMENT: &str = "Landroidx/fragment/app/Fragment;";
const REGISTER: &str = "(Landroidx/activity/result/contract/ActivityResultContract;Landroidx/activity/result/ActivityResultCallback;)Landroidx/activity/result/ActivityResultLauncher;";

pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    let contract = vm
        .define_host_class("Landroidx/activity/result/contract/ActivityResultContract;")
        .map_err(|e| e.to_string())?;
    vm.define_host_class("Landroidx/activity/result/ActivityResultCallback;")
        .map_err(|e| e.to_string())?;
    for (name, signature) in [
        (
            "Landroidx/activity/result/contract/ActivityResultContracts$OpenDocumentTree;",
            "()V",
        ),
        (
            "Landroidx/activity/result/contract/ActivityResultContracts$OpenDocument;",
            "()V",
        ),
        (
            "Landroidx/activity/result/contract/ActivityResultContracts$CreateDocument;",
            "(Ljava/lang/String;)V",
        ),
    ] {
        let class = vm.define_host_class(name).map_err(|e| e.to_string())?;
        vm.classes[class as usize].superclass = Some(contract);
        register(vm, name, "<init>", signature, true, |vm, a| {
            if let Some(&mime) = a.get(1) {
                set(vm, a[0], "mime", mime);
            }
            Ok(JValue::Null)
        })?;
    }
    register(
        vm,
        FRAGMENT,
        "registerForActivityResult",
        REGISTER,
        true,
        |vm, a| {
            let launcher = allocate(vm, LAUNCHER)?;
            set(vm, launcher, "contract", a[1]);
            set(vm, launcher, "callback", a[2]);
            Ok(launcher)
        },
    )?;
    register(
        vm,
        LAUNCHER,
        "launch",
        "(Ljava/lang/Object;)V",
        true,
        |vm, a| {
            let contract = get(vm, a[0], "contract");
            if let JValue::Obj(id) = contract {
                let class = vm.arena.objects[id as usize].class;
                if vm.str_of(vm.classes[class as usize].descriptor) ==
                    "Landroidx/activity/result/contract/ActivityResultContracts$OpenDocumentTree;" {
                    let callback = get(vm, a[0], "callback");
                    let uri = vm.private_document_tree()?;
                    if !uri.is_null_ref() {
                        return invoke(vm, callback, "onActivityResult", "(Ljava/lang/Object;)V", vec![uri]);
                    }
                }
            }
            Err(NatErr::Throw(vm.throwable_of(
                "Landroid/content/ActivityNotFoundException;",
                "No system activity launcher in headless settings",
            )))
        },
    )
}

#[test]
fn document_registration_does_not_grant_file_access() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install(&mut vm).unwrap();
    let fragment = new(&mut vm, FRAGMENT).unwrap();
    let contract = new(
        &mut vm,
        "Landroidx/activity/result/contract/ActivityResultContracts$OpenDocumentTree;",
    )
    .unwrap();
    let callback = new(&mut vm, "Landroidx/activity/result/ActivityResultCallback;").unwrap();
    let launcher = invoke(
        &mut vm,
        fragment,
        "registerForActivityResult",
        REGISTER,
        vec![contract, callback],
    )
    .unwrap();
    assert_eq!(get(&vm, launcher, "callback"), callback);
    let Err(NatErr::Throw(id)) = invoke(
        &mut vm,
        launcher,
        "launch",
        "(Ljava/lang/Object;)V",
        vec![JValue::Null],
    ) else {
        panic!("expected a missing activity")
    };
    let class = vm.arena.objects[id as usize].class;
    assert_eq!(
        vm.str_of(vm.classes[class as usize].descriptor),
        "Landroid/content/ActivityNotFoundException;"
    );
}
