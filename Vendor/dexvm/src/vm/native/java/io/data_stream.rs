//! Java data streams operating only on guest-managed stream objects.
use crate::vm::native::*;

use super::byte_array_input_stream::{bais_read, bais_read_buf};

fn init<const INPUT: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    if args[1].is_null_ref() {
        return Err(npe(vm));
    }
    let supported = match payload(vm, args[1]) {
        Some(Native::ByteArrayInputStream { .. } | Native::InterruptedStream { .. }) => INPUT,
        Some(
            Native::ByteArrayOutputStream(_)
            | Native::LimitedOutputStream { .. }
            | Native::OkioOutputStream(_)
            | Native::OkioSink { .. },
        ) => !INPUT,
        _ => false,
    };
    if !supported || args[0] == args[1] {
        return Err(ioe(vm, "unsupported data stream"));
    }
    initialize_receiver!(vm, args, Native::DataStream(args[1]))
}

fn target(vm: &mut Vm, receiver: JValue) -> R {
    require_payload!(vm,receiver=>Native::DataStream(stream));
    Ok(*stream)
}

fn read_primitive<const N: usize>(vm: &mut Vm, args: &[JValue]) -> R {
    let source = target(vm, args[0])?;
    let mut bytes = [0; 4];
    for byte in &mut bytes[..N] {
        let n = bais_read(vm, &[source])?.as_int();
        if n < 0 {
            return Err(guest_exception(
                vm,
                "Ljava/io/EOFException;",
                "truncated primitive",
            ));
        }
        *byte = n as u8;
    }
    Ok(JValue::Int(if N == 1 {
        i32::from(bytes[0] != 0)
    } else {
        i32::from_be_bytes(bytes)
    }))
}

fn read<const FULL: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    let source = target(vm, args[0])?;
    require_payload!(vm,args[1]=>Native::Array(ArrayData::Byte(bytes)));
    let (offset, length) = if args.len() == 4 {
        let start = args[2].as_int() as usize;
        let len = args[3].as_int() as usize;
        if start.saturating_add(len) > bytes.len() {
            return Err(ioobe(vm, args[2].as_int()));
        }
        (start, len)
    } else {
        (0, bytes.len())
    };
    let mut done = 0;
    while done < length {
        let count = bais_read_buf(
            vm,
            &[
                source,
                args[1],
                JValue::Int((offset + done) as i32),
                JValue::Int((length - done) as i32),
            ],
        )?
        .as_int();
        if !FULL {
            return Ok(JValue::Int(count));
        }
        if count <= 0 {
            return Err(guest_exception(
                vm,
                "Ljava/io/EOFException;",
                "truncated byte array",
            ));
        }
        done += count as usize;
    }
    Ok(if FULL { JValue::Null } else { JValue::Int(0) })
}

fn write(vm: &mut Vm, args: &[JValue]) -> R {
    let stream = target(vm, args[0])?;
    let signature = match args.get(1) {
        Some(JValue::Int(_)) => "(I)V",
        _ if args.len() == 4 => "([BII)V",
        _ => "([B)V",
    };
    inv_virt(vm, stream, "write", signature, &args[1..])
}

fn write_primitive<const BOOLEAN: bool>(vm: &mut Vm, args: &[JValue]) -> R {
    let stream = target(vm, args[0])?;
    let value = args[1].as_int();
    let bytes = if BOOLEAN {
        vec![u8::from(value != 0)]
    } else {
        value.to_be_bytes().to_vec()
    };
    let data = byte_array(vm, bytes)?;
    inv_virt(
        vm,
        stream,
        "write",
        "([BII)V",
        &[
            data,
            JValue::Int(0),
            JValue::Int(if BOOLEAN { 1 } else { 4 }),
        ],
    )
}

fn flush(vm: &mut Vm, args: &[JValue]) -> R {
    let stream = target(vm, args[0])?;
    inv_virt(vm, stream, "flush", "()V", &[])
}

fn close(vm: &mut Vm, args: &[JValue]) -> R {
    let stream = target(vm, args[0])?;
    inv_virt(vm, stream, "close", "()V", &[])
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/io/DataInputStream;"]
        instance "<init>" "(Ljava/io/InputStream;)V" => init::<true>;
        instance "read" "()I" => |vm,args| { let source=target(vm,args[0])?; bais_read(vm,&[source]) };
        instance "read" ["([B)I","([BII)I"] => read::<false>;
        instance "readFully" ["([B)V","([BII)V"] => read::<true>;
        instance "readInt" "()I" => read_primitive::<4>;
        instance "readBoolean" "()Z" => read_primitive::<1>;
        instance "close" "()V" => rooted_native!(close);
    ["Ljava/io/DataOutputStream;"]
        instance "<init>" "(Ljava/io/OutputStream;)V" => init::<false>;
        instance "write" ["(I)V","([B)V","([BII)V"] => rooted_native!(write);
        instance "writeInt" "(I)V" => rooted_native!(write_primitive::<false>);
        instance "writeBoolean" "(Z)V" => rooted_native!(write_primitive::<true>);
        instance "flush" "()V" => rooted_native!(flush);
        instance "close" "()V" => rooted_native!(close);
};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn data_streams_use_network_order_and_throw_on_short_reads() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let target = alloc(
            &mut vm,
            "Ljava/io/ByteArrayOutputStream;",
            Native::ByteArrayOutputStream(vec![]),
        )
        .unwrap();
        let writer = opaque_object(&mut vm, "Ljava/io/DataOutputStream;").unwrap();
        inv_virt(
            &mut vm,
            writer,
            "<init>",
            "(Ljava/io/OutputStream;)V",
            &[target],
        )
        .unwrap();
        vm.gc(&[writer.as_obj()]);
        inv_virt(&mut vm, writer, "writeInt", "(I)V", &[JValue::Int(-2)]).unwrap();
        inv_virt(&mut vm, writer, "writeBoolean", "(Z)V", &[JValue::Int(1)]).unwrap();
        let result = inv_virt(&mut vm, target, "toByteArray", "()[B", &[]).unwrap();
        let bytes = bytes_of(&vm, result).unwrap();
        assert_eq!(bytes, [255, 255, 255, 254, 1]);
        let source = byte_input(&mut vm, bytes.into()).unwrap();
        let reader = opaque_object(&mut vm, "Ljava/io/DataInputStream;").unwrap();
        inv_virt(
            &mut vm,
            reader,
            "<init>",
            "(Ljava/io/InputStream;)V",
            &[source],
        )
        .unwrap();
        vm.gc(&[reader.as_obj()]);
        assert_eq!(
            inv_virt(&mut vm, reader, "readInt", "()I", &[]).unwrap(),
            JValue::Int(-2)
        );
        assert_eq!(
            inv_virt(&mut vm, reader, "readBoolean", "()Z", &[]).unwrap(),
            JValue::Int(1)
        );
        assert!(
            matches!(inv_virt(&mut vm,reader,"readInt","()I",&[]),Err(NatErr::Throw(id)) if vm.class_desc_str(obj_class(&vm,id))=="java.io.EOFException")
        );
    }
}
