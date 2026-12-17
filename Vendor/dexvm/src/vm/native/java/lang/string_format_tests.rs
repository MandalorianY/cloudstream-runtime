use super::*;

#[test]
fn integral_format_preserves_boxed_width_and_long_bits() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    for (desc, native, expected) in [
        ("Ljava/lang/Byte;", Native::ByteBox(-1), "ff FF 377 -1"),
        (
            "Ljava/lang/Short;",
            Native::ShortBox(-1),
            "ffff FFFF 177777 -1",
        ),
        (
            "Ljava/lang/Integer;",
            Native::IntBox(-1),
            "ffffffff FFFFFFFF 37777777777 -1",
        ),
        (
            "Ljava/lang/Long;",
            Native::LongBox(-1),
            "ffffffffffffffff FFFFFFFFFFFFFFFF 1777777777777777777777 -1",
        ),
        (
            "Ljava/lang/Long;",
            Native::LongBox(0x100000001),
            "100000001 100000001 40000000001 4294967297",
        ),
        ("Ljava/lang/Byte;", Native::ByteBox(5), "05 05 5 5"),
    ] {
        let value = alloc(&mut vm, desc, native).unwrap();
        let args = alloc_arr(&mut vm, "Ljava/lang/Object;", 4, || {
            ArrayData::Obj(vec![value; 4])
        })
        .unwrap();
        let format = vm.alloc_string("%02x %02X %o %d");
        let result = string_format(&mut vm, &[format, args]).unwrap();
        assert_eq!(jstr(&mut vm, result).unwrap(), expected, "{desc}");
    }
}

#[test]
fn all_signed_bytes_format_as_two_hex_digits() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    for byte in i8::MIN..=i8::MAX {
        let value = box_value::<i8>(&mut vm, byte).unwrap();
        let args = alloc_arr(&mut vm, "Ljava/lang/Object;", 1, || {
            ArrayData::Obj(vec![value])
        })
        .unwrap();
        let format = vm.alloc_string("%02x");
        let result = string_format(&mut vm, &[format, args]).unwrap();
        assert_eq!(
            jstr(&mut vm, result).unwrap(),
            format!("{:02x}", byte as u8)
        );
    }
}
