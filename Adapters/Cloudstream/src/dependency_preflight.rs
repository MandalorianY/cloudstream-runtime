//! Offline symbolic linkage through the production VM and adapter registrations.
#[cfg(test)]
use super::bundled_sdk::BUNDLED_SDK;
use super::{operations::inspection_program, Runtime};
use dexvm::vm::{error::JvmError, Vm};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

mod bytecode;
mod features;
use bytecode::{Bytecode, Site, Sites};

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
enum Reference {
    Type(u32),
    Field(u32),
    Method(u32),
}

type ReferenceId = (u32, Reference);
type GapKey = (&'static str, String);

#[derive(Default)]
struct Gap {
    package: bool,
    refs: HashSet<ReferenceId>,
    sites: Sites,
}

/// Only direct instructions on traced feature paths can hold an update.
/// The catalog audit still reports unscoped candidates for manual review.
pub fn update_requirements(package: &[u8]) -> Result<Vec<String>, String> {
    update_risks(&scan(package)?)
}

fn update_risks(report: &Value) -> Result<Vec<String>, String> {
    if report["package_decode_errors"] != 0 || report["shared_decode_errors"] != 0 {
        return Err("incomplete instruction decoding".into());
    }
    let gaps = report["gaps"].as_array().ok_or("missing gap inventory")?;
    let mut keys = std::collections::BTreeSet::new();
    let mut bytes = 0usize;
    for gap in gaps {
        if gap["scope"] != "package"
            || gap["instruction_references"].as_u64().unwrap_or_default() == 0
        {
            continue;
        }
        let kind = gap["kind"].as_str().ok_or("missing gap kind")?;
        if matches!(kind, "interface_method" | "reflective_class") {
            continue;
        }
        let symbol = gap["symbol"].as_str().ok_or("missing gap symbol")?;
        for feature in gap["possible_features"]
            .as_array()
            .ok_or("missing feature attribution")?
        {
            let feature = feature.as_str().ok_or("invalid feature attribution")?;
            // Include the path: an existing settings gap newly used by playback is a regression.
            let key = format!("{feature}:{kind}:{symbol}");
            bytes = bytes.saturating_add(key.len());
            if bytes > 512 * 1024 || keys.len() >= 4096 {
                return Err("update requirements exceed host limit".into());
            }
            keys.insert(key);
        }
    }
    Ok(keys.into_iter().collect())
}

pub fn scan(package: &[u8]) -> Result<Value, String> {
    let mut report = scan_context(package, false)?;
    // Only the preferences operation installs the headless Android UI adapter.
    // Use a fresh VM, so registrations cannot mask playback or discovery gaps.
    if report["reachable_methods"]["settings"]
        .as_u64()
        .unwrap_or(0)
        > 0
    {
        let settings = scan_context(package, true)?;
        if settings["package_decode_errors"] != 0 || settings["shared_decode_errors"] != 0 {
            return Err("incomplete settings instruction decoding".into());
        }
        report["settings_receiver_dispatch"] = settings["receiver_dispatch"].clone();
        scope_settings(&mut report, settings);
    }
    separate_advisories(&mut report);
    Ok(report)
}

// Apply the same feature and settings scoping before separating linked
// placeholders from unresolved symbols. Neither is proof a path executed.
fn separate_advisories(report: &mut Value) {
    let (advisories, missing): (Vec<_>, Vec<_>) = report["gaps"]
        .take()
        .as_array_mut()
        .unwrap()
        .drain(..)
        .partition(|row| matches!(row["kind"].as_str(), Some("noop_native" | "empty_class")));
    report["gaps"] = Value::Array(missing);
    report["platform_advisories"] = Value::Array(advisories);
}

fn scope_settings(report: &mut Value, mut settings: Value) {
    let key = |gap: &Value| (gap["kind"].to_string(), gap["symbol"].to_string());
    let mut remaining = BTreeMap::new();
    for mut gap in settings["gaps"].take().as_array_mut().unwrap().drain(..) {
        if gap["possible_features"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f == "settings")
        {
            gap["possible_features"] = json!(["settings"]);
            remaining.insert(key(&gap), gap);
        }
    }
    let gaps = report["gaps"].as_array_mut().unwrap();
    gaps.retain_mut(|gap| {
        let still_missing = remaining.remove(&key(gap)).is_some();
        let labels = gap["possible_features"].as_array_mut().unwrap();
        let unscoped = labels.is_empty();
        labels.retain(|f| f != "settings");
        if still_missing {
            labels.push(json!("settings"));
        }
        unscoped || !labels.is_empty()
    });
    // A settings-only class can reveal missing methods that were previously
    // hidden by the unresolved owner.
    gaps.extend(remaining.into_values());
}

fn scanner(vm: &mut Vm, package_dexes: u32) -> Scan<'_> {
    Scan {
        vm,
        package_dexes,
        classes: HashMap::new(),
        gaps: BTreeMap::new(),
        pending: VecDeque::new(),
        seen: HashSet::new(),
        shared_methods: HashSet::new(),
        checked_initializers: HashSet::new(),
        bytecode: Bytecode::default(),
        graph: features::Graph::default(),
    }
}

