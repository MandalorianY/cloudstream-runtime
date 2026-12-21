//! Guest accessibility metadata for headless settings controls.
use super::*;

const ACTION: &str =
    "Landroidx/core/view/accessibility/AccessibilityNodeInfoCompat$AccessibilityActionCompat;";
const LONG_CLICK: i32 = 32;

pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    let view = "Landroid/view/View;";
    let cid = vm.define_host_class(ACTION).map_err(|e| e.to_string())?;
    let key = (vm.intern("ACTION_LONG_CLICK"), vm.intern(ACTION));
    if !vm.classes[cid as usize].static_fields.contains_key(&key) {
        let action = allocate(vm, ACTION).map_err(|e| format!("{e:?}"))?;
        set(vm, action, "actionId", JValue::Int(LONG_CLICK));
        let class = &mut vm.classes[cid as usize];
        class
            .static_fields
            .insert(key, (cid, class.statics.len() as u32));
        class.statics.push(action);
        class.statics_lazy.push(None);
    }
    vm.define_host_class("Landroidx/core/view/accessibility/AccessibilityViewCommand;")
        .map_err(|e| e.to_string())?;
    register(vm, "Landroidx/core/view/ViewCompat;", "replaceAccessibilityAction",
        "(Landroid/view/View;Landroidx/core/view/accessibility/AccessibilityNodeInfoCompat$AccessibilityActionCompat;Ljava/lang/CharSequence;Landroidx/core/view/accessibility/AccessibilityViewCommand;)V", false, |vm,a|{
        if get(vm,a[1],"actionId")!=JValue::Int(LONG_CLICK){return Err(failure(vm,"unsupported accessibility action"));}
        set(vm,a[0],"longActionLabel",a[2]);
        set(vm,a[0],"longActionCommand",a[3]);
        Ok(JValue::Null)
    })?;
    let info = "Landroid/view/accessibility/AccessibilityNodeInfo;";
    register_methods(
        vm,
        "Landroid/view/View$AccessibilityDelegate;",
        true,
        &[
            ("<init>", "()V", noop),
            (
                "onInitializeAccessibilityNodeInfo",
                "(Landroid/view/View;Landroid/view/accessibility/AccessibilityNodeInfo;)V",
                |vm, a| {
                    let description = get(vm, a[1], "contentDescription");
                    set(vm, a[2], "contentDescription", description);
                    Ok(JValue::Null)
                },
            ),
        ],
    )?;
    for owner in [view, info] {
        register_methods(
            vm,
            owner,
            true,
            &[
                (
                    "setContentDescription",
                    "(Ljava/lang/CharSequence;)V",
                    |vm, a| {
                        set(vm, a[0], "contentDescription", a[1]);
                        Ok(JValue::Null)
                    },
                ),
                (
                    "getContentDescription",
                    "()Ljava/lang/CharSequence;",
                    |vm, a| Ok(get(vm, a[0], "contentDescription")),
                ),
                (
                    "setStateDescription",
                    "(Ljava/lang/CharSequence;)V",
                    |vm, a| {
                        set(vm, a[0], "stateDescription", a[1]);
                        Ok(JValue::Null)
                    },
                ),
                (
                    "getStateDescription",
                    "()Ljava/lang/CharSequence;",
                    |vm, a| Ok(get(vm, a[0], "stateDescription")),
                ),
            ],
        )?;
    }
    register_methods(
        vm,
        view,
        true,
        &[
            (
                "setAccessibilityDelegate",
                "(Landroid/view/View$AccessibilityDelegate;)V",
                |vm, a| {
                    set(vm, a[0], "accessibilityDelegate", a[1]);
                    Ok(JValue::Null)
                },
            ),
            (
                "getAccessibilityDelegate",
                "()Landroid/view/View$AccessibilityDelegate;",
                |vm, a| Ok(get(vm, a[0], "accessibilityDelegate")),
            ),
            (
                "performAccessibilityAction",
                "(ILandroid/os/Bundle;)Z",
                |vm, a| {
                    if a[1] != JValue::Int(LONG_CLICK) {
                        return Ok(JValue::Int(0));
                    }
                    let command = get(vm, a[0], "longActionCommand");
                    if command.is_null_ref() {
                        return invoke(vm, a[0], "performLongClick", "()Z", vec![]);
                    }
                    invoke(vm,command,"perform","(Landroid/view/View;Landroidx/core/view/accessibility/AccessibilityViewCommand$CommandArguments;)Z",vec![a[0],JValue::Null])
                },
            ),
        ],
    )
}

#[test]
fn delegate_initializes_description_from_the_target_view() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    super::super::install(&mut vm).unwrap();
    let view = new(&mut vm, "Landroid/widget/LinearLayout;").unwrap();
    let delegate = new(&mut vm, "Landroid/view/View$AccessibilityDelegate;").unwrap();
    let info = new(
        &mut vm,
        "Landroid/view/accessibility/AccessibilityNodeInfo;",
    )
    .unwrap();
    let label = vm.alloc_string("Restore defaults");
    invoke(
        &mut vm,
        view,
        "setContentDescription",
        "(Ljava/lang/CharSequence;)V",
        vec![label],
    )
    .unwrap();
    invoke(
        &mut vm,
        view,
        "setAccessibilityDelegate",
        "(Landroid/view/View$AccessibilityDelegate;)V",
        vec![delegate],
    )
    .unwrap();
    let current = vm
        .invoke_virtual(
            view,
            "getAccessibilityDelegate",
            "()Landroid/view/View$AccessibilityDelegate;",
        )
        .unwrap();
    invoke(
        &mut vm,
        current,
        "onInitializeAccessibilityNodeInfo",
        "(Landroid/view/View;Landroid/view/accessibility/AccessibilityNodeInfo;)V",
        vec![view, info],
    )
    .unwrap();
    assert_eq!(
        vm.invoke_virtual(info, "getContentDescription", "()Ljava/lang/CharSequence;")
            .unwrap(),
        label
    );
}
