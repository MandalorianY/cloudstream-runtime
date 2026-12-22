//! Decoded Ktor parameters. Preserve the first spelling and value order.
use super::*;

pub(super) fn parameters(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let query = encoded_query(vm, args)?;
    let raw = text(vm, query)?;
    let mut groups: Vec<(String, Vec<JValue>)> = Vec::new();
    for pair in raw.split('&').take(1000) {
        let (key, value) = match pair.split_once('=') {
            Some((key, value)) => (key, Some(value)),
            None => (pair, None),
        };
        if key.trim().is_empty() {
            continue;
        }
        let key = decode_component(vm, key.trim(), false)?;
        let index = groups
            .iter()
            .position(|(name, _)| name.eq_ignore_ascii_case(&key))
            .unwrap_or_else(|| {
                groups.push((key, Vec::new()));
                groups.len() - 1
            });
        if let Some(value) = value {
            let decoded = decode_component(vm, value.trim(), true)?;
            groups[index].1.push(string(vm, &decoded));
        }
    }
    let mut map = Vec::with_capacity(groups.len());
    for (name, values) in groups {
        map.push((
            string(vm, &name),
            object(vm, "Ljava/util/ArrayList;", Native::List(values))?,
        ));
    }
    object(vm, "Lio/ktor/http/Parameters;", Native::Map(map))
}

fn entries(vm: &mut Vm, params: JValue) -> Result<Vec<(JValue, JValue)>, NatErr> {
    if let JValue::Obj(id) = params {
        if let Some(Native::Map(items)) = &vm.arena.objects[id as usize].native {
            return Ok(items.clone());
        }
    }
    Err(NatErr::Throw(vm.err_iae("expected URL parameters")))
}

pub(super) fn names(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let keys = entries(vm, args[0])?
        .into_iter()
        .map(|(key, _)| key)
        .collect();
    object(vm, "Ljava/util/LinkedHashSet;", Native::Set(keys))
}

pub(super) fn is_empty(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    Ok(JValue::Int(i32::from(entries(vm, args[0])?.is_empty())))
}

pub(super) fn get_all(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let name = text(vm, args[1])?;
    for (key, values) in entries(vm, args[0])? {
        if text(vm, key)?.eq_ignore_ascii_case(&name) {
            return Ok(values);
        }
    }
    Ok(JValue::Null)
}

pub(super) fn form(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let mut pairs = Vec::new();
    for (key, values) in entries(vm, args[0])? {
        let name = encode(&text(vm, key)?, true, b"-._~");
        let Some(Native::List(values)) = &vm.arena.objects[values.as_obj() as usize].native else {
            return Err(NatErr::Throw(vm.err_iae("expected parameter values")));
        };
        for value in values.clone() {
            let val = encode(&text(vm, value)?, true, b"-._~");
            pairs.push(format!("{name}={val}"));
        }
    }
    Ok(string(vm, &pairs.join("&")))
}
