//! Per-VM plain text clipboard. Never touches the OS or another package's VM.
use super::widget_state::{read, store};
use crate::vm::native::*;
const MANAGER: &str = "Landroid/content/ClipboardManager;";
const CLIP: &str = "Landroid/content/ClipData;";
const ITEM: &str = "Landroid/content/ClipData$Item;";

pub(super) fn service(vm: &mut Vm) -> R {
    let owner = super::application_context(vm, &[])?;
    let value = read(vm, &[owner], "clipboard")?;
    if !value.is_null_ref() {
        return Ok(value);
    }
    let manager = alloc(vm, MANAGER, Native::Opaque)?;
    store(vm, &[owner, manager], "clipboard")?;
    Ok(manager)
}

fn plain(vm: &mut Vm, a: &[JValue]) -> R {
    let item = alloc(vm, ITEM, Native::Opaque)?;
    store(vm, &[item, a[1]], "text")?;
    let clip = alloc(vm, CLIP, Native::Opaque)?;
    store(vm, &[clip, a[0]], "label")?;
    store(vm, &[clip, item], "item")?;
    Ok(clip)
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    [CLIP]
        static "newPlainText" "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;" => plain;
        instance "getItemCount" "()I" => |vm, a| Ok(JValue::Int(
            (!read(vm, a, "item")?.is_null_ref()).into()
        ));
        instance "getItemAt" "(I)Landroid/content/ClipData$Item;" => |vm, a| {
            let item = read(vm, a, "item")?;
            if a[1].as_int() != 0 || item.is_null_ref() {
                return Err(ioobe(vm, a[1].as_int()));
            }
            Ok(item)
        };
    [ITEM]
        instance "getText" "()Ljava/lang/CharSequence;" => |vm, a| read(vm, a, "text");
        instance "coerceToText" "(Landroid/content/Context;)Ljava/lang/CharSequence;" => |vm, a| {
            let text = read(vm, a, "text")?;
            Ok(if text.is_null_ref() {
                vm.alloc_string("")
            } else {
                text
            })
        };
    [MANAGER]
        instance "getPrimaryClip" "()Landroid/content/ClipData;" => |vm, a| read(vm, a, "primary");
        instance "setPrimaryClip" "(Landroid/content/ClipData;)V" => |vm, a| {
            if a[1].is_null_ref() {
                return Err(npe(vm));
            }
            store(vm, a, "primary")
        };
        instance "clearPrimaryClip" "()V" => |vm, a| store(
            vm,
            &[a[0], JValue::Null],
            "primary"
        );
        instance "hasPrimaryClip" "()Z" => |vm, a| Ok(
            JValue::Int((!read(vm, a, "primary")?.is_null_ref()).into())
        );
};

#[test]
fn clipboard_is_local_to_a_guest() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let manager = service(&mut vm).unwrap();
    let text = vm.alloc_string("example");
    let clip = plain(&mut vm, &[JValue::Null, text]).unwrap();
    vm.invoke_virtual_args(
        manager,
        "setPrimaryClip",
        "(Landroid/content/ClipData;)V",
        vec![clip],
    )
    .unwrap();
    assert_eq!(service(&mut vm).unwrap(), manager);
    let item = vm
        .invoke_virtual_args(
            clip,
            "getItemAt",
            "(I)Landroid/content/ClipData$Item;",
            vec![JValue::Int(0)],
        )
        .unwrap();
    assert_eq!(read(&mut vm, &[item], "text").unwrap(), text);
    let mut other = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let separate = service(&mut other).unwrap();
    assert!(read(&mut other, &[separate], "primary")
        .unwrap()
        .is_null_ref());
}
