//! Dynamic proxies are ordinary, VM-local guest classes. Only the forwarding
//! thunk is native; methods, arguments, handlers and exceptions remain guest data.
use super::*;
use crate::dex::EncodedValue;
use crate::vm::class::{Method, ACC_FINAL, ACC_PUBLIC};
use std::collections::{HashMap, HashSet};

const PROXY: &str = "Ljava/lang/reflect/Proxy;";
const HANDLER: &str = "Ljava/lang/reflect/InvocationHandler;";
const INVOKE: &str =
    "(Ljava/lang/Object;Ljava/lang/reflect/Method;[Ljava/lang/Object;)Ljava/lang/Object;";

// Generated classes live for the lifetime of the VM, unlike instances.
const MAX_CLASSES: usize = 64;
const MAX_INTERFACES: usize = 128;
const MAX_METHODS: usize = 512;

fn matches_type(vm: &mut Vm, value: JValue, desc: &str) -> Result<bool, NatErr> {
    let JValue::Obj(id) = value else {
        return Ok(false);
    };
    let Some(actual) = vm.arena.get(id).map(|object| object.class) else {
        return Ok(false);
    };
    let target = vm.ensure_class_by_desc(desc).map_err(nat_fatal)?;
    vm.is_assignable(actual, target).map_err(nat_fatal)
}

pub(super) fn is_proxy_class(vm: &mut Vm, a: &[JValue]) -> R {
    if a[0].is_null_ref() {
        return Err(npe(vm));
    }
    let found = matches!(
        payload(vm, a[0]),
        Some(Native::ClassObj(ClassOrPrim::Class(c))) if vm.proxy_interfaces.contains_key(c)
    );
    Ok(JValue::Int(i32::from(found)))
}

pub(super) fn get_handler(vm: &mut Vm, a: &[JValue]) -> R {
    if a[0].is_null_ref() {
        return Err(npe(vm));
    }
    let JValue::Obj(id) = a[0] else {
        return Err(iae(vm, "not a proxy"));
    };
    if !vm
        .arena
        .get(id)
        .is_some_and(|obj| vm.proxy_interfaces.contains_key(&obj.class))
    {
        return Err(iae(vm, "not a proxy"));
    }
    vm.instance_field(id, "h").ok_or_else(|| npe(vm))
}

pub(super) fn new_proxy(vm: &mut Vm, a: &[JValue]) -> R {
    if a[1].is_null_ref() || a[2].is_null_ref() {
        return Err(npe(vm));
    }
    if !matches_type(vm, a[2], HANDLER)?
        || (!a[0].is_null_ref() && !matches_type(vm, a[0], "Ljava/lang/ClassLoader;")?)
    {
        return Err(iae(vm, "invalid proxy loader or handler"));
    }
    let Some(Native::Array(ArrayData::Obj(values))) = payload(vm, a[1]) else {
        return Err(iae(vm, "interface array required"));
    };
    if values.len() > MAX_INTERFACES {
        return Err(iae(vm, "too many proxy interfaces"));
    }
    let mut interfaces = Vec::with_capacity(values.len());
    for &value in values {
        if value.is_null_ref() {
            return Err(npe(vm));
        }
        let Some(Native::ClassObj(ClassOrPrim::Class(id))) = payload(vm, value) else {
            return Err(iae(vm, "interface class required"));
        };
        if !vm.classes[*id as usize].is_interface || interfaces.contains(id) {
            return Err(iae(vm, "invalid or duplicate proxy interface"));
        }
        interfaces.push(*id);
    }
    // A VM has one guest class namespace; Class.getClassLoader produces handles
    // into it, never a way to load host code or share a class between VMs.
    let cached = vm
        .proxy_interfaces
        .keys()
        .copied()
        .find(|&cid| vm.classes[cid as usize].interfaces == interfaces);
    let cid = match cached {
        Some(cid) => cid,
        None => define_proxy(vm, interfaces)?,
    };
    let obj = vm.alloc_instance(cid).map_err(nat_fatal)?;
    if !vm.instance_field_set(obj, "h", a[2]) {
        return Err(iae(vm, "missing proxy handler slot"));
    }
    Ok(JValue::Obj(obj))
}

// Object supplies only these three declarations, even when an interface
// redeclares them. Other public Object methods retain their original dispatch.
fn forwarded(vm: &Vm, method: &Method, object: u32) -> bool {
    if method.static_method
        || method.access_flags & ACC_PUBLIC == 0
        || vm.str_of(method.name).starts_with('<')
    {
        return false;
    }
    method.class != object
        || matches!(
            (vm.str_of(method.name), vm.str_of(method.sig)),
            ("hashCode", "()I")
                | ("equals", "(Ljava/lang/Object;)Z")
                | ("toString", "()Ljava/lang/String;")
        )
}

