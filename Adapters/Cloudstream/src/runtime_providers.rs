//! Provider discovery metadata and calls into registered providers and extractors.
use super::*;

const LOAD_SIGNATURE: &str =
    "(Ljava/lang/String;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;";

fn is_relative_detail_url(locator: &str) -> bool {
    let value = locator.trim_start();
    // Keep serialized identities and explicit provider schemes byte-for-byte.
    !value.is_empty()
        && !value.starts_with(['{', '[', '"'])
        && !value.starts_with("http")
        && !value.split_once(':').is_some_and(|(scheme, _)| {
            scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && scheme
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
        })
}

fn resolve_detail_url(vm: &mut Vm, receiver: JValue, original: JValue) -> Result<JValue, JvmError> {
    let resolved = vm.invoke_static(
        "Lcom/lagradost/cloudstream3/MainAPIKt;",
        "fixUrl",
        "(Lcom/lagradost/cloudstream3/MainAPI;Ljava/lang/String;)Ljava/lang/String;",
        vec![receiver, original],
    )?;
    // A provider without a web base can still use opaque keys (default mainUrl is NONE).
    let has_web_base = vm
        .str_ref_of_jvalue(resolved)
        .and_then(|value| value.split_once("://"))
        .is_some_and(|(scheme, _)| {
            scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http")
        });
    Ok(if has_web_base { resolved } else { original })
}

