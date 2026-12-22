//! A source owns one no-replay stream; a press is paired with its own release
//! or cancellation, even when the guest handler fails.
use super::*;

const SOURCE: &str = "Landroidx/compose/foundation/interaction/MutableInteractionSource;";
const PRESS: &str = "Landroidx/compose/foundation/interaction/PressInteraction$Press;";
const RELEASE: &str = "Landroidx/compose/foundation/interaction/PressInteraction$Release;";
const CANCEL: &str = "Landroidx/compose/foundation/interaction/PressInteraction$Cancel;";

pub(super) fn available(class: &str) -> bool {
    matches!(
        class.strip_prefix("foundation/interaction/"),
        Some(
            "Interaction;"
                | "InteractionSource;"
                | "InteractionSourceKt;"
                | "MutableInteractionSource;"
                | "PressInteraction;"
                | "PressInteraction$Press;"
                | "PressInteraction$Release;"
                | "PressInteraction$Cancel;"
        )
    )
}

pub(super) fn binding(class: &str, name: &str, sig: &str) -> Option<Binding> {
    let class = class.strip_prefix("foundation/interaction/")?;
    Some(match (class, name, sig) {
        (
            "InteractionSourceKt;",
            "MutableInteractionSource",
            "()Landroidx/compose/foundation/interaction/MutableInteractionSource;",
        ) => (false, create),
        (
            "MutableInteractionSource;" | "InteractionSource;",
            "getInteractions",
            "()Lkotlinx/coroutines/flow/Flow;",
        ) => (true, |vm, a| Ok(get(vm, a[0], "interactions"))),
        (
            "MutableInteractionSource;",
            "tryEmit",
            "(Landroidx/compose/foundation/interaction/Interaction;)Z",
        ) => (true, emit),
        (
            "PressInteraction$Press;",
            "<init>",
            "(JLkotlin/jvm/internal/DefaultConstructorMarker;)V",
        )
        | (
            "PressInteraction$Release;" | "PressInteraction$Cancel;",
            "<init>",
            "(Landroidx/compose/foundation/interaction/PressInteraction$Press;)V",
        ) => (true, |vm, a| {
            set(vm, a[0], "value", a[1]);
            Ok(JValue::Null)
        }),
        ("PressInteraction$Press;", "getPressPosition-F1C5BW0", "()J")
        | (
            "PressInteraction$Release;" | "PressInteraction$Cancel;",
            "getPress",
            "()Landroidx/compose/foundation/interaction/PressInteraction$Press;",
        ) => (true, |vm, a| Ok(get(vm, a[0], "value"))),
        _ => return None,
    })
}

pub(super) fn create(vm: &mut Vm, _: &[JValue]) -> R {
    let ty = vm.intern("Lkotlinx/coroutines/channels/BufferOverflow;");
    let name = vm.intern("DROP_OLDEST");
    let overflow = vm
        .static_field_get(dexvm::vm::FieldRef {
            class_desc: ty,
            name,
            ty,
        })
        .map_err(NatErr::Fatal)?;
    let flow=vm.invoke_static("Lkotlinx/coroutines/flow/SharedFlowKt;","MutableSharedFlow","(IILkotlinx/coroutines/channels/BufferOverflow;)Lkotlinx/coroutines/flow/MutableSharedFlow;",vec![JValue::Int(0),JValue::Int(16),overflow]).map_err(NatErr::Fatal)?;
    let source = opaque(vm, SOURCE)?;
    set(vm, source, "interactions", flow);
    Ok(source)
}

fn emit(vm: &mut Vm, a: &[JValue]) -> R {
    let flow = get(vm, a[0], "interactions");
    if flow.is_null_ref() {
        return Err(failure(vm, "uninitialized interaction source"));
    }
    invoke(vm, flow, "tryEmit", "(Ljava/lang/Object;)Z", vec![a[1]])
}

pub(super) fn press(vm: &mut Vm, source: JValue, action: impl FnOnce(&mut Vm) -> R) -> R {
    if source.is_null_ref() {
        return action(vm);
    }
    let start = opaque(vm, PRESS)?;
    // A semantic action has no touch coordinates: Offset.Unspecified.
    set(vm, start, "value", JValue::Long(0x7fc000007fc00000));
    emit(vm, &[source, start])?;
    let result = action(vm);
    let end = opaque(vm, if result.is_ok() { RELEASE } else { CANCEL })?;
    set(vm, end, "value", start);
    let emitted = emit(vm, &[source, end]);
    let value = result?;
    emitted?;
    Ok(value)
}
