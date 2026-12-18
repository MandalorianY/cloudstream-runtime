//! Preserve vector icon descriptions and intrinsic dimensions without rasterizing them in the helper.
use super::*;

const PARSER: &str = "Landroidx/core/graphics/PathParser;";
const PATH: &str = "Landroid/graphics/Path;";
const SHAPE: &str = "Landroid/graphics/drawable/shapes/Shape;";
const PATH_SHAPE: &str = "Landroid/graphics/drawable/shapes/PathShape;";
const DRAWABLE: &str = "Landroid/graphics/drawable/ShapeDrawable;";

fn from_path_data(vm: &mut Vm, a: &[JValue]) -> R {
    if a[0].is_null_ref() {
        return Ok(JValue::Null);
    }
    let data = text(vm, a[0]);
    if data.len() > 65536 || !data.trim_start().starts_with(['M', 'm']) {
        return Err(failure(vm, "invalid settings path"));
    }
    let path = allocate(vm, PATH)?;
    set(vm, path, "pathData", a[0]);
    Ok(path)
}

pub(super) fn install(vm: &mut Vm) -> Result<(), String> {
    if !vm
        .dexes
        .first()
        .is_some_and(|dex| (0..dex.types.len()).any(|i| dex.type_descriptor(i as u32) == PARSER))
    {
        return Ok(());
    }
    for class in [PARSER, PATH, SHAPE, PATH_SHAPE, DRAWABLE] {
        vm.define_host_class(class).map_err(|e| e.to_string())?;
    }
    for (class, parent) in [
        (PATH_SHAPE, SHAPE),
        (DRAWABLE, "Landroid/graphics/drawable/Drawable;"),
    ] {
        let c = vm.ensure_class_by_desc(class).map_err(|e| e.to_string())?;
        let p = vm.ensure_class_by_desc(parent).map_err(|e| e.to_string())?;
        vm.classes[c as usize].superclass = Some(p);
    }
    register(
        vm,
        PARSER,
        "createPathFromPathData",
        "(Ljava/lang/String;)Landroid/graphics/Path;",
        false,
        from_path_data,
    )?;
    register(vm, PATH, "<init>", "()V", true, |vm, a| {
        string(vm, a[0], "pathData", "");
        Ok(JValue::Null)
    })?;
    register(
        vm,
        PATH_SHAPE,
        "<init>",
        "(Landroid/graphics/Path;FF)V",
        true,
        |vm, a| {
            set(vm, a[0], "path", a[1]);
            set(vm, a[0], "width", a[2]);
            set(vm, a[0], "height", a[3]);
            Ok(JValue::Null)
        },
    )?;
    register(
        vm,
        DRAWABLE,
        "<init>",
        "(Landroid/graphics/drawable/shapes/Shape;)V",
        true,
        |vm, a| {
            let paint = allocate(vm, "Landroid/graphics/Paint;")?;
            invoke(vm, paint, "<init>", "()V", vec![])?;
            set(vm, a[0], "shape", a[1]);
            set(vm, a[0], "paint", paint);
            Ok(JValue::Null)
        },
    )?;
    register(
        vm,
        DRAWABLE,
        "getPaint",
        "()Landroid/graphics/Paint;",
        true,
        |vm, a| Ok(get(vm, a[0], "paint")),
    )?;
    register(vm, DRAWABLE, "setIntrinsicWidth", "(I)V", true, |vm, a| {
        set(vm, a[0], "width", a[1]);
        Ok(JValue::Null)
    })?;
    register(vm, DRAWABLE, "setIntrinsicHeight", "(I)V", true, |vm, a| {
        set(vm, a[0], "height", a[1]);
        Ok(JValue::Null)
    })?;
    register(vm, DRAWABLE, "getIntrinsicWidth", "()I", true, |vm, a| {
        Ok(JValue::Int(get(vm, a[0], "width").as_int()))
    })?;
    register(vm, DRAWABLE, "getIntrinsicHeight", "()I", true, |vm, a| {
        Ok(JValue::Int(get(vm, a[0], "height").as_int()))
    })?;
    Ok(())
}
