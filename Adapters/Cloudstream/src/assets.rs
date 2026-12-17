//! Package-owned Android assets. Missing assets throw a guest IOException so
//! extensions can use their own fallback configuration. No host file access.
use dexvm::vm::native::{NatErr, NativeEntry};
use dexvm::vm::object::Native;
use dexvm::vm::value::JValue;
use dexvm::vm::Vm;

pub(crate) fn resource_table(vm: &Vm) -> Option<dexvm::manifest::ResourceTable> {
    dexvm::manifest::ResourceTable::parse(&vm.read_resource("resources.arsc").ok().flatten()?).ok()
}

fn get_identifier(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let name = vm
        .str_of_jvalue(args[1])
        .ok_or_else(|| NatErr::Throw(vm.err_npe()))?;
    let kind = vm.str_of_jvalue(args[2]).unwrap_or_default();
    let id = resource_table(vm).and_then(|table| table.identifiers.get(&(kind, name)).copied());
    Ok(JValue::Int(id.unwrap_or(0) as i32))
}

fn get_string(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let id = args[1].as_int() as u32;
    let value = resource_table(vm)
        .and_then(|table| table.string(id))
        .ok_or_else(|| {
            NatErr::Throw(vm.throwable_of(
                "Landroid/content/res/Resources$NotFoundException;",
                format!("string resource {id:#x} not found"),
            ))
        })?;
    Ok(vm.alloc_owned_string(value))
}

pub(crate) fn attach_plugin_resources(
    vm: &mut Vm,
    plugin: u32,
) -> Result<(), dexvm::vm::error::JvmError> {
    let requires_resources = vm
        .read_resource("manifest.json")?
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .is_some_and(|manifest| manifest["requiresResources"] == true);
    if requires_resources {
        let class = vm.ensure_class_by_desc("Landroid/content/res/Resources;")?;
        let resources = JValue::Obj(vm.alloc_instance(class)?);
        vm.invoke_virtual_args(
            JValue::Obj(plugin),
            "setResources",
            "(Landroid/content/res/Resources;)V",
            vec![resources],
        )?;
    }
    Ok(())
}

fn get_assets(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    if !matches!(args[0], JValue::Obj(_)) {
        return Err(NatErr::Throw(vm.err_npe()));
    }
    let cid = vm
        .ensure_class_by_desc("Landroid/content/res/AssetManager;")
        .map_err(NatErr::Fatal)?;
    Ok(JValue::Obj(vm.arena.alloc(
        cid,
        vec![],
        Some(Native::Opaque),
    )))
}

fn asset_path(vm: &mut Vm, args: &[JValue]) -> Result<String, NatErr> {
    if !matches!(args[0], JValue::Obj(_)) {
        return Err(NatErr::Throw(vm.err_npe()));
    }
    let JValue::Obj(id) = args[1] else {
        return Err(NatErr::Throw(vm.err_npe()));
    };
    let name = match &vm.arena.objects[id as usize].native {
        Some(Native::Str(value)) => value.clone(),
        _ => return Err(NatErr::Throw(vm.err_iae("asset name must be a string"))),
    };
    if name.is_empty()
        || name.starts_with('/')
        || name.contains('\\')
        || name.contains(':')
        || name.split('/').any(|part| part == ".." || part == ".")
    {
        return Err(NatErr::Throw(vm.err_fnf("invalid asset path")));
    }
    Ok(format!("assets/{name}"))
}

fn open(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let path = asset_path(vm, args)?;
    let bytes = vm
        .read_resource(&path)
        .map_err(NatErr::Fatal)?
        .ok_or_else(|| NatErr::Throw(vm.err_fnf(path)))?;
    let cid = vm
        .ensure_class_by_desc("Ljava/io/ByteArrayInputStream;")
        .map_err(NatErr::Fatal)?;
    Ok(JValue::Obj(vm.arena.alloc(
        cid,
        vec![],
        Some(Native::ByteArrayInputStream {
            bytes: bytes.into(),
            pos: 0,
        }),
    )))
}

fn create_typeface(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let path = asset_path(vm, args)?;
    if !vm.contains_resource(&path) {
        return Err(NatErr::Throw(vm.throwable_of(
            "Ljava/lang/RuntimeException;",
            "font asset not found",
        )));
    }
    // Widget projection retains a font handle without loading its renderer or bytes.
    let class = vm
        .ensure_class_by_desc("Landroid/graphics/Typeface;")
        .map_err(NatErr::Fatal)?;
    let face = vm.alloc_instance(class).map_err(NatErr::Fatal)?;
    vm.instance_field_set(face, "assetName", args[1]);
    Ok(JValue::Obj(face))
}

pub const TABLE: &[NativeEntry] = &[
    NativeEntry {
        class: "Landroid/content/res/Resources;",
        name: "getIdentifier",
        sig: "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I",
        instance: true,
        f: get_identifier,
    },
    NativeEntry {
        class: "Landroid/content/Context;",
        name: "getString",
        sig: "(I)Ljava/lang/String;",
        instance: true,
        f: get_string,
    },
    NativeEntry {
        class: "Landroid/content/res/Resources;",
        name: "getString",
        sig: "(I)Ljava/lang/String;",
        instance: true,
        f: get_string,
    },
    NativeEntry {
        class: "Landroid/graphics/Typeface;",
        name: "createFromAsset",
        sig: "(Landroid/content/res/AssetManager;Ljava/lang/String;)Landroid/graphics/Typeface;",
        instance: false,
        f: create_typeface,
    },
    NativeEntry {
        class: "Landroid/content/Context;",
        name: "getAssets",
        sig: "()Landroid/content/res/AssetManager;",
        instance: true,
        f: get_assets,
    },
    NativeEntry {
        class: "Landroid/content/res/Resources;",
        name: "getAssets",
        sig: "()Landroid/content/res/AssetManager;",
        instance: true,
        f: get_assets,
    },
    NativeEntry {
        class: "Landroid/content/res/AssetManager;",
        name: "open",
        sig: "(Ljava/lang/String;)Ljava/io/InputStream;",
        instance: true,
        f: open,
    },
    NativeEntry {
        class: "Landroid/content/res/AssetManager;",
        name: "open",
        sig: "(Ljava/lang/String;I)Ljava/io/InputStream;",
        instance: true,
        f: open,
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn asset_loader_rejects_missing_and_external_paths() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        for entry in TABLE {
            vm.register_native(*entry).unwrap();
        }
        let cid = vm
            .ensure_class_by_desc("Landroid/content/Context;")
            .unwrap();
        let context = JValue::Obj(vm.alloc_instance(cid).unwrap());
        let manager = vm
            .invoke_virtual_args(
                context,
                "getAssets",
                "()Landroid/content/res/AssetManager;",
                vec![],
            )
            .unwrap();
        for name in [
            "absent.json",
            "../manifest.json",
            "/etc/passwd",
            "manifest.json",
        ] {
            let name = vm.alloc_string(name);
            assert!(matches!(
                open(&mut vm, &[manager, name]),
                Err(NatErr::Throw(_))
            ));
        }
    }
}
