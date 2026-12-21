//! A successfully activated guest with validated provider identity and scoped preferences.
use super::{Inputs, Invocation};
use crate::{
    operations::{lookup_audit, rejected},
    plugin_settings,
    registration::ProviderRegistration,
    source_settings, Runtime,
};
use extension_runtime_core::{
    bind_host, status::Status, vm_failure, AdapterFailure, ExecutionPolicy, HostCapabilities,
    PreparedProgram,
};
use serde_json::{json, Value};
use std::{
    sync::{atomic::AtomicBool, Arc},
    time::Instant,
};

#[derive(PartialEq, Eq)]
enum Trace {
    Off,
    Diagnostics,
    Lookups,
}
impl Trace {
    fn requested(request: &Value, host: &HostCapabilities) -> Self {
        if request["diagnostics"] != true {
            Self::Off
        } else if host.tooling && request["traceDependencyLookups"] == true {
            Self::Lookups
        } else {
            Self::Diagnostics
        }
    }
}

pub(super) struct Session<'a> {
    runtime: Runtime,
    provider: usize,
    registration: Option<ProviderRegistration>,
    preferences: plugin_settings::Preferences<'a>,
    trace: Trace,
    include_activation: bool,
    deadline: Option<Instant>,
}

impl<'a> Session<'a> {
    pub(super) fn open(
        program: &PreparedProgram,
        invocation: &Invocation<'_>,
        request: &'a Value,
        host: &HostCapabilities,
        stop: Option<Arc<AtomicBool>>,
        deadline: Option<Instant>,
    ) -> Result<Self, AdapterFailure> {
        let Invocation {
            class,
            provider,
            provider_identity,
            timeout,
            inputs,
            ref settings,
        } = *invocation;
        let mut policy = if stop.is_some() {
            ExecutionPolicy::parallel_worker()
        } else {
            ExecutionPolicy::default()
        };
        if let Some(timeout) = timeout {
            policy.deadline = timeout;
        }
        let mut runtime = Runtime::prepare_program_with_policy(program, policy)?;
        let trace = Trace::requested(request, host);
        if trace != Trace::Off {
            runtime.enable_diagnostics()?;
        }
        let deadline = bind_host(&mut runtime.context, host, stop, deadline)?;
        let preferences = plugin_settings::Preferences::seed(
            &mut runtime,
            matches!(inputs, Inputs::Preferences),
            settings,
            &request["preferences"],
        )?;

        let activation = runtime
            .initialize_plugin_with_transport(class, host.http.clone(), || host.cancel_transport());
        if let Err(error) = activation {
            let mut failure = vm_failure(&mut runtime.context, error);
            if trace != Trace::Off {
                let mut response = json!({"diagnostics": runtime.diagnostics()?});
                response["error"] = json!(failure.message);
                if trace == Trace::Lookups {
                    response["activationFailed"] = json!(true);
                    response["lookups"] = lookup_audit::report(runtime.context.vm());
                }
                failure.diagnostics = Some(response.to_string());
            }
            return Err(failure);
        }
        let registration = if let Some(expected) = provider_identity {
            let changed = || {
                rejected(
                    json!({"error":"provider registration changed","failure":"providerRegistrationChanged"}),
                    Status::ProviderFailure,
                )
            };
            if provider >= runtime.providers.len() {
                return Err(changed());
            }
            let actual = crate::registration::read_provider_registration(
                &mut runtime.context,
                &runtime.providers,
                provider,
            )
            .map_err(|error| vm_failure(&mut runtime.context, error))?;
            if actual.identity != expected {
                return Err(changed());
            }
            Some(actual)
        } else {
            None
        };
        let preferences = preferences.apply(
            &mut runtime,
            provider,
            registration.as_ref(),
            request.get("sourceOverrides"),
        )?;
        if !matches!(
            inputs,
            Inputs::Sources | Inputs::Describe | Inputs::Discover
        ) && runtime.disabled_providers.contains(&provider)
        {
            return Err("source disabled".into());
        }

        Ok(Self {
            runtime,
            provider,
            registration,
            preferences,
            trace,
            include_activation: matches!(inputs, Inputs::Discover),
            deadline,
        })
    }

    pub(super) fn sources(&mut self) -> Result<Value, String> {
        self.runtime
            .extension_sources_with_registration(self.provider, self.registration.as_ref())
    }

    pub(super) fn confirm_sources(mut self, overrides: &Value) -> Result<Value, AdapterFailure> {
        let registration = self.registration.take();
        self.run(|runtime, provider| {
            let sources =
                runtime.extension_sources_with_registration(provider, registration.as_ref())?;
            source_settings::confirm_overrides(sources, overrides)
        })
    }

    /// Consume the coordinator before workers allocate their own VMs.
    pub(super) fn into_deadline(self) -> Option<Instant> {
        self.deadline
    }

    pub(super) fn catalog(
        self,
        action: impl FnOnce(&mut crate::Guest<'_>, usize) -> Result<Value, String>,
    ) -> Result<Value, AdapterFailure> {
        self.run(|runtime, provider| action(&mut runtime.guest(), provider))
    }

    pub(super) fn discover(self) -> Result<Value, AdapterFailure> {
        self.run(|runtime, _| runtime.discover_providers())
    }

    pub(super) fn streams(
        self,
        lookup: crate::playback::Lookup,
        data: &str,
        cancel: impl Fn(),
    ) -> Result<Value, AdapterFailure> {
        self.run(|runtime, provider| lookup.execute(runtime, provider, data, cancel))
    }

    pub(super) fn preferences(
        self,
        settings: &Value,
        host: &HostCapabilities,
    ) -> Result<Value, AdapterFailure> {
        self.run(|runtime, _| {
            runtime.plugin_settings_parsed(settings, host.http.clone(), || host.cancel_transport())
        })
    }

    fn run(
        self,
        action: impl FnOnce(&mut Runtime, usize) -> Result<Value, String>,
    ) -> Result<Value, AdapterFailure> {
        let Self {
            mut runtime,
            provider,
            preferences,
            trace,
            include_activation,
            ..
        } = self;
        if trace == Trace::Lookups && !include_activation {
            lookup_audit::begin(runtime.context.vm());
        }
        let value = action(&mut runtime, provider);
        let mut response = json!({});
        if trace != Trace::Off {
            response["diagnostics"] = runtime.diagnostics()?.into();
            if trace == Trace::Lookups {
                response["lookups"] = lookup_audit::report(runtime.context.vm());
            }
        }
        match value {
            Err(error) => {
                let mut failure = vm_failure(&mut runtime.context, error);
                if trace != Trace::Off {
                    response["error"] = json!(failure.message);
                    failure.diagnostics = Some(response.to_string());
                }
                return Err(failure);
            }
            Ok(value) => {
                if let Some(changes) = preferences.finish(&mut runtime) {
                    response["preferences"] = changes;
                }
                response["value"] = value;
            }
        }
        Ok(response)
    }
}
