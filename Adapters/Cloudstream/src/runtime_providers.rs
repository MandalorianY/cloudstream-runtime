//! Catalog search and detail calls on a borrowed guest.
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

#[derive(Clone, Copy)]
pub(crate) enum DetailsMode {
    Full,
    Report { preferred_season: Option<i32> },
    Season(i32),
}

impl Runtime {
    pub fn search(&mut self, index: usize, query: &str, page: i32) -> Result<Value, String> {
        self.guest()
            .search_with_transport(index, query, page, None, || {})
    }
    pub fn details(&mut self, index: usize, url: &str) -> Result<Value, String> {
        self.guest()
            .details_with_transport(index, url, None, DetailsMode::Full, || {})
    }
}

impl Guest<'_> {
    pub(super) fn search_with_transport(
        &mut self,
        index: usize,
        query: &str,
        page: i32,
        transport: Option<dexvm::vm::scheduler::Transport>,
        cancel: impl Fn(),
    ) -> Result<Value, String> {
        let object = self.provider(index)?;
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
    pub(super) fn details_with_transport(
        &mut self,
        index: usize,
        url: &str,
        transport: Option<dexvm::vm::scheduler::Transport>,
        mode: DetailsMode,
        cancel: impl Fn(),
    ) -> Result<Value, String> {
        let object = self.provider(index)?;
        self.begin_provider_operation();
        if matches!(mode, DetailsMode::Season(_)) && !self.supports_scoped_details(object) {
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
            if let DetailsMode::Season(season) = mode {
                return vm.invoke_virtual_args(
                    receiver,
                    detail_callbacks::SCOPED_METHOD,
                    detail_callbacks::SCOPED_SIGNATURE,
                    vec![url, JValue::Int(season), JValue::Null],
                );
            }
            if let DetailsMode::Report { preferred_season } = mode {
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
        provider_discovery::supports(
            self.context.vm(),
            object,
            detail_callbacks::SCOPED_METHOD,
            detail_callbacks::SCOPED_SIGNATURE,
        )
    }
}

#[test]
fn detail_loaders_resolve_relative_urls_without_changing_provider_data() {
    let mut runtime = Runtime::open_with_libraries(
        include_bytes!("../../../Tests/Fixtures/catalog.cs3"),
        crate::bundled_sdk::BUNDLED_SDK,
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
        for mode in [
            DetailsMode::Report {
                preferred_season: None,
            },
            DetailsMode::Season(1),
        ] {
            let transport: dexvm::vm::scheduler::Transport =
                std::sync::Arc::new(|_| panic!("the fixture must not perform HTTP"));
            assert_eq!(
                runtime
                    .guest()
                    .details_with_transport(0, locator, Some(transport), mode, || {})
                    .unwrap(),
                expected
            );
        }
    }
}
