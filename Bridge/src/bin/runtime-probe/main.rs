//! Runtime probe CLI. Catalog modes use the production adapter; manual runs are separate.
use std::collections::BTreeSet;

mod direct;
mod probe_compatibility;
#[path = "../../tool_sdk.rs"]
mod tool_sdk;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args
        .first()
        .is_some_and(|argument| argument == "--stdlib-native-classes")
    {
        return print_stdlib_native_classes();
    }
    if let Some(mode @ ("--compatibility-offline" | "--compatibility-observations")) =
        args.first().map(String::as_str)
    {
        return probe_compatibility::run(&args[1..], None, mode == "--compatibility-observations");
    }
    if args
        .first()
        .is_some_and(|argument| argument == "--compatibility-headless")
    {
        let [_, python, worker, ..] = args.as_slice() else {
            return Err("missing desktop HTTP transport".into());
        };
        return probe_compatibility::run(&args[3..], Some((python, worker)), false);
    }
    direct::run(&args)
}

fn print_stdlib_native_classes() -> Result<(), Box<dyn std::error::Error>> {
    let mut vm = dexvm::vm::Vm::new(Vec::new(), Box::new(std::io::sink()))?;
    vm.register_natives();
    let mut classes: BTreeSet<_> = dexvm::vm::class::SHIM_CLASSES
        .iter()
        .map(|shim| shim.desc)
        .collect();
    classes.extend(vm.natives.keys().map(|&(class, _, _)| vm.str_of(class)));
    for class in classes
        .into_iter()
        .filter(|class| class.starts_with("Lkotlin/"))
    {
        println!("{}.class", &class[1..class.len() - 1]);
    }
    Ok(())
}
