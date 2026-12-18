use dexvm::dex::DexFile;
use dexvm::vm::error::JvmError;
use dexvm::vm::value::JValue;
use dexvm::vm::Vm;
use dexvm::{Context, SandboxOptions};
#[path = "dexcli/inspection.rs"]
mod inspection;
use inspection::{audit_api_coverage, disassemble, list_classes, proto_sig, refs_of};
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut path: Option<String> = None;
    let mut show_types = false;
    let mut show_classes = false;
    let mut api_coverage = false;
    let mut show_methods: Option<String> = None;
    let mut refs_target: Option<String> = None;
    let mut show_code: Option<(String, String)> = None;
    let mut run: Option<(String, String, Vec<i32>)> = None;
    let mut calls: Vec<(String, String, Vec<i32>)> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--types" => show_types = true,
            "--classes" => show_classes = true,
            "--api-coverage" => api_coverage = true,
            "--code" => {
                i += 1;
                let class = args.get(i).cloned().unwrap_or_default();
                i += 1;
                let method = args.get(i).cloned().unwrap_or_default();
                show_code = Some((class, method));
            }
            "--methods" => {
                i += 1;
                show_methods = args.get(i).cloned();
            }
            "--refs" => {
                i += 1;
                let cls = args.get(i).cloned().unwrap_or_default();
                refs_target = Some(cls);
            }
            "--run" => {
                i += 1;
                let class = args.get(i).cloned().unwrap_or_default();
                i += 1;
                let method = args.get(i).cloned().unwrap_or_default();
                let mut ints = Vec::new();
                while args.get(i + 1).is_some() && args[i + 1].parse::<i32>().is_ok() {
                    i += 1;
                    ints.push(args[i].parse().unwrap());
                }
                run = Some((class, method, ints));
            }
            "--call" => {
                i += 1;
                let class = args.get(i).cloned().unwrap_or_default();
                i += 1;
                let method = args.get(i).cloned().unwrap_or_default();
                let mut ints = Vec::new();
                while args.get(i + 1).is_some() && args[i + 1].parse::<i32>().is_ok() {
                    i += 1;
                    ints.push(args[i].parse().unwrap());
                }
                calls.push((class, method, ints));
            }
            a => path = Some(a.to_string()),
        }
        i += 1;
    }
    let path = path.unwrap_or_else(|| {
        eprintln!("usage: dexcli [--types] [--classes] [--api-coverage] [--methods <class>] [--code <class> <method>] [--run <class> <method> [ints...]] [--call ...] <file.dex|file.apk>");
        std::process::exit(2);
    });
    let data = std::fs::read(&path).unwrap_or_else(|e| {
        eprintln!("open {path}: {e}");
        std::process::exit(1);
    });
    let mut ctx = match Context::new_with(&data, SandboxOptions::allow_all()) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{path}: {e}");
            std::process::exit(1);
        }
    };
    {
        let dex = ctx.dex();
        println!("dex: {} bytes", dex.data.len());
        println!(
            "strings={} types={} protos={} fields={} methods={} classes={}",
            dex.strings.len(),
            dex.types.len(),
            dex.protos.len(),
            dex.fields.len(),
            dex.methods.len(),
            dex.classes.len(),
        );
        if show_types {
            let defined: std::collections::HashSet<u32> =
                dex.classes.iter().map(|c| c.class_idx).collect();
            println!("-- external (host API) types referenced:");
            for (i, _t) in dex.types.iter().enumerate() {
                if !defined.contains(&(i as u32)) {
                    println!("  {i}: {}", dex.type_descriptor(i as u32));
                }
            }
        }
        if show_classes {
            println!("-- classes:");
            list_classes(dex);
        }
    }
    if api_coverage {
        audit_api_coverage(ctx.vm());
    }
    let dex = ctx.dex();
    if let Some(desc) = refs_target {
        let mut desc = desc;
        if !desc.starts_with('L') && !desc.starts_with('[') {
            desc = format!("L{desc}");
        }
        if !desc.ends_with(';') {
            desc.push(';');
        }
        refs_of(dex, &desc);
    }
    if let Some(desc) = show_methods {
        let desc = if desc.ends_with(';') {
            desc
        } else {
            format!("{desc};")
        };
        if let Some(def_idx) = dex.class_by_descriptor(&desc) {
            let c = &dex.classes[def_idx];
            println!("-- class {desc}:");
            let print_m = |label: &str, list: &Vec<dexvm::dex::EncodedMethod>| {
                for em in list {
                    let m = dex.methods.at(em.method_idx as usize);
                    let sig = proto_sig(dex, m.proto);
                    println!(
                        "  {label} {} {}{}",
                        sig,
                        &dex.strings[m.name as usize],
                        if em.code.is_some() { "" } else { " (native)" }
                    );
                }
            };
            if let Ok(Some(cd)) = dex.class_data(c) {
                print_m("direct  ", &cd.direct_methods);
                print_m("virtual ", &cd.virtual_methods);
            }
        } else {
            eprintln!("class not found: {desc}");
            std::process::exit(1);
        }
    }
    if let Some((class, method)) = show_code {
        let class = if class.ends_with(';') {
            class
        } else {
            format!("{class};")
        };
        disassemble(dex, &class, &method);
    }
    let mut sequence: Vec<(String, String, Vec<i32>)> = Vec::new();
    if let Some((class, method, ints)) = run {
        let class = if class.ends_with(';') {
            class
        } else {
            format!("{class};")
        };
        sequence.push((class, method, ints));
    }
    for (class, method, ints) in calls {
        let class = if class.ends_with(';') {
            class
        } else {
            format!("{class};")
        };
        sequence.push((class, method, ints));
    }
    for (class, method, ints) in sequence {
        let args: Vec<JValue> = ints.into_iter().map(JValue::Int).collect();
        let v = match ctx.call(&class, &method, &args) {
            Ok(v) => v,
            Err(e) => {
                print_call_error(&mut ctx, e);
                continue;
            }
        };
        let shown = display_value(ctx.vm(), v);
        println!("{method} => {shown}");
    }
}

fn display_value(vm: &mut Vm, v: JValue) -> String {
    use dexvm::vm::object::Native;
    match v {
        JValue::Obj(o) => match &vm.arena.objects[o as usize].native {
            Some(Native::Str(s)) => format!("Obj(\"{s}\")"),
            Some(Native::Request {
                url,
                method,
                headers,
                body,
            }) => {
                format!("Request(method={method}, url={url}, headers={headers:?}, body={body:?})")
            }
            Some(Native::HttpUrl(url)) => format!("HttpUrl(\"{url}\")"),
            Some(Native::FormBody(fields)) => format!("FormBody({fields:?})"),
            _ => format!("Obj({o})"),
        },
        other => format!("{other:?}"),
    }
}

fn print_call_error(ctx: &mut Context, e: JvmError) {
    use dexvm::vm::object::Native;
    match e {
        JvmError::Uncaught(o) => {
            let vm = ctx.vm();
            let obj = &vm.arena.objects[o as usize];
            let class = vm.class_desc_str(obj.class);
            let msg = match &obj.native {
                Some(Native::Throwable { message, .. }) => message.clone(),
                _ => None,
            };
            eprintln!(
                "uncaught {class}{}",
                msg.map(|m| format!(": {m}")).unwrap_or_default()
            );
            std::process::exit(1);
        }
        e => {
            eprintln!("runtime error: {e}");
            std::process::exit(1);
        }
    }
}
