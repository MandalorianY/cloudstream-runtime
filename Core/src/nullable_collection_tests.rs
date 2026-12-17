//! DEX const-zero is a null reference in nullable object collections.
use dexvm::vm::{
    object::{ArrayData, Native},
    value::JValue,
    Vm,
};

#[test]
fn subtitle_kinds_accept_dex_null_and_deduplicate_equivalent_null_references() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let captions = vm.alloc_string("captions");
    let subtitles = vm.alloc_string("subtitles");
    let cid = vm.ensure_class_by_desc("[Ljava/lang/Object;").unwrap();
    let array = JValue::Obj(vm.arena.alloc(
        cid,
        vec![],
        Some(Native::Array(ArrayData::Obj(vec![
            JValue::Int(0),
            captions,
            subtitles,
            JValue::Null,
            captions,
        ]))),
    ));
    let set = vm
        .invoke_static(
            "Lkotlin/collections/SetsKt;",
            "setOf",
            "([Ljava/lang/Object;)Ljava/util/Set;",
            vec![array],
        )
        .unwrap();
    assert_eq!(
        vm.invoke_virtual_args(set, "size", "()I", vec![]).unwrap(),
        JValue::Int(3)
    );
    for value in [JValue::Null, JValue::Int(0), captions, subtitles] {
        assert_eq!(
            vm.invoke_virtual_args(set, "contains", "(Ljava/lang/Object;)Z", vec![value])
                .unwrap(),
            JValue::Int(1)
        );
    }
    let thumbnail = vm.alloc_string("thumbnails");
    assert_eq!(
        vm.invoke_virtual_args(set, "contains", "(Ljava/lang/Object;)Z", vec![thumbnail])
            .unwrap(),
        JValue::Int(0)
    );
}
