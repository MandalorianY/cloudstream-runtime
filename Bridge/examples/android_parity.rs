//! Run the local framework fixture, not a provider or an Android SDK stub jar.
use dexvm::{
    dex::DexFile,
    vm::{value::JValue, Vm},
};

fn main() -> Result<(), String> {
    let path = std::env::args_os().nth(1).ok_or("expected classes.dex")?;
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    let dex = DexFile::parse(&data).map_err(|e| e.to_string())?;
    let mut vm = Vm::new(vec![dex], Box::new(std::io::stdout())).map_err(|e| e.to_string())?;
    vm.invoke_static(
        "LFrameworkProbe;",
        "main",
        "([Ljava/lang/String;)V",
        vec![JValue::Null],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}