impl Runtime {
    pub fn search(&mut self, index: usize, query: &str, page: i32) -> Result<Value, String> {
        self.search_with_transport(index, query, page, None, || {})
    }
    pub(super) fn begin_provider_operation(&mut self) {
        // Nested interpreters can spend many DEX instructions on ordinary work.
        // The VM checks the host deadline, cancellation, and memory throughout execution.
        let vm = self.context.vm();
        vm.budget = if vm.execution.deadline.is_some() {
            i64::MAX
        } else {
            120_000_000
        };
        vm.execution.denied_http_bodies = 0;
        self.collect_idle();
    }
    pub(super) fn search_with_transport(
        &mut self,
        index: usize,
        query: &str,
        page: i32,
        transport: Option<dexvm::vm::scheduler::Transport>,
        cancel: impl Fn(),
    ) -> Result<Value, String> {
        let object = *self.providers.get(index).ok_or("provider unavailable")?;
        self.begin_provider_operation();
        crate::newpipe::search_shorts::begin(self.context.vm());
        let query = self.context.vm().alloc_string(query);
        let args = vec![query, JValue::Int(page), JValue::Null];
        let signature = "(Ljava/lang/String;ILkotlin/coroutines/Continuation;)Ljava/lang/Object;";
        let execution = if let Some(transport) = transport {
            dexvm::vm::scheduler::run(self.context.vm(), transport, cancel, move |vm| {
                vm.invoke_virtual_args(JValue::Obj(object), "search", signature, args)
            })
        } else {
            self.context.invoke_on(object, "search", signature, &args)
        };
        let shorts = crate::newpipe::search_shorts::finish(self.context.vm());
        let value = execution.map_err(|error| self.execution_error(error))?;
        let mut response = self.take_guest_json(value)?;
        let metadata = self.catalog_metadata(object);
        canonical::normalize_result(
            operation::Operation::Search,
            &mut response,
            None,
            metadata.as_ref(),
        );
        crate::newpipe::search_shorts::annotate(&mut response, &shorts);
        Ok(response)
    }
    pub fn details(&mut self, index: usize, url: &str) -> Result<Value, String> {
        self.details_with_transport(index, url, None, false, None, None, || {})
    }
    pub(super) fn details_with_transport(
        &mut self,
        index: usize,
        url: &str,
        transport: Option<dexvm::vm::scheduler::Transport>,
        report_details: bool,
        preferred_season: Option<i32>,
        scoped_season: Option<i32>,
        cancel: impl Fn(),
    ) -> Result<Value, String> {
        let object = *self.providers.get(index).ok_or("provider unavailable")?;
        self.begin_provider_operation();
        if scoped_season.is_some() && !self.supports_scoped_details(object) {
            return Ok(Value::Null);
        }
        let relative = is_relative_detail_url(url);
        let locator = url;
        let url = self.context.vm().alloc_string(url);
        crate::newpipe::detail_lengths::begin(self.context.vm(), url);
        let load = move |vm: &mut Vm| {
            let receiver = JValue::Obj(object);
            let url = if relative {
                resolve_detail_url(vm, receiver, url)?
            } else {
                url
            };
            if let Some(season) = scoped_season {
                return vm.invoke_virtual_args(
                    receiver,
                    detail_callbacks::SCOPED_METHOD,
                    detail_callbacks::SCOPED_SIGNATURE,
                    vec![url, JValue::Int(season), JValue::Null],
                );
            }
            if report_details {
                if let Some((signature, args)) =
                    detail_callbacks::invocation(vm, object, url, preferred_season)?
                {
                    return vm.invoke_virtual_args(
                        receiver,
                        detail_callbacks::METHOD,
                        signature,
                        args,
                    );
                }
            }
            vm.invoke_virtual_args(receiver, "load", LOAD_SIGNATURE, vec![url, JValue::Null])
        };
        let execution = if let Some(transport) = transport {
            dexvm::vm::scheduler::run(self.context.vm(), transport, cancel, load)
        } else {
            load(self.context.vm())
        };
        let duration = crate::newpipe::detail_lengths::finish(self.context.vm());
        let value = execution.map_err(|error| self.execution_error(error))?;
        let mut response = self.take_guest_json(value)?;
        let metadata = self.catalog_metadata(object);
        if let Some(duration) = duration {
            duration.apply(&mut response);
        }
        canonical::normalize_result(
            operation::Operation::Details,
            &mut response,
            Some(locator),
            metadata.as_ref(),
        );
        Ok(response)
    }
    pub(super) fn supports_scoped_details(&mut self, object: u32) -> bool {
        detail_callbacks::supports(
            self.context.vm(),
            object,
            detail_callbacks::SCOPED_METHOD,
            detail_callbacks::SCOPED_SIGNATURE,
        )
    }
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
        self.collect_idle();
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
    pub(super) fn streams_with_transport(
        &mut self,
        index: usize,
        data: &str,
        transport: Option<dexvm::vm::scheduler::Transport>,
        link_options: stream_callbacks::LinkOptions,
        cancel: impl Fn(),
    ) -> Result<Value, String> {
        let object = *self.providers.get(index).ok_or("provider unavailable")?;
        self.initialize_extractors()?;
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

#[test]
fn detail_loaders_resolve_relative_urls_without_changing_provider_data() {
    let mut runtime = Runtime::open_with_libraries(
        include_bytes!("../../../Tests/Fixtures/catalog.cs3"),
        crate::operations::BUNDLED_SDK,
        "Lapp/cloudstream/CatalogFixture;",
    )
    .unwrap();
    let object = runtime.providers[0];
    let base = runtime.context.vm().alloc_string("https://catalog.example");
    runtime
        .context
        .invoke_on(object, "setMainUrl", "(Ljava/lang/String;)V", &[base])
        .unwrap();

    let preview_signature = "(Ljava/lang/String;Lkotlin/jvm/functions/Function1;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;";
    for (name, signature) in [
        (
            "load",
            "(Ljava/lang/String;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
        ),
        (detail_callbacks::METHOD, preview_signature),
        (
            detail_callbacks::SCOPED_METHOD,
            detail_callbacks::SCOPED_SIGNATURE,
        ),
    ] {
        runtime
            .context
            .vm()
            .register_native(NativeEntry {
                class: "Lapp/cloudstream/CatalogFixture$Provider;",
                name,
                sig: signature,
                instance: true,
                f: |_, args| Ok(args[1]),
            })
            .unwrap();
    }
    runtime.context.vm().event_sink = Some(std::sync::Arc::new(|_| {}));

    for (locator, expected) in [
        ("/show/42", "https://catalog.example/show/42"),
        ("show/42", "https://catalog.example/show/42"),
        ("//other.example/show/42", "https://other.example/show/42"),
        (
            "https://other.example/show/42",
            "https://other.example/show/42",
        ),
        (
            r#"{"deferredIdentity":true}"#,
            r#"{"deferredIdentity":true}"#,
        ),
        (r#" ["show",42]"#, r#" ["show",42]"#),
        ("provider:show/42", "provider:show/42"),
    ] {
        assert_eq!(runtime.details(0, locator).unwrap(), expected);
        for season in [None, Some(1)] {
            let transport: dexvm::vm::scheduler::Transport =
                std::sync::Arc::new(|_| panic!("the fixture must not perform HTTP"));
            assert_eq!(
                runtime
                    .details_with_transport(0, locator, Some(transport), true, None, season, || {})
                    .unwrap(),
                expected
            );
        }
    }
}
