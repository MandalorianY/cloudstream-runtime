//! Choose one guest lookup or a race across independent sources, never both.
pub(crate) mod delivery;
mod guest_playlists;
mod parallel_sources;
mod stream_callbacks;

use crate::{Guest, JValue, JvmError, Runtime};
use extension_runtime_core::{AdapterFailure, HTTPTransport, HostCapabilities};
use serde_json::{json, Value};
use std::sync::{atomic::AtomicBool, Arc};
pub(crate) use stream_callbacks::{mark_muxed, TABLE};

pub(crate) enum Plan {
    Guest(Lookup),
    Race(Race),
}

pub(crate) struct Lookup {
    transport: Option<HTTPTransport>,
    options: stream_callbacks::LinkOptions,
}
pub(crate) struct Race(Vec<Value>);

pub(crate) fn plan(
    request: &Value,
    host: &HostCapabilities,
    sources: impl FnOnce() -> Result<Value, String>,
) -> Result<Plan, String> {
    let first_link = request["firstLink"] == true;
    let parallel = request["parallelSources"] != false;
    // A full lookup must collect all callbacks. A suspended host owns scheduling;
    // a synchronous transport lets the guest schedule its own Kotlin jobs.
    if parallel && first_link && host.http.is_none() && host.suspend.is_none() {
        if let Some(rows) = parallel_sources::independent_sources(sources()?) {
            return Ok(Plan::Race(Race(rows)));
        }
    }
    let transport = if parallel { host.http.clone() } else { None };
    let options = stream_callbacks::LinkOptions {
        first_link,
        report_links: request["reportLinks"] == true,
        guest_mode: match request["guestMedia"].as_str() {
            Some("serve") => {
                let plan = &request["guestPlan"];
                let token = plan["token"]
                    .as_str()
                    .filter(|s| s.bytes().all(|b| b.is_ascii_hexdigit()))
                    .and_then(|s| s.as_bytes().try_into().ok())
                    .ok_or("invalid guest timeline")?;
                let count = plan["count"]
                    .as_u64()
                    .filter(|n| (1..=4096).contains(n))
                    .ok_or("invalid guest segment count")? as usize;
                guest_playlists::Mode::Serve { token, count }
            }
            Some("plan") => guest_playlists::Mode::Plan,
            _ if host.tooling && request["probeGuestSegments"] == true => {
                guest_playlists::Mode::Probe
            }
            _ => guest_playlists::Mode::Finite,
        },
    };
    Ok(Plan::Guest(Lookup { transport, options }))
}

impl Race {
    pub(crate) fn resolve(
        self,
        request: &Value,
        run: impl Fn(Value, Option<Arc<AtomicBool>>) -> Result<Value, AdapterFailure> + Sync,
        cancel: impl Fn() + Sync,
    ) -> Result<Value, AdapterFailure> {
        parallel_sources::resolve_with_headroom(
            request,
            &self.0,
            |job, stop| run(job, Some(stop)),
            |job| run(job, None),
            cancel,
        )
    }
}

impl Lookup {
    pub(crate) fn execute(
        self,
        runtime: &mut Runtime,
        provider: usize,
        data: &str,
        cancel: impl Fn(),
    ) -> Result<Value, String> {
        runtime.streams_with_transport(provider, data, self.transport, self.options, cancel)
    }
}

impl Runtime {
    pub(super) fn initialize_extractors(&mut self) -> Result<(), String> {
        if self.extractors_registered {
            return Ok(());
        }
        let roots = self
            .context
            .vm()
            .ensure_class_by_desc("Lapp/cloudstream/ExtractorRoots;")
            .map_err(|e| e.to_string())?;
        let custom = self.context.vm().classes[roots as usize].statics.clone();
        if custom.is_empty() {
            // The SDK initializes its defaults on first use. Direct-link
            // providers need no extractor registry or its class graph.
            self.extractors_registered = true;
            return Ok(());
        }
        self.context.vm().budget = 30_000_000;
        // Cloudstream's SDK owns the extraction registry; register guest extractors
        // into that same registry after its defaults have initialized.
        let registry = self
            .context
            .vm()
            .invoke_static(
                "Lcom/lagradost/cloudstream3/utils/ExtractorApiKt;",
                "getExtractorApis",
                "()Lcom/lagradost/cloudstream3/utils/AtomicMutableList;",
                vec![],
            )
            .map_err(|e| match e {
                JvmError::Uncaught(id) => {
                    let vm = self.context.vm();
                    format!(
                        "uncaught {} during extractor registration",
                        vm.class_desc_str(vm.arena.objects[id as usize].class)
                    )
                }
                _ => e.to_string(),
            })?;
        for extractor in custom {
            self.context
                .vm()
                .invoke_virtual_args(registry, "add", "(Ljava/lang/Object;)Z", vec![extractor])
                .map_err(|e| e.to_string())?;
        }
        self.extractors_registered = true;
        Ok(())
    }
    /// Diagnostic CLI entry point: invokes the SDK's genuine registered extractor.
    pub fn extract(&mut self, url: &str, referer: &str) -> Result<Value, String> {
        self.initialize_extractors()?;
        self.context.vm().budget = 30_000_000;
        self.guest().collect_idle();
        let (subtitles, links) =
            stream_callbacks::collectors(self.context.vm(), Default::default())
                .map_err(|e| format!("{e:?}"))?;
        let url = self.context.vm().alloc_string(url);
        let referer = self.context.vm().alloc_string(referer);
        self.context.vm().invoke_static("Lcom/lagradost/cloudstream3/utils/ExtractorApiKt;", "loadExtractor",
            "(Ljava/lang/String;Ljava/lang/String;Lkotlin/jvm/functions/Function1;Lkotlin/jvm/functions/Function1;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
            vec![url, referer, subtitles, links, JValue::Null]).map_err(|e|e.to_string())?;
        stream_callbacks::output(self.context.vm()).map_err(|e| format!("{e:?}"))
    }
    pub fn streams(
        &mut self,
        index: usize,
        data: &str,
        transport: dexvm::vm::scheduler::Transport,
    ) -> Result<Value, String> {
        self.streams_with_transport(index, data, Some(transport), Default::default(), || {})
    }
    fn streams_with_transport(
        &mut self,
        index: usize,
        data: &str,
        transport: Option<dexvm::vm::scheduler::Transport>,
        link_options: stream_callbacks::LinkOptions,
        cancel: impl Fn(),
    ) -> Result<Value, String> {
        let object = self.guest().provider(index)?;
        self.initialize_extractors()?;
        self.guest()
            .load_links(object, data, transport, link_options, cancel)
    }
}

