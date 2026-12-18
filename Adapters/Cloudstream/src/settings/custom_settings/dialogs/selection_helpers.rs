//! Cloudstream SDK selection and text-input helper adapters.
use super::*;

fn helper_single(vm: &mut Vm, a: &[JValue]) -> R {
    let dialog = new(vm, "Landroid/app/Dialog;")?;
    set(vm, dialog, "text", a[4]);
    for (i, label) in list(vm, a[2]).into_iter().enumerate() {
        let b = new(vm, "Landroid/widget/Button;")?;
        set(vm, b, "text", label);
        string(vm, b, "kind", "button");
        string(vm, b, "mode", "single");
        set(vm, b, "callback", a[7]);
        set(vm, b, "dialog", dialog);
        set(vm, b, "which", JValue::Int(i as i32));
        add(vm, dialog, b)?;
    }
    screen(vm, dialog)?;
    Ok(JValue::Null)
}
fn helper_multiple(vm: &mut Vm, a: &[JValue]) -> R {
    let dialog = new(vm, "Landroid/app/Dialog;")?;
    set(vm, dialog, "text", a[4]);
    let selected = list(vm, a[3])
        .into_iter()
        .filter_map(|v| match v {
            JValue::Obj(id) => match vm.arena.objects[id as usize].native {
                Some(Native::IntBox(i)) => Some(i),
                _ => None,
            },
            _ => None,
        })
        .collect::<Vec<_>>();
    for (i, label) in list(vm, a[2]).into_iter().enumerate() {
        let b = new(vm, "Landroid/widget/CheckBox;")?;
        set(vm, b, "text", label);
        string(vm, b, "kind", "toggle");
        set(
            vm,
            b,
            "checked",
            JValue::Int(i32::from(selected.contains(&(i as i32)))),
        );
        add(vm, dialog, b)?;
    }
    let b = new(vm, "Landroid/widget/Button;")?;
    string(vm, b, "text", "Apply");
    string(vm, b, "kind", "button");
    string(vm, b, "mode", "multiple");
    set(vm, b, "callback", a[6]);
    set(vm, b, "dialog", dialog);
    add(vm, dialog, b)?;
    screen(vm, dialog)?;
    Ok(JValue::Null)
}
fn helper_input(vm: &mut Vm, a: &[JValue]) -> R {
    let dialog = new(vm, "Landroid/app/Dialog;")?;
    set(vm, dialog, "text", a[2]);
    let input = new(vm, "Landroid/widget/EditText;")?;
    string(vm, input, "kind", "text");
    set(vm, input, "text", a[3]);
    add(vm, dialog, input)?;
    let b = new(vm, "Landroid/widget/Button;")?;
    string(vm, b, "text", "Save");
    string(vm, b, "kind", "button");
    string(vm, b, "mode", "text");
    set(vm, b, "callback", a[6]);
    set(vm, b, "input", input);
    set(vm, b, "dialog", dialog);
    add(vm, dialog, b)?;
    screen(vm, dialog)?;
    Ok(JValue::Null)
}
pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    let helper = "Lcom/lagradost/cloudstream3/utils/SingleSelectionHelper;";
    register(vm,helper,"showDialog","(Landroid/app/Activity;Ljava/util/List;ILjava/lang/String;ZLkotlin/jvm/functions/Function0;Lkotlin/jvm/functions/Function1;)V",true,helper_single)?;
    register(vm,helper,"showMultiDialog","(Landroid/app/Activity;Ljava/util/List;Ljava/util/List;Ljava/lang/String;Lkotlin/jvm/functions/Function0;Lkotlin/jvm/functions/Function1;)V",true,helper_multiple)?;
    register(vm,helper,"showNginxTextInputDialog","(Landroid/app/Activity;Ljava/lang/String;Ljava/lang/String;Ljava/lang/Integer;Lkotlin/jvm/functions/Function0;Lkotlin/jvm/functions/Function1;)V",true,helper_input)?;
    Ok(())
}
