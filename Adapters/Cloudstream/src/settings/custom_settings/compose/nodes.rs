//! Compose compiler node protocol. Slot identity survives a rebuild, while the
//! renderer-neutral view emitted for a node belongs only to the current pass.
use super::*;

const NODE: &str = "Landroidx/compose/ui/node/ComposeUiNode;";
const COMPANION: &str = "ui/node/ComposeUiNode$Companion;";
const APPLIER: &str = "Landroidx/compose/runtime/Applier;";
const SCOPE: &str = "Landroidx/compose/runtime/ScopeUpdateScope;";
const LOCALS: &str = "Landroidx/compose/runtime/CompositionLocalMap;";
pub(super) const BACK: &str = "Landroidx/activity/compose/BackHandlerKt;";

pub(super) fn available(class: &str) -> bool {
    matches!(
        class,
        COMPANION
            | "ui/node/ComposeUiNode;"
            | "runtime/Applier;"
            | "runtime/CompositionLocalMap;"
            | "runtime/Updater;"
            | "runtime/ScopeUpdateScope;"
            | "runtime/ComposablesKt;"
            | "runtime/ComposerKt;"
    )
}

type Binding = (bool, NativeFn);
pub(super) fn binding(class: &str, name: &str, sig: &str) -> Option<Binding> {
    match (class,name,sig){
      (BACK,"BackHandler","(ZLkotlin/jvm/functions/Function0;Landroidx/compose/runtime/Composer;II)V")=>Some((false,back)),
      (COMPANION,"getConstructor","()Lkotlin/jvm/functions/Function0;")=>Some((true,|vm,a|function(vm,a,"create",0))),
      (COMPANION,"getApplyOnDeactivatedNodeAssertion","()Lkotlin/jvm/functions/Function1;")=>Some((true,|vm,a|function(vm,a,"assert",1))),
      (COMPANION,"getSetModifier"|"getSetResolvedCompositionLocals"|"getSetMeasurePolicy"|"getSetCompositeKeyHash","()Lkotlin/jvm/functions/Function2;")=>Some((true,|vm,a|{
        let (_,name,_) =vm.native_method().ok_or_else(||failure(vm,"missing node setter"))?;
        let key=vm.str_of(name).to_string();
        function(vm,a,&key,2)
      })),
      ("runtime/Updater;","constructor-impl","(Landroidx/compose/runtime/Composer;)Landroidx/compose/runtime/Composer;")=>Some((false,|_,a|Ok(a[0]))),
      ("runtime/Updater;","set-impl","(Landroidx/compose/runtime/Composer;Ljava/lang/Object;Lkotlin/jvm/functions/Function2;)V")=>Some((false,update)),
      ("runtime/Updater;","reconcile-impl","(Landroidx/compose/runtime/Composer;Lkotlin/jvm/functions/Function1;)V")=>Some((false,update)),
      ("runtime/Composer;","createNode","(Lkotlin/jvm/functions/Function0;)V")|
      ("runtime/Composer;","useNode"|"skipToGroupEnd","()V")=>Some((true,dispatch)),
      ("runtime/Composer;","getApplier","()Landroidx/compose/runtime/Applier;")=>Some((true,applier)),
      ("runtime/Composer;","getCurrentCompositionLocalMap","()Landroidx/compose/runtime/CompositionLocalMap;")=>Some((true,locals)),
      ("runtime/ScopeUpdateScope;","updateScope","(Lkotlin/jvm/functions/Function2;)V")=>Some((true,|vm,a|{
        set(vm,a[0],"restart",a[1]);Ok(JValue::Null)
      })),
      ("runtime/ComposablesKt;","getCurrentCompositeKeyHashCode","(Landroidx/compose/runtime/Composer;I)J")=>Some((false,|vm,a|{
        let path=slots::path(vm,a[0]);
        let hash=path.bytes().fold(0_i64,|acc,b|acc.rotate_left(3)^i64::from(b));
        Ok(JValue::Long(hash))
      })),
      ("runtime/ComposablesKt;","invalidApplier","()V")=>Some((false,|vm,_|Err(failure(vm,"invalid Compose applier")))),
      ("runtime/ComposerKt;","sourceInformation","(Landroidx/compose/runtime/Composer;Ljava/lang/String;)V")=>Some((false,|vm,a|{
        set(vm,get(vm,a[0],"parent"),"source",a[1]);Ok(JValue::Null)
      })),
      ("runtime/ComposerKt;","sourceInformationMarkerStart","(Landroidx/compose/runtime/Composer;ILjava/lang/String;)V")=>Some((false,|vm,a|{
        let mut stack=list(vm,get(vm,a[0],"markers"));
        if stack.len()>=256{return Err(failure(vm,"too many composition markers"))}
        stack.push(a[2]);
        let stack=slots::list_value(vm,stack)?;
        set(vm,a[0],"markers",stack);Ok(JValue::Null)
      })),
      ("runtime/ComposerKt;","sourceInformationMarkerEnd","(Landroidx/compose/runtime/Composer;)V")=>Some((false,|vm,a|{
        let mut stack=list(vm,get(vm,a[0],"markers"));
        stack.pop();
        let stack=slots::list_value(vm,stack)?;
        set(vm,a[0],"markers",stack);Ok(JValue::Null)
      })),
      ("runtime/ComposerKt;","traceEventStart","(IIILjava/lang/String;)V")=>Some((false,|vm,a|{
         let c=composer(vm)?;
         let mut stack=list(vm,get(vm,c,"traces"));
         if stack.len()>=256{return Err(failure(vm,"too many trace events"))}
         stack.push(a[3]);
         let stack=slots::list_value(vm,stack)?;
         set(vm,c,"traces",stack);Ok(JValue::Null)
      })),
      ("runtime/ComposerKt;","traceEventEnd","()V")=>Some((false,|vm,_|{
         let c=composer(vm)?;
         let mut stack=list(vm,get(vm,c,"traces"));
         stack.pop();
         let stack=slots::list_value(vm,stack)?;
         set(vm,c,"traces",stack);Ok(JValue::Null)
      })),
      ("runtime/ComposerKt;","isTraceInProgress","()Z")=>Some((false,|_,_|Ok(JValue::Int(0)))),
      _=>None,
    }
}
fn back(vm: &mut Vm, a: &[JValue]) -> R {
    if a[0].truthy() || a[4].as_int() & 1 != 0 {
        let view = get(vm, a[2], "view");
        let dialog = get(vm, view, "composeDialog");
        let target = if dialog.is_null_ref() { view } else { dialog };
        set(vm, target, "backHandler", a[1]);
    }
    Ok(JValue::Null)
}
fn function(vm: &mut Vm, a: &[JValue], key: &str, arity: usize) -> R {
    let existing = get(vm, a[0], key);
    if !existing.is_null_ref() {
        return Ok(existing);
    }
    let ty = format!("Lapp/cloudstream/ComposeNodeFunction{arity};");
    let interface = vm
        .define_host_class(&format!("Lkotlin/jvm/functions/Function{arity};"))
        .map_err(NatErr::Fatal)?;
    let id = vm.define_host_class(&ty).map_err(NatErr::Fatal)? as usize;
    if !vm.classes[id].interfaces.contains(&interface) {
        vm.classes[id].interfaces.push(interface);
        let sig = format!("({})Ljava/lang/Object;", "Ljava/lang/Object;".repeat(arity));
        vm.register_platform_method(&ty, "invoke", &sig, true, invoke_node)
            .map_err(NatErr::Fatal)?;
    }
    let f = opaque(vm, &ty)?;
    string(vm, f, "nodeAction", key);
    set(vm, a[0], key, f);
    Ok(f)
}
fn invoke_node(vm: &mut Vm, a: &[JValue]) -> R {
    let key = text(vm, get(vm, a[0], "nodeAction"));
    if key == "create" {
        return opaque(vm, NODE);
    }
    let group = get(vm, a[1], "group");
    if group.is_null_ref() {
        return Err(failure(vm, "detached Compose node"));
    }
    if key != "assert" {
        set(vm, a[1], &key, a[2]);
        set(vm, group, &key, a[2]);
        if key == "getSetMeasurePolicy" || key == "getSetModifier" {
            apply(vm, group, a[2]);
        }
    }
    Ok(JValue::Null)
}
pub(super) fn apply(vm: &mut Vm, parent: JValue, value: JValue) {
    for key in runtime::CONTROL_PROPERTIES {
        let property = get(vm, value, key);
        if property != JValue::Null {
            set(vm, parent, key, property)
        }
    }
}
fn update(vm: &mut Vm, a: &[JValue]) -> R {
    let parent = get(vm, a[0], "parent");
    let node = get(vm, parent, "composeNode");
    let args = if a.len() == 3 {
        vec![node, a[1]]
    } else {
        vec![node]
    };
    callback(vm, a[a.len() - 1], args)?;
    Ok(JValue::Null)
}
fn applier(vm: &mut Vm, a: &[JValue]) -> R {
    let mut value = get(vm, a[0], "applier");
    if value.is_null_ref() {
        value = opaque(vm, APPLIER)?;
        set(vm, a[0], "applier", value);
        set(vm, value, "composer", a[0]);
    }
    Ok(value)
}
fn locals(vm: &mut Vm, a: &[JValue]) -> R {
    let value = opaque(vm, LOCALS)?;
    set(vm, value, "values", get(vm, a[0], "locals"));
    Ok(value)
}
pub(super) fn restart(vm: &mut Vm, c: JValue) -> R {
    let scope = slots::remember(vm, c, "restart", |vm| opaque(vm, SCOPE))?;
    slots::end(vm, c)?;
    Ok(scope)
}
pub(super) fn start(vm: &mut Vm, c: JValue) -> R {
    let slot = slots::remember(vm, c, "node", |vm| opaque(vm, "Ljava/lang/Object;"))?;
    let group = node_value(vm, "Landroid/view/View;")?;
    string(vm, group, "kind", "group");
    set(vm, group, "composeView", get(vm, c, "view"));
    set(vm, group, "nodeSlot", slot);
    set(vm, group, "orientation", JValue::Int(1));
    let parent = get(vm, c, "parent");
    add(vm, parent, group)?;
    set(vm, group, "composeParent", parent);
    set(vm, c, "parent", group);
    Ok(JValue::Null)
}
pub(super) fn attach(vm: &mut Vm, a: &[JValue]) -> R {
    let group = get(vm, a[0], "parent");
    let slot = get(vm, group, "nodeSlot");
    if slot.is_null_ref() {
        return Err(failure(vm, "missing node group"));
    }
    let node = if let Some(&factory) = a.get(1) {
        let value = callback(vm, factory, vec![])?;
        set(vm, slot, "node", value);
        value
    } else {
        get(vm, slot, "node")
    };
    if node.is_null_ref() {
        return Err(failure(vm, "missing reusable node"));
    }
    set(vm, group, "composeNode", node);
    set(vm, node, "group", group);
    Ok(JValue::Null)
}
