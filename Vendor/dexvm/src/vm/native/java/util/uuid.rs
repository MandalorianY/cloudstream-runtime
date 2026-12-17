//! java.util.UUID host shim: name (v3) and random (v4) UUIDs, stored as their canonical
//! string form.

use crate::vm::native::*;

fn os_seed() -> u64 {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    let mut h = RandomState::new().build_hasher();
    h.write_u64(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9e37_79b9_7f4a_7c15),
    );
    h.finish() | 1
}

fn next_u64(state: &mut u64) -> u64 {
    let mut x = *state;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    *state = x;
    x.wrapping_mul(0x2545_f491_4f6c_dd1d)
}

fn random_uuid_string() -> String {
    let mut state = os_seed();
    let hi = next_u64(&mut state);
    let lo = next_u64(&mut state);
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&hi.to_be_bytes());
    bytes[8..].copy_from_slice(&lo.to_be_bytes());
    bytes[6] = (bytes[6] & 0x0f) | 0x40; // version 4
    bytes[8] = (bytes[8] & 0x3f) | 0x80; // variant 10xx
    canonical(bytes)
}

fn canonical(bytes: [u8; 16]) -> String {
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15],
    )
}

fn uuid_from_string(vm: &mut Vm, args: &[JValue]) -> R {
    if args[0].is_null_ref() {
        return Err(npe(vm));
    }
    let value = jstr(vm, args[0])?;
    let mut groups = value.split('-');
    let mut normalized = String::with_capacity(36);
    for width in [8, 4, 4, 4, 12] {
        let group = groups
            .next()
            .filter(|group| {
                !group.is_empty()
                    && group.len() <= width
                    && group.bytes().all(|byte| byte.is_ascii_hexdigit())
            })
            .ok_or_else(|| iae(vm, "Invalid UUID string"))?;
        if !normalized.is_empty() {
            normalized.push('-');
        }
        normalized.extend(std::iter::repeat_n('0', width - group.len()));
        normalized.extend(
            group
                .chars()
                .map(|character| character.to_ascii_lowercase()),
        );
    }
    if groups.next().is_some() {
        return Err(iae(vm, "Invalid UUID string"));
    }
    alloc(vm, "Ljava/util/UUID;", Native::Str(normalized))
}

// java.util.UUID(long mostSignificantBits, long leastSignificantBits).
fn uuid_init(vm: &mut Vm, args: &[JValue]) -> R {
    let hi = long_of(vm, args[1]) as u64;
    let lo = long_of(vm, args[2]) as u64;
    let text = format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        hi >> 32,
        (hi >> 16) & 0xffff,
        hi & 0xffff,
        lo >> 48,
        lo & 0xffff_ffff_ffff
    );
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(Native::Str(text));
    Ok(JValue::Null)
}

fn uuid_bits(vm: &mut Vm, value: JValue, skip: usize) -> R {
    require_payload!(vm, value => Native::Str(text));
    let mut bits = 0u64;
    for digit in text
        .chars()
        .filter_map(|ch| ch.to_digit(16))
        .skip(skip)
        .take(16)
    {
        bits = (bits << 4) | u64::from(digit);
    }
    Ok(JValue::Long(bits as i64))
}

fn uuid_from_name(vm: &mut Vm, args: &[JValue]) -> R {
    use md5::{Digest, Md5};
    require_payload!(vm, args[0] => Native::Array(ArrayData::Byte(bytes)));
    let mut hasher = Md5::new();
    let mut scratch = [0u8; 1024];
    for chunk in bytes.chunks(scratch.len()) {
        for (dst, src) in scratch.iter_mut().zip(chunk) {
            *dst = *src as u8;
        }
        hasher.update(&scratch[..chunk.len()]);
    }
    let mut digest: [u8; 16] = hasher.finalize().into();
    digest[6] = (digest[6] & 0x0f) | 0x30;
    digest[8] = (digest[8] & 0x3f) | 0x80;
    alloc(vm, "Ljava/util/UUID;", Native::Str(canonical(digest)))
}

#[test]
fn name_uuid_uses_version_three_and_rfc_variant() {
    let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
    let input = alloc_arr(&mut vm, "B", 3, || ArrayData::Byte(vec![97, 98, 99])).unwrap();
    let id = vm
        .invoke_static(
            "Ljava/util/UUID;",
            "nameUUIDFromBytes",
            "([B)Ljava/util/UUID;",
            vec![input],
        )
        .unwrap();
    assert_eq!(
        peek_str(&vm, id),
        Some("90015098-3cd2-3fb0-9696-3f7d28e17f72")
    );
    assert!(uuid_from_name(&mut vm, &[JValue::Null]).is_err());
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Ljava/util/UUID;"]
        static "nameUUIDFromBytes" "([B)Ljava/util/UUID;" => uuid_from_name;
        instance "<init>" "(JJ)V" => uuid_init;
        static "fromString" "(Ljava/lang/String;)Ljava/util/UUID;" => uuid_from_string;
        static "randomUUID" "()Ljava/util/UUID;" => |vm, _| alloc(vm, "Ljava/util/UUID;", Native::Str(random_uuid_string()));
        instance "toString" "()Ljava/lang/String;" => |vm, args| {
            let s = jstr(vm, args[0])?;
            Ok(new_str(vm, &s))
        };
        instance "getMostSignificantBits" "()J" => |vm, args| { uuid_bits(vm, args[0], 0) };
        instance "getLeastSignificantBits" "()J" => |vm, args| { uuid_bits(vm, args[0], 16) };
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_string_normalizes_hexadecimal_and_rejects_malformed_input() {
        let mut context =
            crate::Context::new_with(&crate::test_fixture(), Default::default()).unwrap();
        let vm = context.vm();
        let raw = vm.alloc_string("001122AA-BBCC-4DD1-8EFE-120000004321");
        let uuid = uuid_from_string(vm, &[raw]).unwrap();
        assert_eq!(
            jstr(vm, uuid).unwrap(),
            "001122aa-bbcc-4dd1-8efe-120000004321"
        );
        assert_eq!(
            uuid_bits(vm, uuid, 0).unwrap(),
            JValue::Long(0x0011_22aa_bbcc_4dd1)
        );
        assert_eq!(
            uuid_bits(vm, uuid, 16).unwrap(),
            JValue::Long(0x8efe_1200_0000_4321u64 as i64)
        );
        let shorthand = vm.alloc_string("1-2-3-4-5");
        let uuid = uuid_from_string(vm, &[shorthand]).unwrap();
        assert_eq!(
            jstr(vm, uuid).unwrap(),
            "00000001-0002-0003-0004-000000000005"
        );
        let malformed = vm.alloc_string("0-2-3-4-5-6");
        assert!(uuid_from_string(vm, &[malformed]).is_err());
    }

    #[test]
    fn random_uuid_has_v4_shape() {
        let s = random_uuid_string();
        let parts: Vec<&str> = s.split('-').collect();
        assert_eq!(parts.len(), 5);
        assert_eq!(
            [
                parts[0].len(),
                parts[1].len(),
                parts[2].len(),
                parts[3].len(),
                parts[4].len()
            ],
            [8, 4, 4, 4, 12]
        );
        assert_eq!(&parts[2][..1], "4");
        assert!(matches!(
            parts[3].chars().next().unwrap(),
            '8' | '9' | 'a' | 'b'
        ));
    }
}