fn scan_context(package: &[u8], settings: bool) -> Result<Value, String> {
    let program = inspection_program(package)?;
    let mut runtime = Runtime::prepare_program(&program)?;
    let vm = runtime.context.vm();
    if settings {
        super::custom_settings::install(vm)?;
    } else {
        super::custom_settings::install_prompt_styles(vm)?;
    }
    let package_dexes = vm.application_dexes().count() as u32;
    let mut scan = scanner(vm, package_dexes);
    for dex_index in 0..package_dexes {
        scan.inspect_package_code(dex_index)?;
        let dex = scan.vm.dex_at(dex_index);
        let (types, fields, methods) = (dex.types.len(), dex.fields.len(), dex.methods.len());
        for index in 0..types as u32 {
            scan.check(dex_index, Reference::Type(index))?;
        }
        for index in 0..fields as u32 {
            scan.check(dex_index, Reference::Field(index))?;
        }
        for index in 0..methods as u32 {
            scan.check(dex_index, Reference::Method(index))?;
        }
    }
    while let Some((dex_index, reference)) = scan.pending.pop_front() {
        if scan.seen.insert((dex_index, reference)) {
            scan.check(dex_index, reference)?;
        }
    }
    let labels = scan.graph.trace(&scan.bytecode.references);
    // Resolve each distinct allocation/cast pair once. Retain the successful
    // pairs too: they identify which packages need retesting after a VM change.
    let mut object_casts = Vec::new();
    for ((from, to), sites) in std::mem::take(&mut scan.bytecode.object_casts) {
        let compatible = scan
            .vm
            .check_class_linkage(&from)
            .and_then(|source| {
                let target = scan.vm.check_class_linkage(&to)?;
                scan.vm.is_assignable(source, target)
            })
            .ok();
        let symbol = format!("{from} -> {to}");
        object_casts.push(json!({
            "symbol": symbol, "compatible": compatible, "count": sites.count,
            "possible_features": sites.features(&labels),
        }));
        // Missing owners are already reported by the normal type checks.
        if compatible == Some(false) {
            scan.gaps.insert(
                ("object_assignability", symbol),
                Gap {
                    package: true,
                    sites,
                    ..Gap::default()
                },
            );
        }
    }
    let mut receivers = Vec::new();
    for ((dex, ty, index), sites) in std::mem::take(&mut scan.bytecode.receivers) {
        let receiver = scan.vm.dex_at(dex).type_descriptor(ty).to_owned();
        let method = scan.vm.method_ref(dex, index).map_err(|e| e.to_string())?;
        let owner = scan.vm.str_of(method.class_desc).to_owned();
        let symbol = format!(
            "{receiver}->{}{} via {owner}",
            scan.vm.str_of(method.name),
            scan.vm.str_of(method.sig)
        );
        let status = match scan.vm.check_class_linkage(&receiver) {
            Err(_) => "unresolved",
            Ok(id) => match scan.vm.inspect_receiver_target(id, &method) {
                Some(target) if target.is_native() => "native",
                Some(_) => "bytecode",
                None => "missing",
            },
        };
        receivers.push(json!({
            "symbol": symbol, "target": status, "count": sites.count,
            "possible_features": sites.features(&labels),
        }));
        if status == "missing" {
            scan.gaps.insert(
                ("receiver_method", symbol),
                Gap {
                    package: true,
                    sites,
                    ..Gap::default()
                },
            );
        }
    }
    let mut reachable = BTreeMap::new();
    for feature in labels.values().flatten() {
        *reachable.entry(*feature).or_insert(0usize) += 1;
    }
    let gaps: Vec<_> = scan.gaps.into_iter().map(|((kind, symbol), gap)| {
        let mut features = gap.sites.features(&labels);
        let mut count = gap.sites.count;
        let mut examples = gap.sites.examples;
        for reference in gap.refs {
            if let Some(sites) = scan.bytecode.references.get(&reference) {
                features.extend(sites.features(&labels));
                count += sites.count;
                examples.extend(sites.examples.iter().cloned());
            }
        }
        examples.sort_unstable();
        examples.dedup();
        let parents = symbol.split_once("->").map(|(owner,_)| scan.graph.ancestors(owner)).unwrap_or_default();
        json!({"kind": kind, "symbol": symbol, "possible_features":features, "package_ancestors":parents, "scope": if gap.package { "package" } else { "shared_dependency" },
               "instruction_references": count, "sites": examples.iter().take(3).map(Site::json).collect::<Vec<_>>()})
    }).collect();
    Ok(json!({
        "gaps": gaps,
        "object_casts": object_casts,
        "receiver_dispatch": {"targets": receivers, "unknown_sites": scan.bytecode.unknown_receivers},
        "listener_accepts": {
            "count": scan.bytecode.listener_accepts.count,
            "possible_features": scan.bytecode.listener_accepts.features(&labels),
            "sites": scan.bytecode.listener_accepts.examples.iter().map(Site::json).collect::<Vec<_>>(),
        },
        "reachable_methods": reachable,
        "package_dexes": package_dexes,
        "shared_methods_checked": scan.shared_methods.len(),
        "package_methods_checked": scan.bytecode.package_methods,
        "package_decode_errors": scan.bytecode.package_decode_errors,
        "shared_decode_errors": scan.bytecode.shared_decode_errors,
        "literal_requirements": scan.bytecode.literal_requirements(),
        "dynamic_lookup_sites": scan.bytecode.dynamic_lookup_sites(),
    }))
}