fn define_proxy(vm: &mut Vm, interfaces: Vec<u32>) -> Result<u32, NatErr> {
    if vm.proxy_interfaces.len() >= MAX_CLASSES {
        return Err(iae(vm, "proxy class limit reached"));
    }
    let object = vm
        .ensure_class_by_desc("Ljava/lang/Object;")
        .map_err(nat_fatal)?;
    let base = vm.ensure_class_by_desc(PROXY).map_err(nat_fatal)?;
    let mut order = vec![object];
    let mut stack: Vec<_> = interfaces.iter().rev().copied().collect();
    while let Some(cid) = stack.pop() {
        if order.contains(&cid) {
            continue;
        }
        let parents = &vm.classes[cid as usize].interfaces;
        if order.len() + stack.len() + parents.len() > MAX_INTERFACES {
            return Err(iae(vm, "proxy hierarchy too large"));
        }
        order.push(cid);
        stack.extend(parents.iter().rev().copied());
    }
    let mut signatures = HashSet::new();
    let mut returns: HashMap<_, Vec<u32>> = HashMap::new();
    let mut methods = Vec::new();
    for &cid in &order {
        for m in &vm.classes[cid as usize].methods {
            if !forwarded(vm, m, object) || !signatures.insert((m.name, m.sig)) {
                continue;
            }
            if methods.len() >= MAX_METHODS {
                return Err(iae(vm, "too many proxy methods"));
            }
            let key = (m.name, m.args.as_slice());
            returns.entry(key).or_default().push(m.ret);
            methods.push((m.name, m.sig));
        }
    }
    let duplicates = returns
        .into_values()
        .filter(|group| group.len() > 1)
        .collect::<Vec<_>>();
    for group in duplicates {
        check_covariance(vm, group)?;
    }

    // Only DEX classes carry complete visibility flags. Package-private guest
    // interfaces must share a package with one another and the generated class.
    let mut package = None;
    for &cid in &interfaces {
        let interface = &vm.classes[cid as usize];
        let desc = vm.str_of(interface.descriptor);
        if interface.access_flags & ACC_PUBLIC == 0 && vm.class_location(desc).is_some() {
            let prefix = &desc[..desc.rfind('/').map_or(1, |i| i + 1)];
            if package.replace(prefix).is_some_and(|old| old != prefix) {
                return Err(iae(
                    vm,
                    "non-public proxy interfaces from different packages",
                ));
            }
        }
    }
    let public = if package.is_none() { ACC_PUBLIC } else { 0 };
    let name = format!(
        "{}$Proxy{};",
        package.unwrap_or("Ldexvm/internal/"),
        vm.proxy_interfaces.len()
    );
    let id = vm.intern(&name);
    if vm.class_by_desc.contains_key(&id)
        || vm.class_location(&name).is_some()
        || vm.shim_or_native(&name)
    {
        return Err(iae(vm, "proxy class name already in use"));
    }
    let cid = vm.define_host_class(&name).map_err(nat_fatal)?;
    let fields = vm.classes[base as usize].instance_fields.clone();
    let class = &mut vm.classes[cid as usize];
    class.superclass = Some(base);
    class.interfaces = interfaces;
    class.access_flags = public | ACC_FINAL;
    class.instance_fields = fields;
    for (method, sig) in methods {
        let method = vm.str_of(method).to_owned();
        let sig = vm.str_of(sig).to_owned();
        vm.register_platform_method(&name, &method, &sig, true, rooted_native!(dispatch))
            .map_err(nat_fatal)?;
    }
    vm.proxy_interfaces.insert(cid, order);
    Ok(cid)
}

// Methods differing only in return type must admit one declaration whose
// reference return is assignable to all the others. Primitives must match.
fn check_covariance(vm: &mut Vm, returns: Vec<u32>) -> Result<(), NatErr> {
    let mut classes = Vec::new();
    for ret in returns {
        if vm.str_of(ret).len() == 1 {
            return Err(iae(vm, "incompatible primitive proxy returns"));
        }
        classes.push(vm.ensure_class_by_desc_id(ret).map_err(nat_fatal)?);
    }
    'candidate: for &candidate in &classes {
        for &target in &classes {
            if !vm.is_assignable(candidate, target).map_err(nat_fatal)? {
                continue 'candidate;
            }
        }
        return Ok(());
    }
    Err(iae(vm, "incompatible reference proxy returns"))
}

