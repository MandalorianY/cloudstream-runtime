//! java.io.ByteArrayOutputStream host shims.

use crate::vm::native::*;

use super::output_stream::{output_stream_write_byte, output_stream_write_range};

fn byte_array_output_stream_init(vm: &mut Vm, args: &[JValue]) -> R {
    // Capacity is only a hint; grow lazily under the common guest byte budget.
    if args.get(1).is_some_and(|n| n.as_int() < 0) {
        return Err(iae(vm, "negative initial size"));
    }
    initialize_receiver!(vm, args, Native::ByteArrayOutputStream(Vec::new()))
}

fn byte_array_output_stream_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::ByteArrayOutputStream(bytes));
    let bytes = bytes.clone();
    let charset = jstr(vm, args[1]).unwrap_or_default();
    let data: Vec<i8> = bytes.iter().map(|&b| b as i8).collect();
    Ok(new_str(vm, &decode_bytes(&data, &charset)))
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/io/ByteArrayOutputStream;"]
        instance "<init>" "(I)V" => byte_array_output_stream_init;
        instance "size" "()I" => getter!(ByteArrayOutputStream(bytes) => JValue::Int(bytes.len() as i32));
        instance "<init>" "()V" => byte_array_output_stream_init;
        instance "write" "(I)V" => output_stream_write_byte;
        instance "write" "([BII)V" => output_stream_write_range;
        instance "toByteArray" "()[B" => |vm, args| {
            require_payload!(vm, args[0] => Native::ByteArrayOutputStream(bytes));
            let bytes = bytes.clone();
            byte_array(vm, bytes)
        };
        instance "toString" "(Ljava/lang/String;)Ljava/lang/String;" => byte_array_output_stream_to_string;
};
