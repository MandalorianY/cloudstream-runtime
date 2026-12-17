//! Kotlin unsigned inline-class constructors.
use crate::vm::native::*;

fn identity(_vm: &mut Vm, args: &[JValue]) -> R {
    Ok(args[0])
}
fn uint_array_get(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::Array(ArrayData::Int(v)));
    let i = int_of(vm, args[1]);
    match v.get(i as usize) {
        Some(&x) => Ok(JValue::Int(x)),
        None => Err(ioobe(vm, i)),
    }
}
fn next_ubytes(vm: &mut Vm, args: &[JValue]) -> R {
    let n = int_of(vm, args[1]).max(0) as usize;
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    let mut out = Vec::with_capacity(n);
    while out.len() < n {
        let mut h = RandomState::new().build_hasher();
        h.write_usize(out.len());
        h.write_u64(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0),
        );
        out.extend_from_slice(&h.finish().to_le_bytes());
    }
    out.truncate(n);
    let data: Vec<i8> = out.iter().map(|&b| b as i8).collect();
    alloc_arr(vm, "B", data.len(), move || ArrayData::Byte(data))
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Lkotlin/UInt;"]
        static "constructor-impl" "(I)I" => identity;
        static "box-impl" "(I)Lkotlin/UInt;" => identity;
        instance "unbox-impl" "()I" => identity;
        static "toString-impl" "(I)Ljava/lang/String;" => |vm, args| {
            let v = int_of(vm, args[0]) as u32;
            Ok(new_str(vm, &v.to_string()))
        };
        static "hashCode-impl" "(I)I" => |vm, args| Ok(JValue::Int(int_of(vm, args[0])));
    ["Lkotlin/ULong;"] static "constructor-impl" "(J)J" => identity;
    ["Lkotlin/UnsignedKt;"]
        static "uintToDouble" "(I)D" => |vm, args| {
            let v = int_of(vm, args[0]) as u32;
            Ok(JValue::Double(f64::from(v)))
        };
    ["Lkotlin/UByte;"]
        static "constructor-impl" "(B)B" => identity;
        instance "unbox-impl" "()B" => identity;
    ["Lkotlin/UByteArray;"] static "box-impl" "([B)Lkotlin/UByteArray;" => identity;
    ["Lkotlin/UIntArray;"]
        static "get-pVg5ArA" "([II)I" => uint_array_get;
        static "getSize-impl" "([I)I" => getter!(Array(ArrayData::Int(v)) => JValue::Int(v.len() as i32));
    ["Lkotlin/random/URandomKt;"] static "nextUBytes" "(Lkotlin/random/Random;I)[B" => next_ubytes;
};
