//! Entry-count LRU. Do not preallocate based on an untrusted guest size.
use super::*;

pub(super) fn init(vm: &mut Vm, a: &[JValue]) -> R {
    let count = a[1].as_int();
    if count <= 0 {
        return Err(iae(vm, "maxSize must be positive"));
    }
    vm.arena.objects[a[0].as_obj() as usize].native = Some(Native::Lru {
        capacity: count as usize,
        entries: Vec::new(),
    });
    Ok(JValue::Null)
}

pub(super) fn remove(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].is_null_ref() {
        return Err(npe(vm));
    }
    require_payload!(vm, a[0] => Native::Lru { entries, .. });
    let count = entries.len();
    for i in 0..count {
        require_payload!(vm, a[0] => Native::Lru { entries, .. });
        let Some(&(key, _)) = entries.get(i) else {
            break;
        };
        if key == a[1] || java_equals(vm, a[1], key)? {
            // Guest equals may re-enter this cache.
            require_payload!(mut vm, a[0] => Native::Lru { entries, .. });
            if let Some(pos) = entries.iter().position(|(k, _)| *k == key) {
                return Ok(entries.remove(pos).1);
            }
            break;
        }
    }
    Ok(JValue::Null)
}

fn insert(vm: &mut Vm, a: &[JValue], value: JValue) -> R {
    require_payload!(mut vm, a[0] => Native::Lru { capacity, entries });
    if entries.len() == *capacity {
        entries.remove(0);
    }
    entries.push((a[1], value));
    Ok(JValue::Null)
}

pub(super) fn get(vm: &mut Vm, a: &[JValue]) -> R {
    let value = remove(vm, a)?;
    if !value.is_null_ref() {
        insert(vm, a, value)?;
    }
    Ok(value)
}

pub(super) fn put(vm: &mut Vm, a: &[JValue]) -> R {
    if a[2].is_null_ref() {
        return Err(npe(vm));
    }
    let old = remove(vm, a)?;
    insert(vm, a, a[2])?;
    Ok(old)
}

pub(super) fn size(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(vm, a[0] => Native::Lru { entries, .. });
    Ok(JValue::Int(entries.len() as i32))
}

pub(super) fn clear(vm: &mut Vm, a: &[JValue]) -> R {
    require_payload!(mut vm, a[0] => Native::Lru { entries, .. });
    entries.clear();
    Ok(JValue::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn read_promotes_and_replace_returns_previous_value() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let cache = alloc(&mut vm, "Landroid/util/LruCache;", Native::Opaque).unwrap();
        init(&mut vm, &[cache, JValue::Int(2)]).unwrap();
        let [a, b, c] = ["a", "b", "c"].map(|s| new_str(&mut vm, s));
        put(&mut vm, &[cache, a, b]).unwrap();
        put(&mut vm, &[cache, b, c]).unwrap();
        assert_eq!(get(&mut vm, &[cache, a]).unwrap(), b);
        put(&mut vm, &[cache, c, c]).unwrap();
        assert_eq!(get(&mut vm, &[cache, b]).unwrap(), JValue::Null);
        assert_eq!(put(&mut vm, &[cache, a, c]).unwrap(), b);
        assert_eq!(remove(&mut vm, &[cache, a]).unwrap(), c);
        clear(&mut vm, &[cache]).unwrap();
        assert_eq!(size(&mut vm, &[cache]).unwrap(), JValue::Int(0));
    }
}
