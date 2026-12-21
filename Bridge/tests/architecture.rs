//! ArchUnitRust owns Rust source rules. Manifest and host checks run separately.
use archunit::{
    assert_passes, pattern, project_files_in, project_layers_in, Checkable, ImportKind,
};
use std::path::Path;

#[path = "architecture/controls.rs"]
mod controls;

fn workspace() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

fn layers(root: &Path) -> impl Checkable {
    let mut rule = project_layers_in(root)
        .layer("vm")
        .defined_by("Vendor/dexvm/src/**")
        .layer("core")
        .defined_by("Core/src/**")
        .layer("libraries")
        .defined_by("Libraries/**")
        .layer("bridge")
        .defined_by("Bridge/src/**")
        .where_layer("vm")
        .may_only_depend_on_layers(&[])
        .where_layer("libraries")
        .may_only_depend_on_layers(&[])
        .where_layer("core")
        .may_only_depend_on_layers(&["vm"]);
    // A single Adapters/** layer would silently permit sibling imports.
    let mut adapters = std::fs::read_dir(root.join("Adapters"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|dir| dir.join("Cargo.toml").is_file())
        .collect::<Vec<_>>();
    assert!(!adapters.is_empty(), "no adapter crates found");
    adapters.sort();
    for dir in adapters {
        let name = dir
            .strip_prefix(root)
            .unwrap()
            .to_str()
            .unwrap()
            .replace('\\', "/");
        rule = rule
            .layer(&name)
            .defined_by(format!("{name}/**"))
            .where_layer(&name)
            .may_only_depend_on_layers(&["core", "vm"]);
    }
    rule
}

#[test]
fn runtime_layers_follow_dependency_direction() {
    assert_passes!(layers(workspace()));
}

fn features(root: &Path) -> impl Checkable {
    project_layers_in(root)
        .layer("catalog")
        .defined_by("Adapters/Cloudstream/src/catalog/**")
        .layer("playback")
        .defined_by("Adapters/Cloudstream/src/playback/**")
        .layer("settings")
        .defined_by("Adapters/Cloudstream/src/settings/**")
        // Inline contract tests call the public facade, not dispatch internals.
        .layer("dispatch")
        .defined_by("Adapters/Cloudstream/src/operations/**")
        .where_layer("catalog")
        .may_only_depend_on_layers(&[])
        .where_layer("playback")
        .may_only_depend_on_layers(&[])
        .where_layer("settings")
        .may_only_depend_on_layers(&[])
}

#[test]
fn cloudstream_features_stay_independent() {
    assert_passes!(features(workspace()));
}

fn generic_bridge(root: &Path) -> impl Checkable {
    project_files_in(root)
        .in_path(pattern("Bridge/src/**").except_all([
            "Bridge/src/lib.rs",
            "Bridge/src/adapters.rs",
            "Bridge/src/cloudstream_ffi.rs",
            "Bridge/src/bin/**",
            "Bridge/src/boundary_tests.rs",
            "Bridge/src/tool_sdk.rs",
        ]))
        .should_not()
        .depend_on_files()
        .in_path("Adapters/**")
}

#[test]
fn generic_bridge_does_not_import_ecosystem_code() {
    assert_passes!(generic_bridge(workspace()));
}

// Rust's foo.rs (or foo/mod.rs) and foo/* implement one module. A path
// through its own parent is not a cycle between independently owned modules.
// A peer-only subcycle is reported separately by ArchUnitRust.
fn within_one_module(path: &[String]) -> bool {
    path.iter().any(|file| {
        let source = Path::new(file);
        let children = if source.ends_with("mod.rs") {
            source.parent().unwrap().to_owned()
        } else {
            source.with_extension("")
        };
        path.iter()
            .all(|other| other == file || Path::new(other).starts_with(&children))
    })
}

fn peer_cycles(root: &Path, scope: &str) -> Vec<String> {
    let rule = project_files_in(root)
        .in_path(pattern(scope).except_with_name("lib.rs"))
        .should()
        .have_no_cycles()
        .excluding_dependency_kinds([ImportKind::Mod]);
    rule.check()
        .expect("cycle analysis failed")
        .iter()
        .filter_map(|violation| {
            let cycle = violation
                .as_cycle()
                .unwrap_or_else(|| panic!("invalid cycle scope: {violation:?}"));
            (!within_one_module(&cycle.path)).then(|| cycle.path.join(" -> "))
        })
        .collect()
}

#[test]
fn nested_modules_are_acyclic_between_peers() {
    for scope in [
        "Bridge/src/**",
        "Core/src/**",
        "Adapters/**",
        "Libraries/**",
    ] {
        let cycles = peer_cycles(workspace(), scope);
        assert!(cycles.is_empty(), "{}", cycles.join("\n"));
    }
}

// Retain the stricter checks at crate roots and within the subtitle library.
fn assert_acyclic_peers(scope: &str) {
    let rule = project_files_in(workspace())
        .in_path(pattern(scope).except_with_name("lib.rs"))
        .should()
        .have_no_cycles();
    assert_passes!(rule);
}

#[test]
fn subtitle_implementation_modules_are_acyclic() {
    assert_acyclic_peers("Libraries/Media/Subtitles/src/**");
}

#[test]
fn bridge_peers_are_acyclic() {
    assert_acyclic_peers("Bridge/src/*.rs");
}

#[test]
fn core_peers_are_acyclic() {
    assert_acyclic_peers("Core/src/*.rs");
}

#[test]
fn adapter_peers_are_acyclic() {
    assert_acyclic_peers("Adapters/Cloudstream/src/*.rs");
}