impl Guest<'_> {
    fn load_links(
        &mut self,
        object: u32,
        data: &str,
        transport: Option<dexvm::vm::scheduler::Transport>,
        link_options: stream_callbacks::LinkOptions,
        cancel: impl Fn(),
    ) -> Result<Value, String> {
        // The scheduler protects objects that predate the lookup. Release
        // setup temporaries before its first guest job takes that snapshot.
        self.begin_provider_operation();
        let mode = link_options.guest_mode;
        let (subtitles, links) = stream_callbacks::collectors(self.context.vm(), link_options)
            .map_err(|e| format!("{e:?}"))?;
        let data = self.context.vm().alloc_string(data);
        let args = vec![data, JValue::Int(0), subtitles, links, JValue::Null];
        let signature = "(Ljava/lang/String;ZLkotlin/jvm/functions/Function1;Lkotlin/jvm/functions/Function1;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;";
        let execution = if let Some(transport) = transport {
            let vm = self.context.vm();
            vm.enable_guest_loopback();
            dexvm::vm::scheduler::run(vm, transport, cancel, move |vm| {
                let result =
                    vm.invoke_virtual_args(JValue::Obj(object), "loadLinks", signature, args);
                if matches!(
                    mode,
                    guest_playlists::Mode::Serve { .. } | guest_playlists::Mode::Probe
                ) && result.is_ok()
                {
                    stream_callbacks::serve_after_load(vm, mode);
                }
                result
            })
        } else {
            self.context
                .invoke_on(object, "loadLinks", signature, &args)
        };
        let error = execution.err().map(|error| self.execution_error(error));
        self.collect_idle();
        let mut output =
            stream_callbacks::output(self.context.vm()).map_err(|e| format!("{e:?}"))?;
        if let Some(error) = error {
            if output["links"]
                .as_array()
                .is_some_and(|links| !links.is_empty())
            {
                // Preserve genuine callback results when a later source is incompatible.
                output["partial"] = json!(true);
            } else {
                return Err(format!(
                    "{}; recent methods: {:?}",
                    error,
                    self.context.vm().recent_methods()
                ));
            }
        }
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_first_link_without_host_scheduling_can_race() {
        let mut host = HostCapabilities::default();
        let sources = || {
            Ok(
                json!([{"isRegisteredProvider":false,"isEnabled":true},{"isRegisteredProvider":false,"isEnabled":true}]),
            )
        };
        let first = json!({"firstLink":true});
        assert!(matches!(
            plan(&first, &host, sources).unwrap(),
            Plan::Race(_)
        ));
        let unexpected = || Err("unexpected source lookup".to_string());
        for request in [json!({}), json!({"firstLink":true,"parallelSources":false})] {
            assert!(matches!(
                plan(&request, &host, unexpected).unwrap(),
                Plan::Guest(_)
            ));
        }
        host.suspend = Some(Arc::new(|_, _| {}));
        assert!(matches!(
            plan(&first, &host, unexpected).unwrap(),
            Plan::Guest(_)
        ));
        host.suspend = None;
        host.http = Some(Arc::new(|_| panic!("planning cannot perform HTTP")));
        assert!(matches!(
            plan(&first, &host, unexpected).unwrap(),
            Plan::Guest(Lookup {
                transport: Some(_),
                ..
            })
        ));
    }

    #[test]
    fn serve_requires_a_valid_timeline_and_bounded_segment_count() {
        let host = HostCapabilities::default();
        let mut request = json!({"guestMedia":"serve","guestPlan":{"count":1,"token":"invalid"}});
        let sources = || Ok(Value::Null);
        assert!(
            matches!(plan(&request,&host,sources),Err(error) if error=="invalid guest timeline")
        );
        request["guestPlan"]["token"] = json!("a".repeat(16));
        request["guestPlan"]["count"] = json!(4097);
        assert!(
            matches!(plan(&request,&host,sources),Err(error) if error=="invalid guest segment count")
        );
        request["guestPlan"]["count"] = json!(4096);
        assert!(matches!(plan(&request, &host, sources), Ok(Plan::Guest(_))));
    }
}
