//! Kotlin's standard RFC 4648 Base64 instance.
use crate::vm::native::*;
use base64::{engine::general_purpose::STANDARD, Engine as _};

pub(crate) fn default_instance(vm: &mut Vm) -> JValue {
    super::support::opaque_inst(vm, "Lkotlin/io/encoding/Base64$Default;")
}

fn bounds(vm: &mut Vm, args: &[JValue], length: usize) -> Result<(usize, usize), NatErr> {
    let mask = args.get(4).map(|v| int_of(vm, *v)).unwrap_or(0);
    let start = if mask & 2 != 0 {
        0
    } else {
        int_of(vm, args[2])
    };
    let end = if mask & 4 != 0 {
        length as i32
    } else {
        int_of(vm, args[3])
    };
    if start < 0 || end < start || end as usize > length {
        return Err(ioobe(vm, start));
    }
    Ok((start as usize, end as usize))
}

fn decode(vm: &mut Vm, args: &[JValue]) -> R {
    let source = charseq_of(vm, args[1])?;
    let units = source.encode_utf16().collect::<Vec<_>>();
    let (start, end) = bounds(vm, args, units.len())?;
    let source =
        String::from_utf16(&units[start..end]).map_err(|_| iae(vm, "invalid Base64 symbols"))?;
    let bytes = engine(vm, args[0])
        .decode(source)
        .map_err(|_| iae(vm, "invalid Base64 symbols or padding"))?;
    let bytes = bytes.into_iter().map(|b| b as i8).collect::<Vec<_>>();
    alloc_arr(vm, "B", bytes.len(), || ArrayData::Byte(bytes))
}

fn encode(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = bytes_of(vm, args[1]).ok_or_else(|| npe(vm))?;
    let (start, end) = bounds(vm, args, bytes.len())?;
    Ok(new_str(vm, &engine(vm, args[0]).encode(&bytes[start..end])))
}

fn url_safe(vm: &mut Vm, _: &[JValue]) -> R {
    alloc(vm, "Lkotlin/io/encoding/Base64;", Native::Str("URL".into()))
}

fn engine(vm: &Vm, receiver: JValue) -> base64::engine::GeneralPurpose {
    if matches!(payload(vm, receiver), Some(Native::Str(tag)) if tag == "URL") {
        base64::engine::general_purpose::URL_SAFE
    } else {
        STANDARD
    }
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Lkotlin/io/encoding/Base64$Default;"] instance "getUrlSafe" "()Lkotlin/io/encoding/Base64;" => url_safe;
    ["Lkotlin/io/encoding/Base64;"]
        static "decode$default" "(Lkotlin/io/encoding/Base64;Ljava/lang/CharSequence;IIILjava/lang/Object;)[B" => decode;
        instance "decode" "(Ljava/lang/CharSequence;II)[B" => decode;
        static "encode$default" "(Lkotlin/io/encoding/Base64;[BIIILjava/lang/Object;)Ljava/lang/String;" => encode;
        instance "encode" "([BII)Ljava/lang/String;" => encode;
};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn base64_default_respects_ranges_and_rejects_missing_padding() {
        let bytes = crate::test_fixture();
        let mut ctx = crate::Context::new_with(&bytes, crate::SandboxOptions::allow_all()).unwrap();
        let vm = ctx.vm();
        let instance = default_instance(vm);
        let url = url_safe(vm, &[instance]).unwrap();
        let data = new_str(vm, "-_8=");
        let decoded = decode(vm, &[url, data, JValue::Int(0), JValue::Int(4)]).unwrap();
        assert_eq!(bytes_of(vm, decoded).unwrap(), [251, 255]);
        assert!(decode(vm, &[instance, data, JValue::Int(0), JValue::Int(4)]).is_err());
        let source = new_str(vm, "!SGVsbG8=!");
        let decoded = decode(vm, &[instance, source, JValue::Int(1), JValue::Int(9)]).unwrap();
        assert_eq!(bytes_of(vm, decoded).unwrap(), b"Hello");
        let encoded = encode(
            vm,
            &[
                instance,
                decoded,
                JValue::Int(99),
                JValue::Int(99),
                JValue::Int(6),
            ],
        )
        .unwrap();
        assert_eq!(jstr(vm, encoded).unwrap(), "SGVsbG8=");
        let source = new_str(vm, "SGVsbG8");
        assert!(decode(
            vm,
            &[
                instance,
                source,
                JValue::Int(0),
                JValue::Int(0),
                JValue::Int(6)
            ]
        )
        .is_err());
    }
}