struct Scan<'a> {
    vm: &'a mut Vm,
    package_dexes: u32,
    classes: HashMap<String, Result<u32, GapKey>>,
    gaps: BTreeMap<GapKey, Gap>,
    pending: VecDeque<(u32, Reference)>,
    seen: HashSet<(u32, Reference)>,
    shared_methods: HashSet<(u32, u32)>,
    checked_initializers: HashSet<u32>,
    bytecode: Bytecode,
    graph: features::Graph,
}

impl Scan<'_> {
    fn gap(&mut self, key: GapKey, reference: ReferenceId) {
        let gap = self.gaps.entry(key).or_default();
        gap.package |= reference.0 < self.package_dexes;
        gap.refs.insert(reference);
    }

    fn class(&mut self, descriptor: &str, reference: ReferenceId) -> Option<u32> {
        let result = self
            .classes
            .entry(descriptor.to_owned())
            .or_insert_with(|| {
                self.vm
                    .check_class_linkage(descriptor)
                    .map_err(|error| match error {
                        JvmError::MissingClass(symbol) => ("class", symbol),
                        _ => ("unresolved_class", descriptor.to_owned()),
                    })
            });
        match result.clone() {
            Ok(class) => {
                self.inspect_initializers(class);
                Some(class)
            }
            Err(key) => {
                self.gap(key, reference);
                None
            }
        }
    }

    fn inspect_initializers(&mut self, mut class: u32) {
        let clinit = self.vm.intern("<clinit>");
        while self.checked_initializers.insert(class) {
            if let Some(slot) = self.vm.classes[class as usize].clinit_slot(clinit) {
                self.inspect_shared_method(class, slot);
            }
            let Some(parent) = self.vm.classes[class as usize].superclass else {
                break;
            };
            class = parent;
        }
    }

    fn method_symbol(&self, class: u32, slot: u32) -> String {
        let owner = &self.vm.classes[class as usize];
        let method = &owner.methods[slot as usize];
        format!(
            "{}->{}{}",
            self.vm.str_of(owner.descriptor),
            self.vm.str_of(method.name),
            self.vm.str_of(method.sig)
        )
    }

    fn inspect_shared_method(&mut self, class: u32, slot: u32) {
        let method = &self.vm.classes[class as usize].methods[slot as usize];
        if method.dex_idx < self.package_dexes || method.is_native() {
            return;
        }
        let Some(code) = method.code.clone() else {
            return;
        };
        let dex = method.dex_idx;
        if self.shared_methods.insert((class, slot)) {
            let name = self.method_symbol(class, slot);
            let parameters = method
                .args
                .iter()
                .map(|&arg| self.vm.str_of(arg).to_owned())
                .collect();
            self.inspect_code(dex, name, parameters, method.static_method, &code);
        }
    }

    fn check(&mut self, dex_index: u32, reference: Reference) -> Result<(), String> {
        let source = (dex_index, reference);
        match reference {
            Reference::Type(index) => {
                let descriptor = self.vm.dex_at(dex_index).type_descriptor(index);
                let component = descriptor.trim_start_matches('[');
                if component.starts_with('L') {
                    let component = component.to_owned();
                    if let Some(id) = self.class(&component, source) {
                        let class = &self.vm.classes[id as usize];
                        if component.starts_with("Landroid/")
                            && !class.is_interface
                            && class.methods.is_empty()
                            && class.instance_fields.is_empty()
                            && class.static_fields.is_empty()
                        {
                            self.gap(("empty_class", component), source);
                        }
                    }
                }
            }
            Reference::Field(index) => {
                let field = self
                    .vm
                    .field_ref(dex_index, index)
                    .map_err(|error| error.to_string())?;
                let owner = self.vm.str_of(field.class_desc).to_owned();
                let ty = self.vm.str_of(field.ty).to_owned();
                if ty.trim_start_matches('[').starts_with('L') {
                    self.class(ty.trim_start_matches('['), source);
                }
                if let Some(class) = self.class(&owner, source) {
                    if !self.vm.has_field_linkage(class, field) {
                        self.gap(
                            (
                                "field",
                                format!("{owner}->{}:{ty}", self.vm.str_of(field.name)),
                            ),
                            source,
                        );
                    }
                }
            }
            Reference::Method(index) => self.method(dex_index, index)?,
        }
        Ok(())
    }

    fn method(&mut self, dex_index: u32, index: u32) -> Result<(), String> {
        let source = (dex_index, Reference::Method(index));
        let reference = self
            .vm
            .method_ref(dex_index, index)
            .map_err(|error| error.to_string())?;
        let owner = self.vm.str_of(reference.class_desc).to_owned();
        for ty in reference.args.iter().copied().chain([reference.ret]) {
            let descriptor = self.vm.str_of(ty).trim_start_matches('[');
            if descriptor.starts_with('L') {
                let descriptor = descriptor.to_owned();
                self.class(&descriptor, source);
            }
        }
        let Some(class) = self.class(&owner, source) else {
            return Ok(());
        };
        let symbol = || {
            format!(
                "{owner}->{}{}",
                self.vm.str_of(reference.name),
                self.vm.str_of(reference.sig)
            )
        };
        let Some(method) = self.vm.inspect_method_linkage(class, &reference) else {
            let kind = if self.vm.classes[class as usize].is_interface {
                "interface_method"
            } else {
                "method"
            };
            self.gap((kind, symbol()), source);
            return Ok(());
        };
        if method.native_decl && !method.is_native() {
            self.gap(("native_method", symbol()), source);
        } else {
            let (class, slot) = (method.class, method.slot);
            if method.code.is_some() && !method.is_native() {
                self.graph
                    .targets
                    .insert(source, self.method_symbol(class, slot));
            }
            if let Some(key) = method.native_key {
                if self.vm.str_of(key.0).starts_with("Landroid/") {
                    let symbol = symbol();
                    if self.vm.is_noop_native(key) {
                        self.gap(("noop_native", symbol), source);
                    }
                }
            }
            self.inspect_shared_method(class, slot);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dexvm::vm::{value::JValue, FieldRef};

    #[test]
    fn update_risks_compare_feature_specific_direct_instructions_only() {
        let mut report = json!({"package_decode_errors":0,"shared_decode_errors":0,"gaps":[]});
        for (kind, scope, uses, features) in [
            ("method", "package", 1, vec!["settings", "playback"]),
            ("class", "package", 0, vec!["home"]),
            ("field", "shared_dependency", 2, vec!["home"]),
            ("interface_method", "package", 1, vec!["search"]),
            ("reflective_class", "package", 1, vec!["search"]),
            ("method", "package", 1, vec![]),
        ] {
            report["gaps"].as_array_mut().unwrap().push(json!({
                "kind":kind,"scope":scope,"instruction_references":uses,
                "possible_features":features,"symbol":"LTest;->missing()V"
            }));
        }
        assert_eq!(
            update_risks(&report).unwrap(),
            [
                "playback:method:LTest;->missing()V",
                "settings:method:LTest;->missing()V"
            ]
        );
        report["package_decode_errors"] = json!(1);
        assert!(update_risks(&report).is_err());
    }

    #[test]
    fn settings_registration_does_not_hide_playback_or_new_member_gaps() {
        let mut report = json!({"gaps":[
            {"kind":"class","symbol":"A","possible_features":["playback","settings"]},
            {"kind":"class","symbol":"B","possible_features":["settings"]},
            {"kind":"class","symbol":"C","possible_features":[]}
        ]});
        scope_settings(
            &mut report,
            json!({"gaps":[
                {"kind":"method","symbol":"B->open","possible_features":["settings","search"]}
            ]}),
        );
        assert_eq!(
            report["gaps"],
            json!([
                {"kind":"class","symbol":"A","possible_features":["playback"]},
                {"kind":"class","symbol":"C","possible_features":[]},
                {"kind":"method","symbol":"B->open","possible_features":["settings"]}
            ])
        );
    }

    #[test]
    fn no_op_is_advisory_and_respects_host_overrides() {
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let owner = "Landroid/app/Activity;";
        let class = vm.check_class_linkage(owner).unwrap();
        let reference = dexvm::vm::MethodRef {
            class_desc: vm.intern(owner),
            name: vm.intern("onCreate"),
            sig: vm.intern("(Landroid/os/Bundle;)V"),
            args: vec![],
            ret: 0,
        };
        let key = vm
            .inspect_method_linkage(class, &reference)
            .unwrap()
            .native_key
            .unwrap();
        assert!(vm.is_noop_native(key));
        vm.register_platform_method(owner, "onCreate", "(Landroid/os/Bundle;)V", true, |_, _| {
            Ok(JValue::Int(1))
        })
        .unwrap();
        assert!(!vm.is_noop_native(key));
        let mut report = json!({"gaps":[{"kind":"method"}, {"kind":"noop_native"}]});
        separate_advisories(&mut report);
        assert_eq!(report["gaps"], json!([{"kind":"method"}]));
        assert_eq!(
            report["platform_advisories"],
            json!([{"kind":"noop_native"}])
        );
    }

    #[test]
    fn receiver_lookup_requires_an_executable_target() {
        use dexvm::vm::MethodRef;
        let mut vm = Vm::new(vec![], Box::new(std::io::sink())).unwrap();
        let list = vm.check_class_linkage("Ljava/util/List;").unwrap();
        let concrete = vm.check_class_linkage("Ljava/util/ArrayList;").unwrap();
        let unrelated = vm.check_class_linkage("Ljava/lang/Object;").unwrap();
        let method = MethodRef {
            class_desc: vm.intern("Ljava/util/List;"),
            name: vm.intern("get"),
            sig: vm.intern("(I)Ljava/lang/Object;"),
            args: vec![],
            ret: 0,
        };
        assert!(vm.inspect_method_linkage(list, &method).is_some());
        assert!(vm.inspect_receiver_target(concrete, &method).is_some());
        assert!(vm.inspect_receiver_target(unrelated, &method).is_none());
    }

    #[test]
    fn upstream_non_cancellable_loads_with_the_host_job_key() {
        let package = include_bytes!("../../../Tests/Fixtures/runtime-fixture.dex");
        let mut runtime = Runtime::prepare(package, BUNDLED_SDK).unwrap();
        let vm = runtime.context.vm();
        let class = vm.intern("Lkotlinx/coroutines/NonCancellable;");
        let instance = vm.intern("INSTANCE");
        let job = vm
            .static_field_get(FieldRef {
                class_desc: class,
                name: instance,
                ty: class,
            })
            .unwrap();
        assert!(matches!(
            vm.invoke_virtual_args(job, "isActive", "()Z", vec![])
                .unwrap(),
            JValue::Int(1)
        ));
        let key = FieldRef {
            class_desc: vm.intern("Lkotlinx/coroutines/Job;"),
            name: vm.intern("Key"),
            ty: vm.intern("Lkotlinx/coroutines/Job$Key;"),
        };
        let first = vm.static_field_get(key).unwrap();
        let second = vm.static_field_get(key).unwrap();
        assert!(matches!((first, second), (JValue::Obj(a), JValue::Obj(b)) if a == b));
    }
}

/// Package scans cannot infer which extractor the SDK's dynamic URL registry
/// selects. Audit those roots separately; a candidate is not a provider failure.
#[cfg(test)]
#[test]
fn sdk_extractor_linkage() {
    let package = include_bytes!("../../../Tests/Fixtures/custom-settings.cs3");
    let mut runtime = Runtime::prepare(package, BUNDLED_SDK).unwrap();
    let vm = runtime.context.vm();
    super::custom_settings::install_prompt_styles(vm).unwrap();
    let sdk = (vm.dexes.len() - BUNDLED_SDK.len()) as u32;
    let mut scan = scanner(vm, sdk);
    let mut roots = 0;
    for index in 0..scan.vm.dex_at(sdk).methods.len() as u32 {
        let reference = scan.vm.method_ref(sdk, index).unwrap();
        if scan
            .vm
            .str_of(reference.class_desc)
            .starts_with("Lcom/lagradost/cloudstream3/extractors/")
        {
            scan.check(sdk, Reference::Method(index)).unwrap();
            roots += 1;
        }
    }
    assert!(
        roots >= 4975,
        "unexpectedly reduced SDK extractor coverage: {roots}"
    );
    while let Some((dex, reference)) = scan.pending.pop_front() {
        if scan.seen.insert((dex, reference)) {
            scan.check(dex, reference).unwrap();
        }
    }
    let candidates: Vec<_> = scan.gaps.keys().collect();
    println!(
        "SDK inventory: {}",
        json!({"root_methods":roots,"candidates":candidates})
    );
    assert!(
        candidates.is_empty(),
        "unresolved extractor signatures: {candidates:?}"
    );
}
