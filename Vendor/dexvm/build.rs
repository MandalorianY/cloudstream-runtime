// Select linked providers once. Guest shims depend on capabilities, not OS names.
fn main() {
    let apple = std::env::var("CARGO_CFG_TARGET_VENDOR").as_deref() == Ok("apple");
    for (feature, backend) in [
        ("NATIVE_GRAPHICS", "vm_graphics"),
        ("NATIVE_CRYPTO", "vm_crypto"),
        ("SYSTEM_TIMEZONE", "vm_timezone"),
    ] {
        println!("cargo:rustc-check-cfg=cfg({backend})");
        if apple && std::env::var_os(format!("CARGO_FEATURE_{feature}")).is_some() {
            println!("cargo:rustc-cfg={backend}");
        }
    }
}
