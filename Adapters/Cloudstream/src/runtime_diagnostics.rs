//! Opt-in guest diagnostics and execution error classification.
use super::*;

fn diagnostic_log(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let cid = vm
        .ensure_class_by_desc("Lapp/cloudstream/DiagnosticRoots;")
        .map_err(NatErr::Fatal)?;
    if vm.classes[cid as usize].statics.len() < 512 {
        vm.classes[cid as usize].statics.push(args[1]);
    }
    Ok(JValue::Int(0))
}
fn diagnostic_error(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    if let JValue::Obj(id) = args[0] {
        let object = &vm.arena.objects[id as usize];
        let message = match &object.native {
            Some(dexvm::vm::object::Native::Throwable { message, .. }) => {
                message.clone().unwrap_or_default()
            }
            _ => String::new(),
        };
        let text = format!("Exception {}: {message}", vm.class_desc_str(object.class));
        let string = vm.alloc_string(&text);
        diagnostic_log(vm, &[JValue::Null, string])?;
    }
    Ok(JValue::Null)
}
fn diagnostic_print(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    diagnostic_log(vm, args)?;
    Ok(JValue::Null)
}
fn diagnostic_log_throwable(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    diagnostic_log(vm, args)?;
    if let Some(value) = args.get(2).copied() {
        diagnostic_error(vm, &[value])?;
    }
    Ok(JValue::Int(0))
}
pub(super) fn initialization_error(vm: &mut Vm, error: JvmError, diagnostics: bool) -> String {
    vm.record_failure(&error);
    if diagnostics {
        if let JvmError::Uncaught(id) = error {
            let _ = diagnostic_error(vm, &[JValue::Obj(id)]);
        }
        let trace = format!(
            "Initialization failed; recent methods: {:?}",
            vm.recent_methods()
        );
        let value = vm.alloc_string(&trace);
        let _ = diagnostic_log(vm, &[JValue::Null, value]);
    }
    if let JvmError::Uncaught(id) = error {
        if let Some(object) = vm.arena.get(id) {
            if let Some(dexvm::vm::object::Native::Throwable {
                message: Some(message),
                ..
            }) = &object.native
            {
                let class = vm.str_of(vm.classes[object.class as usize].descriptor);
                match class {
                    "Ljava/lang/NoClassDefFoundError;"
                        if message.starts_with('L') && message.ends_with(';') =>
                    {
                        return JvmError::MissingClass(message.clone()).to_string();
                    }
                    "Ljava/lang/NoSuchMethodError;" if message.starts_with("no ") => {
                        return JvmError::MissingMethod(message.clone()).to_string();
                    }
                    "Ljava/lang/OutOfMemoryError;"
                        if message == "guest JavaScript heap reservation denied" =>
                    {
                        return message.clone();
                    }
                    _ => {}
                }
            }
        }
    }
    error.to_string()
}

