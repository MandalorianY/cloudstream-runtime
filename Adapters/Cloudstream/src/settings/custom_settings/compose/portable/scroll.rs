//! No measured viewport exists in the headless host. As before the first
//! Android layout, the scroll offset is bounded below by zero only.
use super::*;
const STATE: &str = "Landroidx/compose/foundation/ScrollState;";
fn initialize(vm: &mut Vm, a: &[JValue]) -> R {
    let source = interactions::create(vm, &[])?;
    set(vm, a[0], "interactionSource", source);
    set(vm, a[0], "offset", a[1]);
    Ok(JValue::Null)
}
fn remember(vm: &mut Vm, a: &[JValue]) -> R {
    slots::remember(vm, a[1], "scroll", |vm| {
        let state = opaque(vm, STATE)?;
        let initial = if a[3].as_int() & 1 == 0 {
            a[0]
        } else {
            JValue::Int(0)
        };
        initialize(vm, &[state, initial])?;
        Ok(state)
    })
}
fn scroll_to(vm: &mut Vm, a: &[JValue]) -> R {
    let old = get(vm, a[0], "offset").as_int();
    let next = a[1].as_int().max(0);
    set(vm, a[0], "offset", JValue::Int(next));
    vm.invoke_static(
        "Ljava/lang/Float;",
        "valueOf",
        "(F)Ljava/lang/Float;",
        vec![JValue::Float(next as f32 - old as f32)],
    )
    .map_err(NatErr::Fatal)
}

pub(super) fn binding(class: &str, name: &str, sig: &str) -> Option<Binding> {
    Some(match (class,name,sig){
        ("foundation/ScrollKt;","rememberScrollState","(ILandroidx/compose/runtime/Composer;II)Landroidx/compose/foundation/ScrollState;")=>(false,remember),
        ("foundation/ScrollKt;","verticalScroll$default"|"horizontalScroll$default","(Landroidx/compose/ui/Modifier;Landroidx/compose/foundation/ScrollState;ZLandroidx/compose/foundation/gestures/FlingBehavior;ZILjava/lang/Object;)Landroidx/compose/ui/Modifier;")=>(false,dispatch),
        ("foundation/ScrollState;","<init>","(I)V")=>(true,initialize),
        ("foundation/ScrollState;","getValue","()I")=>(true,|vm,a|Ok(get(vm,a[0],"offset"))),
        ("foundation/ScrollState;","getInteractionSource","()Landroidx/compose/foundation/interaction/InteractionSource;")=>(true,|vm,a|Ok(get(vm,a[0],"interactionSource"))),
        ("foundation/ScrollState;","scrollTo","(ILkotlin/coroutines/Continuation;)Ljava/lang/Object;")=>(true,scroll_to),
        _=>return None,
    })
}
