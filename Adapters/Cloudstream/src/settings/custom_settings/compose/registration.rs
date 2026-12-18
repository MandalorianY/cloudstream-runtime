use super::*;
use std::collections::BTreeSet;
fn platform(class: &str) -> bool {
    class.starts_with("Landroidx/compose/") || class.starts_with("Landroidx/activity/compose/")
}
pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    // Libraries remain ordinary SDK code. Only bridge platform references in
    // the extension's own DEX, so unrelated SDK screens add no memory overhead.
    let Some(dex) = vm.dexes.first().cloned() else {
        return Ok(());
    };
    let mut classes = BTreeSet::new();
    let mut methods = BTreeSet::new();
    let mut fields = BTreeSet::new();
    for id in 0..dex.types.len() {
        let class = dex.type_descriptor(id as u32);
        if platform(class) {
            classes.insert(class.to_string());
        }
    }
    if classes.is_empty() {
        return Ok(());
    }
    for method in dex.methods.iter() {
        let class = dex.type_descriptor(method.class);
        if !platform(class) {
            continue;
        }
        let proto = dex.protos.at(method.proto as usize);
        let signature = format!(
            "({}){}",
            proto
                .params
                .iter()
                .map(|id| dex.type_descriptor(*id))
                .collect::<String>(),
            dex.type_descriptor(proto.return_type)
        );
        methods.insert((
            class.to_string(),
            dex.strings[method.name as usize].to_string(),
            signature,
        ));
    }
    for field in dex.fields.iter() {
        let class = dex.type_descriptor(field.class);
        if platform(class) {
            fields.insert((
                class.to_string(),
                dex.strings[field.name as usize].to_string(),
                dex.type_descriptor(field.ty).to_string(),
            ));
        }
    }
    for class in &classes {
        vm.define_host_class(class).map_err(|e| e.to_string())?;
    }
    for (class, parent) in [
        ("Landroidx/compose/ui/text/input/PasswordVisualTransformation;", "Landroidx/compose/ui/text/input/VisualTransformation;"),
        ("Landroidx/compose/ui/graphics/SolidColor;", "Landroidx/compose/ui/graphics/Brush;"),
        ("Landroidx/compose/runtime/ProvidableCompositionLocal;", "Landroidx/compose/runtime/CompositionLocal;"),
        ("Landroidx/compose/foundation/shape/RoundedCornerShape;", "Landroidx/compose/ui/graphics/Shape;"),
        ("Landroidx/compose/foundation/shape/CornerBasedShape;", "Landroidx/compose/ui/graphics/Shape;"),
        ("Landroidx/compose/ui/platform/ViewCompositionStrategy$DisposeOnViewTreeLifecycleDestroyed;", "Landroidx/compose/ui/platform/ViewCompositionStrategy;"),
        ("Landroidx/compose/ui/Modifier$Companion;", "Landroidx/compose/ui/Modifier;"),
        ("Landroidx/compose/foundation/layout/ColumnScopeInstance;", "Landroidx/compose/foundation/layout/ColumnScope;"),
        ("Landroidx/compose/foundation/layout/RowScopeInstance;", "Landroidx/compose/foundation/layout/RowScope;"),
        ("Landroidx/compose/foundation/layout/BoxScopeInstance;", "Landroidx/compose/foundation/layout/BoxScope;"),
        ("Landroidx/compose/foundation/layout/Arrangement$HorizontalOrVertical;", "Landroidx/compose/foundation/layout/Arrangement$Horizontal;"),
        ("Landroidx/compose/foundation/layout/Arrangement$HorizontalOrVertical;", "Landroidx/compose/foundation/layout/Arrangement$Vertical;"),
        ("Landroidx/compose/ui/text/font/SystemFontFamily;", "Landroidx/compose/ui/text/font/FontFamily;"),
        ("Landroidx/compose/foundation/text/input/TextFieldLineLimits$SingleLine;", "Landroidx/compose/foundation/text/input/TextFieldLineLimits;"),
        ("Landroidx/compose/foundation/text/input/TextFieldLineLimits$MultiLine;", "Landroidx/compose/foundation/text/input/TextFieldLineLimits;"),
    ] {
        if !classes.contains(class) {
            continue;
        }
        let parent = vm.define_host_class(parent).map_err(|e| e.to_string())?;
        let class = vm.define_host_class(class).map_err(|e| e.to_string())?;
        vm.classes[class as usize].interfaces.push(parent);
    }
    for (class, name, signature) in methods {
        // Snapshot lists use the VM's complete collection implementation.
        if class == "Landroidx/compose/runtime/snapshots/SnapshotStateList;" {
            continue;
        }
        let instance = !(class.ends_with("Kt;")
            || name.ends_with("-impl")
            || name.contains("-impl$")
            || name.ends_with("$default"));
        vm.register_platform_method(&class, &name, &signature, instance, dispatch)
            .map_err(|e| e.to_string())?;
    }
    for (class, name, ty) in fields {
        let cid = vm.ensure_class_by_desc(&class).map_err(|e| e.to_string())?;
        let field = (vm.intern(&name), vm.intern(&ty));
        let value = match ty.as_str() {
            "J" => JValue::Long(0),
            "F" => JValue::Float(0.0),
            "D" => JValue::Double(0.0),
            value if value.starts_with('L') => opaque(vm, value).map_err(|e| format!("{e:?}"))?,
            _ => JValue::Int(0),
        };
        let slot = vm.classes[cid as usize].statics.len() as u32;
        vm.classes[cid as usize]
            .static_fields
            .insert(field, (cid, slot));
        vm.classes[cid as usize].statics.push(value);
        vm.classes[cid as usize].statics_lazy.push(None);
    }
    for (class, parent) in [
        (VIEW, "Landroid/view/View;"),
        (
            "Landroidx/compose/runtime/MutableState;",
            "Landroidx/compose/runtime/State;",
        ),
        (
            "Landroidx/compose/runtime/snapshots/SnapshotStateList;",
            "Ljava/util/ArrayList;",
        ),
    ] {
        if !classes.contains(class) {
            continue;
        }
        let parent = vm.define_host_class(parent).map_err(|e| e.to_string())?;
        let class = vm.ensure_class_by_desc(class).map_err(|e| e.to_string())?;
        vm.classes[class as usize].superclass = Some(parent);
    }
    Ok(())
}
