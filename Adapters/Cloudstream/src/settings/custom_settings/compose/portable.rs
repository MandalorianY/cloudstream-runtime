//! Compose values available during plugin load, discovery and settings. There is
//! no settings host during discovery. Only explicitly implemented signatures
//! below are linkable there; never route an unknown member to a neutral result.
use super::*;

pub(super) mod controls;
mod dimensions;
mod graphics;
mod input;
mod interactions;
mod layout;
mod palettes;
mod scopes;
mod scroll;
mod theme;
mod units;

pub(super) fn available(class: &str) -> bool {
    if class == nodes::BACK {
        return true;
    }
    let Some(class) = class.strip_prefix("Landroidx/compose/") else {
        return false;
    };
    matches!(
        class,
        "runtime/SnapshotStateKt;"
            | "runtime/SnapshotMutationPolicy;"
            | "runtime/MutableState;"
            | "runtime/State;"
            | "runtime/snapshots/SnapshotStateList;"
            | "runtime/CompositionLocal;"
            | "runtime/ProvidableCompositionLocal;"
            | "runtime/CompositionLocalKt;"
            | "runtime/ProvidedValue;"
            | "runtime/internal/ComposableLambda;"
            | "runtime/internal/ComposableLambdaKt;"
    ) || input::available(class)
        || interactions::available(class)
        || layout::available(class)
        || nodes::available(class)
        || palettes::available(class)
        || controls::available(class)
        || theme::available(class)
        || scopes::available(class)
        || graphics::available(class)
        || dimensions::available(class)
        || matches!(class, "material3/Typography;" | "ui/text/TextStyle;")
}

type Binding = (bool, NativeFn);

pub(super) fn binding(class: &str, name: &str, sig: &str) -> Option<Binding> {
    if class == nodes::BACK {
        return nodes::binding(class, name, sig);
    }
    let class = class.strip_prefix("Landroidx/compose/")?;
    if let Some(b) = nodes::binding(class, name, sig) {
        return Some(b);
    }
    if matches!(
        class,
        "ui/input/key/Key;"
            | "ui/input/key/KeyEvent;"
            | "ui/input/key/KeyEventType;"
            | "ui/focus/FocusDirection;"
            | "ui/graphics/Color;"
            | "ui/text/style/TextAlign;"
            | "ui/text/font/FontStyle;"
            | "ui/text/input/KeyboardType;"
    ) {
        let repr = match class {
            "ui/input/key/Key;" | "ui/graphics/Color;" => "J",
            "ui/input/key/KeyEvent;" => "Landroid/view/KeyEvent;",
            _ => "I",
        };
        match name {
            "box-impl" if sig == format!("({repr})Landroidx/compose/{class}") => {
                return Some((false, dispatch))
            }
            "unbox-impl" if sig == format!("(){repr}") => return Some((true, dispatch)),
            "equals-impl0" if sig == format!("({repr}{repr})Z") => {
                return Some((false, |_, a| Ok(JValue::Int(i32::from(a[0] == a[1])))))
            }
            _ => {}
        }
    }
    if let Some(b) = controls::binding(class, name, sig)
        .or_else(|| palettes::binding(class, name, sig))
        .or_else(|| theme::binding(class, name, sig))
        .or_else(|| scopes::binding(class, name, sig))
        .or_else(|| dimensions::binding(class, name, sig))
        .or_else(|| typography::binding(class, name, sig))
    {
        return Some(b);
    }
    let instance=match (class,name,sig) {
        ("runtime/internal/ComposableLambdaKt;","rememberComposableLambda","(IZLjava/lang/Object;Landroidx/compose/runtime/Composer;I)Landroidx/compose/runtime/internal/ComposableLambda;")=>return Some((false,remember_lambda)),
        ("runtime/SnapshotStateKt;","mutableStateOf$default","(Ljava/lang/Object;Landroidx/compose/runtime/SnapshotMutationPolicy;ILjava/lang/Object;)Landroidx/compose/runtime/MutableState;") |
        ("runtime/SnapshotStateKt;","mutableStateListOf","()Landroidx/compose/runtime/snapshots/SnapshotStateList;") |
        ("runtime/CompositionLocalKt;","CompositionLocalProvider","(Landroidx/compose/runtime/ProvidedValue;Lkotlin/jvm/functions/Function2;Landroidx/compose/runtime/Composer;I)V") |
        ("runtime/CompositionLocalKt;","compositionLocalOf$default","(Landroidx/compose/runtime/SnapshotMutationPolicy;Lkotlin/jvm/functions/Function0;ILjava/lang/Object;)Landroidx/compose/runtime/ProvidableCompositionLocal;") |
        ("runtime/internal/ComposableLambdaKt;","composableLambdaInstance","(IZLjava/lang/Object;)Landroidx/compose/runtime/internal/ComposableLambda;") => false,
        ("runtime/MutableState;"|"runtime/State;","getValue","()Ljava/lang/Object;") |
        ("runtime/MutableState;","setValue","(Ljava/lang/Object;)V") |
        ("runtime/ProvidableCompositionLocal;","provides","(Ljava/lang/Object;)Landroidx/compose/runtime/ProvidedValue;")=>true,
        _=>return graphics::binding(class,name,sig).or_else(||input::binding(class,name,sig)).or_else(||interactions::binding(class,name,sig)).or_else(||layout::binding(class,name,sig)).or_else(||units::binding(class,name,sig)).or_else(||scroll::binding(class,name,sig)),
    };
    Some((instance, dispatch))
}

pub(super) fn press(vm: &mut Vm, source: JValue, action: impl FnOnce(&mut Vm) -> R) -> R {
    interactions::press(vm, source, action)
}

pub(super) const LAMBDA: &str = "Landroidx/compose/runtime/internal/ComposableLambda;";
pub(super) fn install_lambda(vm: &mut Vm) -> Result<(), String> {
    let class = vm.define_host_class(LAMBDA).map_err(|e| e.to_string())?;
    for arity in 2..=11 {
        let interface = vm
            .define_host_class(&format!("Lkotlin/jvm/functions/Function{arity};"))
            .map_err(|e| e.to_string())?;
        vm.classes[class as usize].interfaces.push(interface);
        let sig = format!("({})Ljava/lang/Object;", "Ljava/lang/Object;".repeat(arity));
        vm.register_platform_method(LAMBDA, "invoke", &sig, true, |vm, a| {
            callback(vm, get(vm, a[0], "block"), a[1..].to_vec())
        })
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}
fn remember_lambda(vm: &mut Vm, a: &[JValue]) -> R {
    let key = format!("lambda:{}", a[0].as_int());
    let lambda = slots::remember(vm, a[3], &key, |vm| opaque(vm, LAMBDA))?;
    set(vm, lambda, "block", a[2]);
    Ok(lambda)
}