fn dispatch(vm: &mut Vm, args: &[JValue]) -> R {
    let Some((desc, name, sig)) = vm.native_method() else {
        return Err(iae(vm, "missing proxy invocation"));
    };
    let Some(&cid) = vm.class_by_desc.get(&desc) else {
        return Err(iae(vm, "unknown proxy"));
    };
    let Some(order) = vm.proxy_interfaces.get(&cid) else {
        return Err(iae(vm, "unknown proxy"));
    };
    let methods = order
        .iter()
        .filter_map(|&owner| {
            let class = &vm.classes[owner as usize];
            let &slot = class.dispatch.get(&(name, sig))?;
            forwarded(vm, &class.methods[slot as usize], order[0]).then_some((owner, slot))
        })
        .collect::<Vec<_>>();
    let Some(&(class, slot)) = methods.first() else {
        return Err(iae(vm, "unknown proxy method"));
    };
    let method = &vm.classes[class as usize].methods[slot as usize];
    let types = method.args.clone();
    let ret = vm.str_of(method.ret).to_owned();
    if args.len() != types.len() + 1 {
        return Err(iae(vm, "wrong proxy argument count"));
    }
    let handler = get_handler(vm, args)?;
    let reflected = alloc(
        vm,
        "Ljava/lang/reflect/Method;",
        Native::ReflectMethod { class, slot },
    )?;
    let params = if types.is_empty() {
        JValue::Null
    } else {
        let mut boxed = Vec::with_capacity(types.len());
        for (t, &arg) in types.into_iter().zip(&args[1..]) {
            let desc = vm.str_of(t).to_owned();
            let value = match (desc.as_str(), arg) {
                ("F", JValue::Int(bits)) => JValue::Float(f32::from_bits(bits as u32)),
                ("D", JValue::Long(bits)) => JValue::Double(f64::from_bits(bits as u64)),
                (_, value) => value,
            };
            boxed.push(box_reflection_value(vm, &desc, value)?);
        }
        object_array(vm, "Ljava/lang/Object;", boxed)?
    };
    let value = match inv_virt(vm, handler, "invoke", INVOKE, &[args[0], reflected, params]) {
        Err(NatErr::Throw(id)) => return propagate(vm, id, &methods),
        result => result?,
    };
    if ret == "V" {
        return Ok(JValue::Null);
    }
    if ret.len() == 1 {
        if value.is_null_ref() {
            return Err(npe(vm));
        }
        if let Some(unboxed) = unbox_exact(vm, &ret, value) {
            return Ok(unboxed);
        }
    } else if value.is_null_ref() {
        return Ok(JValue::Null);
    } else if matches_type(vm, value, &ret)? {
        return Ok(value);
    }
    Err(guest_exception(
        vm,
        "Ljava/lang/ClassCastException;",
        "proxy return type mismatch",
    ))
}

fn propagate(vm: &mut Vm, id: u32, methods: &[(u32, u32)]) -> R {
    let cause = JValue::Obj(id);
    if matches_type(vm, cause, "Ljava/lang/RuntimeException;")?
        || matches_type(vm, cause, "Ljava/lang/Error;")?
    {
        return Err(NatErr::Throw(id));
    }
    // A checked exception must be legal under every matching declaration.
    for &(class, slot) in methods {
        if !declares(vm, class, slot, cause)? {
            let wrapper = alloc(
                vm,
                "Ljava/lang/reflect/UndeclaredThrowableException;",
                Native::Throwable {
                    trace: vm.guest_trace(),
                    cause,
                    message: None,
                },
            )?;
            return Err(NatErr::Throw(wrapper.as_obj()));
        }
    }
    Err(NatErr::Throw(id))
}

fn declares(vm: &mut Vm, class: u32, slot: u32, cause: JValue) -> Result<bool, NatErr> {
    let m = &vm.classes[class as usize].methods[slot as usize];
    let Some((dex_idx, def, index)) = members::dex_method(vm, m)? else {
        let desc = vm.str_of(vm.classes[class as usize].descriptor);
        let ty = match (desc, vm.str_of(m.name)) {
            ("Ljava/lang/AutoCloseable;", "close")
            | ("Ljava/util/concurrent/Callable;", "call") => "Ljava/lang/Exception;",
            ("Ljava/io/Closeable;", "close") | ("Ljava/lang/Appendable;", "append") => {
                "Ljava/io/IOException;"
            }
            ("Ljava/lang/reflect/InvocationHandler;", "invoke") => "Ljava/lang/Throwable;",
            _ => return Ok(false),
        };
        return matches_type(vm, cause, ty);
    };
    let dex = vm.dex_at(dex_idx);
    let Some(throws) = dex
        .method_annotation(&dex.classes[def], index, "Ldalvik/annotation/Throws;", 2)
        .map_err(|error| nat_fatal(JvmError::Resolution(error.to_string())))?
    else {
        return Ok(false);
    };
    for (_, value) in throws.elements {
        let EncodedValue::Array(types) = value else {
            continue;
        };
        for ty in types {
            let EncodedValue::Type(t) = ty else { continue };
            if (t as usize) >= vm.dex_at(dex_idx).types.len() {
                return Err(iae(vm, "invalid declared exception"));
            }
            let desc = vm.dex_at(dex_idx).type_descriptor(t).to_owned();
            if matches_type(vm, cause, &desc)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}
