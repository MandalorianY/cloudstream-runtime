use super::*;

#[test]
fn private_tree_roundtrip_permissions_and_escape_rejection() {
    let root = std::env::temp_dir().join(format!(
        "dexvm-docs-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let mut context = crate::Context::new_with(&crate::test_fixture(), Default::default()).unwrap();
    assert!(context.vm().private_document_tree().unwrap().is_null_ref());
    context
        .set_private_files_directory(root.to_str().unwrap())
        .unwrap();
    let vm = context.vm();
    let tree = vm.private_document_tree().unwrap();
    let resolver = application::content_resolver(vm, &[]).unwrap();
    let read = JValue::Int(1);
    inv_virt(
        vm,
        resolver,
        "takePersistableUriPermission",
        "(Landroid/net/Uri;I)V",
        &[tree, read],
    )
    .unwrap();
    let name = vm.alloc_string("café.txt");
    let mime = vm.alloc_string("text/plain");
    for path in ["../bad", "a/b", "..", "a\\b", ""] {
        let bad = vm.alloc_string(path);
        assert!(create(vm, &[resolver, tree, mime, bad]).is_err());
    }
    for text in [
        "file:///tmp/other",
        "content://other/tree/documents",
        "content://dexvm.private/tree/documents/document/documents%2F..%2Fother",
    ] {
        let foreign = alloc(vm, "Landroid/net/Uri;", Native::URI(text.into())).unwrap();
        assert!(input(vm, &[resolver, foreign]).is_err());
    }
    assert!(delete(vm, &[resolver, tree]).is_err());
    let file=vm.invoke_static("Landroid/provider/DocumentsContract;","createDocument","(Landroid/content/ContentResolver;Landroid/net/Uri;Ljava/lang/String;Ljava/lang/String;)Landroid/net/Uri;",vec![resolver,tree,mime,name]).unwrap();
    let out = inv_virt(
        vm,
        resolver,
        "openOutputStream",
        "(Landroid/net/Uri;)Ljava/io/OutputStream;",
        &[file],
    )
    .unwrap();
    inv_virt(vm, out, "write", "(I)V", &[JValue::Int(42)]).unwrap();
    inv_virt(vm, out, "close", "()V", &[]).unwrap();
    let dest = vm.alloc_string("new.txt");
    let renamed = rename(vm, &[resolver, file, dest]).unwrap();
    let raw = uri_string_of(vm, renamed).unwrap();
    let id = vm.alloc_string("documents");
    let children = uri::tree_document(vm, &[tree, id], true).unwrap();
    let n = JValue::Null;
    let c=inv_virt(vm,resolver,"query","(Landroid/net/Uri;[Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)Landroid/database/Cursor;",&[children,n,n,n,n]).unwrap();
    assert!(inv_virt(vm, c, "moveToNext", "()Z", &[]).unwrap().truthy());
    let column = vm.alloc_string("_display_name");
    let ix = inv_virt(vm, c, "getColumnIndex", "(Ljava/lang/String;)I", &[column]).unwrap();
    let title = inv_virt(vm, c, "getString", "(I)Ljava/lang/String;", &[ix]).unwrap();
    assert_eq!(jstr(vm, title).unwrap(), "new.txt");
    assert_eq!(
        inv_virt(vm, c, "getLong", "(I)J", &[JValue::Int(3)]).unwrap(),
        JValue::Long(1)
    );
    assert!(!inv_virt(vm, c, "moveToNext", "()Z", &[]).unwrap().truthy());
    inv_virt(vm, c, "close", "()V", &[]).unwrap();
    assert!(inv_virt(vm, c, "moveToNext", "()Z", &[]).is_err());
    let mut fresh = crate::Context::new_with(&crate::test_fixture(), Default::default()).unwrap();
    fresh
        .set_private_files_directory(root.to_str().unwrap())
        .unwrap();
    let vm = fresh.vm();
    let file = alloc(vm, "Landroid/net/Uri;", Native::URI(raw)).unwrap();
    let resolver = application::content_resolver(vm, &[]).unwrap();
    let stream = inv_virt(
        vm,
        resolver,
        "openInputStream",
        "(Landroid/net/Uri;)Ljava/io/InputStream;",
        &[file],
    )
    .unwrap();
    assert_eq!(
        inv_virt(vm, stream, "read", "()I", &[]).unwrap(),
        JValue::Int(42)
    );
    assert!(delete(vm, &[resolver, file]).is_err());
    let tree = alloc(vm, "Landroid/net/Uri;", Native::URI(TREE.into())).unwrap();
    inv_virt(
        vm,
        resolver,
        "releasePersistableUriPermission",
        "(Landroid/net/Uri;I)V",
        &[tree, read],
    )
    .unwrap();
    assert!(input(vm, &[resolver, file]).is_err());
    vm.private_document_tree().unwrap();
    assert!(delete(vm, &[resolver, file]).unwrap().truthy());
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn private_png_export_publishes_only_inside_the_host_tree() {
    let root = std::env::temp_dir().join(format!(
        "dexvm-images-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let mut context = crate::Context::new_with(&crate::test_fixture(), Default::default()).unwrap();
    context
        .set_private_files_directory(root.to_str().unwrap())
        .unwrap();
    let vm = context.vm();
    let field = crate::vm::FieldRef {
        class_desc: vm.intern("Landroid/provider/MediaStore$Images$Media;"),
        name: vm.intern("EXTERNAL_CONTENT_URI"),
        ty: vm.intern("Landroid/net/Uri;"),
    };
    let collection = vm.static_field_get(field).unwrap();
    let resolver = application::content_resolver(vm, &[]).unwrap();
    let class = vm
        .ensure_class_by_desc("Landroid/content/ContentValues;")
        .unwrap();
    let values = JValue::Obj(vm.alloc_instance(class).unwrap());
    vm.invoke_virtual(values, "<init>", "()V").unwrap();
    let put = |vm: &mut Vm, key: &str, value: &str| {
        let k = vm.alloc_string(key);
        let v = vm.alloc_string(value);
        map_put(vm, &[values, k, v]).unwrap();
    };
    let insert = |vm: &mut Vm| {
        inv_virt(
            vm,
            resolver,
            "insert",
            "(Landroid/net/Uri;Landroid/content/ContentValues;)Landroid/net/Uri;",
            &[collection, values],
        )
    };
    put(vm, "_display_name", "x.png");
    put(vm, "mime_type", "image/png");
    put(vm, "relative_path", "Pictures/../outside");
    let pending = vm.alloc_string("is_pending");
    let one = box_value(vm, 1i32).unwrap();
    map_put(vm, &[values, pending, one]).unwrap();
    assert!(insert(vm).is_err());
    put(vm, "relative_path", "Pictures/Exports");
    let image = insert(vm).unwrap();
    assert!(insert(vm).is_err());
    let out = inv_virt(
        vm,
        resolver,
        "openOutputStream",
        "(Landroid/net/Uri;)Ljava/io/OutputStream;",
        &[image],
    )
    .unwrap();
    let bitmap = alloc(
        vm,
        "Landroid/graphics/Bitmap;",
        Native::Bitmap {
            width: 1,
            height: 1,
            pixels: vec![0xffaabbcc].into(),
        },
    )
    .unwrap();
    assert!(
        graphics::bitmap_compress(vm, &[bitmap, JValue::Int(1), JValue::Int(100), out])
            .unwrap()
            .truthy()
    );
    inv_virt(vm, out, "close", "()V", &[]).unwrap();
    let target = root.join("Pictures/Exports/x.png");
    assert!(!target.exists());
    map_clear(vm, &[values]).unwrap();
    let zero = box_value(vm, 0i32).unwrap();
    map_put(vm, &[values, pending, zero]).unwrap();
    let n = JValue::Null;
    let count = inv_virt(
        vm,
        resolver,
        "update",
        "(Landroid/net/Uri;Landroid/content/ContentValues;Ljava/lang/String;[Ljava/lang/String;)I",
        &[image, values, n, n],
    )
    .unwrap();
    assert_eq!(count, JValue::Int(1));
    assert!(fs::read(&target).unwrap().starts_with(b"\x89PNG"));
    let folder = vm.alloc_string("Pictures");
    let file = vm
        .invoke_static(
            "Landroid/os/Environment;",
            "getExternalStoragePublicDirectory",
            "(Ljava/lang/String;)Ljava/io/File;",
            vec![folder],
        )
        .unwrap();
    let path = files::file_path(vm, file).unwrap();
    let scan = |vm: &mut Vm, suffix: &str| {
        let name = vm.alloc_string(&format!("{path}/{suffix}"));
        let paths = alloc_arr(vm, "Ljava/lang/String;", 1, || ArrayData::Obj(vec![name])).unwrap();
        vm.invoke_static("Landroid/media/MediaScannerConnection;","scanFile","(Landroid/content/Context;[Ljava/lang/String;[Ljava/lang/String;Landroid/media/MediaScannerConnection$OnScanCompletedListener;)V",vec![n,paths,n,n])
    };
    scan(vm, "Exports/x.png").unwrap();
    assert!(scan(vm, "../Exports/x.png").is_err());
    let saved = input(vm, &[resolver, image]).unwrap();
    assert_eq!(
        inv_virt(vm, saved, "read", "()I", &[]).unwrap(),
        JValue::Int(0x89)
    );
    let delete = |vm: &mut Vm, uri| {
        inv_virt(
            vm,
            resolver,
            "delete",
            "(Landroid/net/Uri;Ljava/lang/String;[Ljava/lang/String;)I",
            &[uri, n, n],
        )
    };
    assert!(delete(vm, collection).is_err());
    assert_eq!(delete(vm, image).unwrap(), JValue::Int(1));
    assert!(!target.exists());
    fs::remove_dir_all(root).unwrap();
}
