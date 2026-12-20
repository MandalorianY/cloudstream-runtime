//! Optional Cloudstream provider callback for an initial, complete season.
use dexvm::vm::value::JValue;
use dexvm::vm::{FieldRef, NatErr, NativeEntry, Vm};
use serde_json::{json, Value};

const COLLECTOR: &str = "Lapp/cloudstream/DetailsPreviewCollector;";
pub const METHOD: &str = "loadWithDetailsPreview";
pub const SCOPED_METHOD: &str = "loadSeasonDetails";
pub const SCOPED_SIGNATURE: &str =
    "(Ljava/lang/String;ILkotlin/coroutines/Continuation;)Ljava/lang/Object;";
const SIGNATURE: &str = "(Ljava/lang/String;Lkotlin/jvm/functions/Function1;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;";

const SEASON_SIGNATURE: &str = "(Ljava/lang/String;ILkotlin/jvm/functions/Function1;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;";

pub fn invocation(
    vm: &mut Vm,
    provider: u32,
    url: JValue,
    preferred_season: Option<i32>,
) -> Result<Option<(&'static str, Vec<JValue>)>, NatErr> {
    if vm.event_sink.is_none() {
        return Ok(None);
    }
    let signature =
        if preferred_season.is_some() && supports(vm, provider, METHOD, SEASON_SIGNATURE) {
            SEASON_SIGNATURE
        } else if supports(vm, provider, METHOD, SIGNATURE) {
            SIGNATURE
        } else {
            return Ok(None);
        };
    let interface = vm
        .ensure_class_by_desc("Lkotlin/jvm/functions/Function1;")
        .map_err(NatErr::Fatal)?;
    let class = vm.define_host_class(COLLECTOR).map_err(NatErr::Fatal)?;
    vm.classes[class as usize].interfaces.push(interface);
    let object = vm.alloc_instance(class).map_err(NatErr::Fatal)?;
    vm.arena.objects[object as usize]
        .fields
        .extend([JValue::Int(0), url]);
    let callback = JValue::Obj(object);
    let args = match preferred_season {
        Some(season) if signature == SEASON_SIGNATURE => {
            vec![url, JValue::Int(season), callback, JValue::Null]
        }
        _ => vec![url, callback, JValue::Null],
    };
    Ok(Some((signature, args)))
}

pub fn supports(vm: &mut Vm, provider: u32, name: &str, signature: &str) -> bool {
    let name = vm.intern(name);
    let signature = vm.intern(signature);
    let mut class = Some(vm.arena.objects[provider as usize].class);
    while let Some(id) = class {
        let resolved = &vm.classes[id as usize];
        if resolved.dispatch.contains_key(&(name, signature)) {
            return true;
        }
        class = resolved.superclass;
    }
    false
}

fn capture(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let object = args[0].as_obj() as usize;
    if vm.arena.objects[object].fields.first() == Some(&JValue::Int(0)) {
        vm.arena.objects[object].fields[0] = JValue::Int(1);
        if let Some(emit) = vm.event_sink.clone() {
            // Leave room for the event envelope and the callback transport's 512 KiB ceiling.
            let bytes = crate::jsoncodec::encode_bounded_bytes(vm, args[1], 0, 400 * 1024);
            if let Some(mut value) = bytes
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            {
                if let Some(duration) = crate::newpipe::detail_lengths::current(vm) {
                    duration.apply(&mut value);
                }
                let locator = vm.arena.objects[object].fields.get(1).copied();
                crate::canonical::normalize_result(
                    crate::operation::Operation::Details,
                    &mut value,
                    locator.and_then(|v| vm.str_ref_of_jvalue(v)),
                    None,
                );
                emit(&json!({"runtimeEvent": value}));
            }
        }
    }
    let class_desc = vm.intern("Lkotlin/Unit;");
    let name = vm.intern("INSTANCE");
    vm.static_field_get(FieldRef {
        class_desc,
        name,
        ty: class_desc,
    })
    .map_err(NatErr::Fatal)
}

pub const TABLE: &[NativeEntry] = &[NativeEntry {
    class: COLLECTOR,
    name: "invoke",
    sig: "(Ljava/lang/Object;)Ljava/lang/Object;",
    instance: true,
    f: capture,
}];
