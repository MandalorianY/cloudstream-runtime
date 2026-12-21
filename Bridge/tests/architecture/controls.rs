//! Exercise the real policies against an offline Cargo workspace. No guest code runs.
use super::*;
use std::fs;

#[test]
fn policies_reject_forbidden_edges_and_allow_composition() {
    let root = std::env::temp_dir().join(format!("runtime-arch-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    struct Cleanup<'a>(&'a Path);
    impl Drop for Cleanup<'_> {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(self.0);
        }
    }
    let _cleanup = Cleanup(&root);
    let write = |path: &str, content: &str| {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    };
    write(
        "Cargo.toml",
        r#"[workspace]
members = ["Core","Vendor/dexvm","Libraries/media","Adapters/*","Bridge"]
resolver = "2"
"#,
    );
    for (dir, name, deps, source) in [
        ("Vendor/dexvm", "vm", "", "pub struct Vm;"),
        (
            "Core",
            "core_fixture",
            r#"vm={path="../Vendor/dexvm"}"#,
            "pub use vm::Vm;",
        ),
        ("Libraries/media", "media", "", "pub struct Media;"),
        ("Adapters/Other", "other", "", "pub struct Other;"),
        (
            "Adapters/Cloudstream",
            "adapter",
            r#"alias={package="other",path="../Other"}"#,
            "pub use alias::Other; pub mod catalog; pub mod playback; pub mod settings;",
        ),
        (
            "Bridge",
            "bridge",
            r#"adapter={path="../Adapters/Cloudstream"}"#,
            "pub mod adapters; mod pending;",
        ),
    ] {
        write(&format!("{dir}/Cargo.toml"), &format!("[package]\nname='{name}'\nversion='0.1.0'\nedition='2021'\n[dependencies]\n{deps}\n"));
        write(&format!("{dir}/src/lib.rs"), source);
    }
    write(
        "Adapters/Cloudstream/src/catalog/mod.rs",
        "pub use crate::playback::Link;",
    );
    write(
        "Adapters/Cloudstream/src/playback/mod.rs",
        "pub struct Link;",
    );
    write(
        "Adapters/Cloudstream/src/settings/mod.rs",
        "pub struct Settings;",
    );
    write("Bridge/src/adapters.rs", "pub use adapter::Other;");
    write("Bridge/src/pending/mod.rs", "mod left; mod right;");
    write(
        "Bridge/src/pending/left.rs",
        "use super::right::Right; pub struct Left; use adapter::Other;",
    );
    write(
        "Bridge/src/pending/right.rs",
        "use super::left::Left; pub struct Right;",
    );

    for (rule, from, to) in [
        (
            layers(&root).check(),
            "Adapters/Cloudstream",
            "Adapters/Other",
        ),
        (features(&root).check(), "catalog", "playback"),
    ] {
        let violations = rule.unwrap();
        assert_eq!(violations.len(), 1, "{violations:?}");
        let edge = violations[0].as_layer_dependency().unwrap();
        assert_eq!(
            (edge.source_layer.as_str(), edge.target_layer.as_str()),
            (from, to)
        );
    }
    let violations = generic_bridge(&root).check().unwrap();
    assert_eq!(violations.len(), 1, "{violations:?}");
    let edge = &violations[0].as_file_dependency().unwrap().dependency;
    assert_eq!(edge.source_label, "Bridge/src/pending/left.rs");
    assert_eq!(edge.target_label, "Adapters/Cloudstream/src/lib.rs");
    let cycles = peer_cycles(&root, "Bridge/src/**");
    assert_eq!(cycles.len(), 1, "{cycles:?}");
    assert!(cycles[0].contains("pending/left.rs") && cycles[0].contains("pending/right.rs"));
}
