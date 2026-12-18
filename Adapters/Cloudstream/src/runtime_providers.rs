//! Provider discovery metadata and calls into registered providers and extractors.
use super::*;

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
        let value = execution.map_err(|error| self.execution_error(error))?;
        let mut response = self.take_guest_json(value)?;
        self.enrich_discovery(object, &mut response);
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
        let url = self.context.vm().alloc_string(url);
        let preview = if report_details {
            detail_callbacks::invocation(self.context.vm(), object, url, preferred_season)
                .map_err(|error| format!("{error:?}"))?
        } else {
            None
        };
        let (method, signature, args) = if let Some(season) = scoped_season {
            if !self.supports_scoped_details(object) {
                return Ok(Value::Null);
            }
            (
                detail_callbacks::SCOPED_METHOD,
                detail_callbacks::SCOPED_SIGNATURE,
                vec![url, JValue::Int(season), JValue::Null],
            )
        } else if let Some((signature, args)) = preview {
            (detail_callbacks::METHOD, signature, args)
        } else {
            (
                "load",
                "(Ljava/lang/String;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
                vec![url, JValue::Null],
            )
        };
        let execution = if let Some(transport) = transport {
            dexvm::vm::scheduler::run(self.context.vm(), transport, cancel, move |vm| {
                vm.invoke_virtual_args(JValue::Obj(object), method, signature, args)
            })
        } else {
            self.context.invoke_on(object, method, signature, &args)
        };
        let value = execution.map_err(|error| self.execution_error(error))?;
        let mut response = self.take_guest_json(value)?;
        self.enrich_discovery(object, &mut response);
        Ok(response)
    }
    fn supports_scoped_details(&mut self, object: u32) -> bool {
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
    pub fn provider_identity(&mut self, index: usize) -> Result<String, String> {
        let object = *self.providers.get(index).ok_or("provider unavailable")?;
        let class = self.context.vm().arena.objects[object as usize].class;
        let descriptor = self.context.vm().classes[class as usize].descriptor;
        let class_name = self.context.vm().str_of(descriptor).to_string();
        let name = self
            .context
            .invoke_on(object, "getName", "()Ljava/lang/String;", &[])
            .map_err(|e| e.to_string())?;
        let name = jsoncodec::encode(self.context.vm(), name, 0).map_err(|e| format!("{e:?}"))?;
        let mut occurrence = 0;
        for previous in 0..index {
            let other = self.providers[previous];
            let other_class = self.context.vm().arena.objects[other as usize].class;
            if other_class != class {
                continue;
            }
            let other_name = self
                .context
                .invoke_on(other, "getName", "()Ljava/lang/String;", &[])
                .map_err(|e| e.to_string())?;
            let other_name = jsoncodec::encode(self.context.vm(), other_name, 0)
                .map_err(|e| format!("{e:?}"))?;
            if other_name == name {
                occurrence += 1;
            }
        }
        Ok(json!([class_name, name, occurrence]).to_string())
    }
    fn supports_search(&mut self, object: u32) -> bool {
        let vm = self.context.vm();
        let mut current = Some(vm.arena.objects[object as usize].class);
        while let Some(id) = current {
            let class = &vm.classes[id as usize];
            if vm.str_of(class.descriptor) == "Lcom/lagradost/cloudstream3/MainAPI;" {
                return false;
            }
            if class.methods.iter().any(|method| {
                !method.static_method
                    && vm.str_of(method.name) == "search"
                    && (method.code.is_some() || method.native_key.is_some())
                    && matches!(vm.str_of(method.sig),
                    "(Ljava/lang/String;ILkotlin/coroutines/Continuation;)Ljava/lang/Object;" |
                    "(Ljava/lang/String;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;")
            }) {
                return true;
            }
            current = class.superclass;
        }
        false
    }
    pub fn descriptors(&mut self) -> Result<Value, String> {
        let mut results = Vec::new();
        for (index, object) in self.providers.clone().into_iter().enumerate() {
            let identity = self.provider_identity(index)?;
            let search = self.supports_search(object);
            let name = self
                .context
                .invoke_on(object, "getName", "()Ljava/lang/String;", &[])
                .map_err(|e| e.to_string())?;
            let name = match name {
                JValue::Obj(id) => self.context.string_of(id).unwrap_or_default(),
                _ => String::new(),
            };
            let language = self
                .context
                .invoke_on(object, "getLang", "()Ljava/lang/String;", &[])
                .map_err(|e| e.to_string())?;
            let language = match language {
                JValue::Obj(id) => self.context.string_of(id).unwrap_or_default(),
                _ => String::new(),
            };
            let home = self
                .context
                .invoke_on(object, "getHasMainPage", "()Z", &[])
                .map_err(|e| e.to_string())?
                .as_int()
                != 0;
            let types = self
                .context
                .invoke_on(object, "getSupportedTypes", "()Ljava/util/Set;", &[])
                .map_err(|e| e.to_string())?;
            let types =
                jsoncodec::encode(self.context.vm(), types, 0).map_err(|e| format!("{e:?}"))?;
            let scoped_details = self.supports_scoped_details(object);
            results.push(json!({ "object": object, "name": name, "language": language, "supportsHome":home, "supportedTypes": types, "identity": identity, "supportsSearch": search, "supportsScopedDetails": scoped_details }));
        }
        Ok(json!(results))
    }
}