impl Runtime {
    /// Explicit trusted-host diagnostics; messages can contain private URLs and credentials.
    pub fn enable_diagnostics(&mut self) -> Result<(), String> {
        self.diagnostics_enabled = true;
        self.context.vm().child_failures = Some(Vec::new());
        self.context.vm().caught_failures = Some(Vec::new());
        self.context.vm().http_diagnostics = Some(Vec::new());
        self.context
            .vm()
            .register_native(NativeEntry {
                class: "Lapp/cloudstream/DiagnosticRoots;",
                name: "retain",
                sig: "()V",
                instance: false,
                f: root,
            })
            .map_err(|e| e.to_string())?;
        self.context
            .vm()
            .ensure_class_by_desc("Landroid/util/Log;")
            .map_err(|e| e.to_string())?;
        for signature in ["(Ljava/lang/String;)V", "(Ljava/lang/Object;)V"] {
            self.context
                .vm()
                .register_native(NativeEntry {
                    class: "Ljava/io/PrintStream;",
                    name: "println",
                    sig: signature,
                    instance: true,
                    f: diagnostic_print,
                })
                .map_err(|e| e.to_string())?;
        }
        for name in ["i", "w", "e", "d", "v"] {
            self.context
                .vm()
                .register_native(NativeEntry {
                    class: "Landroid/util/Log;",
                    name,
                    sig: "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/Throwable;)I",
                    instance: false,
                    f: diagnostic_log_throwable,
                })
                .map_err(|e| e.to_string())?;
            self.context
                .vm()
                .register_native(NativeEntry {
                    class: "Landroid/util/Log;",
                    name,
                    sig: "(Ljava/lang/String;Ljava/lang/String;)I",
                    instance: false,
                    f: diagnostic_log,
                })
                .map_err(|e| e.to_string())?;
        }
        self.context
            .vm()
            .ensure_class_by_desc("Lcom/lagradost/cloudstream3/mvvm/ArchComponentExtKt;")
            .map_err(|e| e.to_string())?;
        self.context
            .vm()
            .register_native(NativeEntry {
                class: "Lcom/lagradost/cloudstream3/mvvm/ArchComponentExtKt;",
                name: "logError",
                sig: "(Ljava/lang/Throwable;)V",
                instance: false,
                f: diagnostic_error,
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    pub fn diagnostics(&mut self) -> Result<Vec<String>, String> {
        let cid = self
            .context
            .vm()
            .ensure_class_by_desc("Lapp/cloudstream/DiagnosticRoots;")
            .map_err(|e| e.to_string())?;
        let events = self.context.vm().classes[cid as usize].statics.clone();
        let mut output: Vec<String> = events
            .into_iter()
            .filter_map(|v| match v {
                JValue::Obj(id) => self.context.string_of(id),
                _ => None,
            })
            .collect();
        if self.diagnostics_enabled {
            if let Some(failures) = self.context.vm().child_failures.as_mut() {
                output.extend(
                    failures
                        .drain(..)
                        .map(|error| format!("Guest child failed: {error}")),
                );
            }
            if let Some(failures) = self.context.vm().caught_failures.as_mut() {
                output.extend(
                    failures
                        .drain(..)
                        .map(|error| format!("Guest compatibility failure: {error}")),
                );
            }
            if let Some(events) = self.context.vm().http_diagnostics.as_mut() {
                output.append(events);
            }
            output.push(format!(
                "Recent methods: {:?}",
                self.context.vm().recent_methods()
            ));
        }
        Ok(output)
    }
    /// Host diagnostics contain counts and class descriptors, never guest data.
    pub fn heap_summary(&mut self) -> Vec<(String, usize)> {
        let vm = self.context.vm();
        let mut counts = std::collections::HashMap::new();
        for id in 0..vm.arena.objects.len() {
            if let Some(object) = vm.arena.get(id as u32) {
                *counts
                    .entry(vm.class_desc_str(object.class).to_string())
                    .or_insert(0) += 1;
            }
        }
        let mut counts: Vec<_> = counts.into_iter().collect();
        counts.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        counts.truncate(12);
        counts
    }
}
impl Guest<'_> {
    pub(super) fn execution_error(&mut self, error: JvmError) -> String {
        self.context.vm().record_failure(&error);
        if self.diagnostics_enabled {
            let vm = self.context.vm();
            let exception = match &error {
                JvmError::Uncaught(id) => {
                    let object = &vm.arena.objects[*id as usize];
                    let message = match &object.native {
                        Some(dexvm::vm::object::Native::Throwable { message, .. }) => {
                            message.as_deref().unwrap_or("")
                        }
                        _ => "",
                    };
                    format!("{}: {message}", vm.class_desc_str(object.class))
                }
                _ => error.to_string(),
            };
            let text = format!(
                "Execution failed: {exception}; recent methods: {:?}",
                vm.recent_methods()
            );
            let string = vm.alloc_string(&text);
            let _ = diagnostic_log(vm, &[JValue::Null, string]);
        }
        if matches!(error, JvmError::Uncaught(_))
            && self.context.vm().execution.denied_http_bodies > 0
        {
            return format!(
                "{}; {error}",
                dexvm::vm::native::http::RESPONSE_MEMORY_PRESSURE
            );
        }
        error.to_string()
    }
}
