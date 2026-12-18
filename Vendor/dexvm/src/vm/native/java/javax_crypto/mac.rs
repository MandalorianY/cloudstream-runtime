//! JCE MAC setup, updates, and finalization.

use super::*;

pub(super) fn mac_get_instance(vm: &mut Vm, args: &[JValue]) -> R {
    let algorithm = jstr(vm, args[0])?;
    alloc(
        vm,
        "Ljavax/crypto/Mac;",
        Native::Mac {
            algorithm,
            states: None,
        },
    )
}

pub(super) fn mac_init(vm: &mut Vm, args: &[JValue]) -> R {
    let key = require_payload!(vm, args[1] => Native::Key(k) => k.clone());
    require_payload!(vm, args[0] => Native::Mac { algorithm, .. });
    let algorithm = algorithm.to_ascii_uppercase().replace('-', "");
    let state = match algorithm.as_str() {
        "HMACSHA1" => <Hmac<Sha1> as HmacKeyInit>::new_from_slice(&key).map(MacState::Sha1),
        "HMACSHA256" => <Hmac<Sha256> as HmacKeyInit>::new_from_slice(&key).map(MacState::Sha256),
        "HMACSHA512" => <Hmac<Sha512> as HmacKeyInit>::new_from_slice(&key).map(MacState::Sha512),
        "HMACMD5" => <Hmac<md5::Md5> as HmacKeyInit>::new_from_slice(&key).map(MacState::Md5),
        _ => return Err(iae(vm, "unsupported Mac algorithm")),
    }
    .map_err(|_| iae(vm, "invalid HMAC key"))?;
    require_payload!(mut vm, args[0] => Native::Mac { states, .. });
    *states = Some(Box::new((state.clone(), state)));
    Ok(JValue::Null)
}

pub(super) fn mac_reset(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(mut vm, args[0] => Native::Mac { states, .. });
    if let Some((initial, current)) = states.as_deref_mut() {
        current.clone_from(initial);
    }
    Ok(JValue::Null)
}

fn mac_not_initialized(vm: &mut Vm) -> NatErr {
    guest_exception(
        vm,
        "Ljava/lang/IllegalStateException;",
        "Mac not initialized",
    )
}

pub(super) fn mac_update(vm: &mut Vm, args: &[JValue]) -> R {
    let input = match payload(vm, args[1]) {
        Some(Native::Array(ArrayData::Byte(bytes))) => bytes.as_slice(),
        _ if args[1].is_null_ref() => &[],
        _ => return Err(npe(vm)),
    };
    let input = if args.len() == 4 {
        let start = args[2].as_int() as usize;
        let end = start.saturating_add(args[3].as_int() as usize);
        let Some(slice) = input.get(start..end) else {
            return Err(iae(vm, "invalid input range"));
        };
        slice
    } else {
        input
    };
    // Only copy the fixed-size digest state, never the input array.
    let Some(Native::Mac {
        states: Some(states),
        ..
    }) = payload(vm, args[0])
    else {
        return Err(mac_not_initialized(vm));
    };
    let mut next = states.1.clone();
    let mut buffer = [0u8; 1024];
    for chunk in input.chunks(buffer.len()) {
        for (byte, value) in buffer.iter_mut().zip(chunk) {
            *byte = *value as u8;
        }
        let bytes = &buffer[..chunk.len()];
        match &mut next {
            MacState::Sha1(mac) => mac.update(bytes),
            MacState::Sha256(mac) => mac.update(bytes),
            MacState::Sha512(mac) => mac.update(bytes),
            MacState::Md5(mac) => mac.update(bytes),
        }
    }
    let Some(Native::Mac {
        states: Some(states),
        ..
    }) = payload_mut(vm, args[0])
    else {
        return Err(mac_not_initialized(vm));
    };
    states.1 = next;
    Ok(JValue::Null)
}

pub(super) fn mac_do_final(vm: &mut Vm, args: &[JValue]) -> R {
    if args.len() == 2 {
        mac_update(vm, args)?;
    }
    let Some(Native::Mac {
        states: Some(states),
        ..
    }) = payload(vm, args[0])
    else {
        return Err(mac_not_initialized(vm));
    };
    let out = match states.1.clone() {
        MacState::Sha1(mac) => mac.finalize().into_bytes().to_vec(),
        MacState::Sha256(mac) => mac.finalize().into_bytes().to_vec(),
        MacState::Sha512(mac) => mac.finalize().into_bytes().to_vec(),
        MacState::Md5(mac) => mac.finalize().into_bytes().to_vec(),
    };
    if args.len() == 3 {
        let start = args[2].as_int() as usize;
        require_payload!(mut vm, args[1] => Native::Array(ArrayData::Byte(bytes)));
        let Some(dst) = bytes.get_mut(start..start.saturating_add(out.len())) else {
            return Err(guest_exception(
                vm,
                "Ljavax/crypto/ShortBufferException;",
                "output buffer too small",
            ));
        };
        for (byte, value) in dst.iter_mut().zip(out) {
            *byte = value as i8;
        }
        mac_reset(vm, args)
    } else {
        mac_reset(vm, args)?;
        byte_array(vm, out)
    }
}
