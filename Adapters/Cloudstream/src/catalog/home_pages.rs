//! Schedule independent home sections on one guest heap, preserving metadata order.
use super::*;
use crate::discovery_metadata::Metadata;
use dexvm::vm::scheduler::{self, EntryPoint, Transport};
use std::{cell::RefCell, rc::Rc};
const SIGNATURE: &str = "(ILcom/lagradost/cloudstream3/MainPageRequest;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;";

fn wait_between_pages(
    control: &dexvm::vm::execution::ExecutionControl,
    delay: u64,
) -> Result<(), JvmError> {
    let start = std::time::Instant::now();
    let duration = std::time::Duration::from_millis(delay);
    while start.elapsed() < duration {
        control.check()?;
        std::thread::sleep(
            (duration - start.elapsed().min(duration)).min(std::time::Duration::from_millis(5)),
        );
    }
    control.check()
}

fn request(vm: &mut Vm, row: &Value) -> Result<JValue, JvmError> {
    let name = vm.alloc_string(
        row["name"]
            .as_str()
            .ok_or_else(|| JvmError::Fatal("main page name missing".into()))?,
    );
    let data = vm.alloc_string(
        row["data"]
            .as_str()
            .ok_or_else(|| JvmError::Fatal("main page request missing".into()))?,
    );
    let class = vm.ensure_class_by_desc("Lcom/lagradost/cloudstream3/MainPageRequest;")?;
    let object = JValue::Obj(vm.alloc_instance(class)?);
    vm.invoke_virtual_args(
        object,
        "<init>",
        "(Ljava/lang/String;Ljava/lang/String;Z)V",
        vec![
            name,
            data,
            JValue::Int(i32::from(
                row["horizontalImages"].as_bool().unwrap_or(false),
            )),
        ],
    )?;
    Ok(object)
}
fn load(vm: &mut Vm, provider: u32, page: i32, request: JValue) -> Result<Vec<u8>, JvmError> {
    let before = vm.arena.live_count();
    let result = vm.invoke_virtual_args(
        JValue::Obj(provider),
        "getMainPage",
        SIGNATURE,
        vec![JValue::Int(page), request, JValue::Null],
    )?;
    // The scheduler collects completed tasks. Only pay for a second, earlier
    // pass when the helper is constrained or this row produced many objects.
    if vm.execution.memory_pressure.is_some() || vm.arena.live_count().saturating_sub(before) > 8192
    {
        match result {
            JValue::Obj(id) => vm.gc(&[id]),
            _ => vm.gc(&[]),
        };
    }
    jsoncodec::encode_bytes(vm, result, 0)
        .map_err(|error| JvmError::Fatal(format!("home serialization: {error:?}")))
}
// Bound outstanding guest tasks independently of the size of the catalog.
const MAX_HOME_ROWS: usize = 256;
const HOME_BATCH_SIZE: usize = 48;

fn batches(rows: &[Value]) -> impl Iterator<Item = (usize, &[Value])> {
    rows.chunks(HOME_BATCH_SIZE)
        .enumerate()
        .map(|(batch, chunk)| (batch * HOME_BATCH_SIZE, chunk))
}

#[test]
fn home_batches_preserve_global_row_indices_and_limit_fanout() {
    let contract: Value = serde_json::from_str(crate::operations::RESPONSE_SCHEMA).unwrap();
    let position = &contract["$defs"]["event"]["properties"]["runtimeEvent"]["anyOf"][0]
        ["properties"]["position"];
    assert_eq!(position["minimum"], 0);
    assert_eq!(position["maximum"], MAX_HOME_ROWS - 1);
    let rows: Vec<_> = (0..MAX_HOME_ROWS).map(Value::from).collect();
    let mut count = 0;
    for (offset, batch) in batches(&rows) {
        assert_eq!(offset, count);
        assert!(batch.len() <= HOME_BATCH_SIZE);
        count += batch.len();
    }
    assert_eq!(count, MAX_HOME_ROWS);
}

impl Runtime {
    pub fn home(&mut self, index: usize, page: i32) -> Result<Value, String> {
        self.guest()
            .home_with_transport(index, page, None, false, || {})
    }
}
impl Guest<'_> {
    pub(super) fn home_with_transport(
        &mut self,
        index: usize,
        page: i32,
        transport: Option<Transport>,
        report: bool,
        cancel: impl Fn(),
    ) -> Result<Value, String> {
        let object = self.provider(index)?;
        self.begin_provider_operation();
        let rows = self
            .context
            .invoke_on(object, "getMainPage", "()Ljava/util/List;", &[])
            .map_err(|e| self.execution_error(e))?;
        let rows = jsoncodec::encode(self.context.vm(), rows, 0).map_err(|e| format!("{e:?}"))?;
        let rows = rows.as_array().ok_or("main page metadata missing")?;
        if rows.len() > MAX_HOME_ROWS {
            return Err("main page row limit".into());
        }
        let sequential = self
            .context
            .invoke_on(object, "getSequentialMainPage", "()Z", &[])
            .map_err(|e| self.execution_error(e))?
            .truthy();
        let mut responses = Vec::new();
        if let Some(transport) = transport.as_ref().filter(|_| !sequential && rows.len() > 1) {
            self.collect_idle();
            let results = Rc::new(RefCell::new(
                (0..rows.len())
                    .map(|_| HomeRow::Encoded(Vec::new()))
                    .collect::<Vec<_>>(),
            ));
            for (offset, chunk) in batches(rows) {
                let mut entries = Vec::new();
                for (index, row) in chunk.iter().enumerate() {
                    let position = offset + index;
                    let request =
                        request(self.context.vm(), row).map_err(|e| self.execution_error(e))?;
                    let results = results.clone();
                    entries.push(EntryPoint {
                        roots: vec![object, request.as_obj()],
                        body: Box::new(move |vm| {
                            let bytes = load(vm, object, page, request)?;
                            let response = publish(vm, position, report, bytes);
                            results.borrow_mut()[position] = response;
                            Ok(JValue::Null)
                        }),
                    });
                }
                scheduler::run_all(self.context.vm(), transport.clone(), &cancel, entries)
                    .map_err(|e| self.execution_error(e))?;
            }
            responses = std::mem::take(&mut *results.borrow_mut());
        } else {
            let delay = if sequential {
                self.context
                    .invoke_on(object, "getSequentialMainPageDelay", "()J", &[])
                    .map_err(|e| self.execution_error(e))?
                    .as_long()
                    .max(0) as u64
            } else {
                0
            };
            for (position, row) in rows.iter().enumerate() {
                self.collect_idle();
                if position > 0 && delay > 0 {
                    wait_between_pages(&self.context.vm().execution, delay)
                        .map_err(|e| self.execution_error(e))?;
                }
                let request =
                    request(self.context.vm(), row).map_err(|e| self.execution_error(e))?;
                let result = Rc::new(RefCell::new(Vec::new()));
                if let Some(transport) = transport.clone() {
                    let output = result.clone();
                    scheduler::run(self.context.vm(), transport, &cancel, move |vm| {
                        *output.borrow_mut() = load(vm, object, page, request)?;
                        Ok(JValue::Null)
                    })
                    .map_err(|e| self.execution_error(e))?;
                } else {
                    *result.borrow_mut() = load(self.context.vm(), object, page, request)
                        .map_err(|e| self.execution_error(e))?;
                }
                let bytes = std::mem::take(&mut *result.borrow_mut());
                responses.push(publish(self.context.vm(), position, report, bytes));
            }
        }
        // Pages now belong to host JSON. Release the last guest response before
        // assembling the output and invoking discovery metadata getters.
        self.collect_idle();
        assemble(rows, responses, || self.catalog_metadata(object))
    }
}

enum HomeRow {
    Encoded(Vec<u8>),
    Decoded(Vec<Value>),
}

fn assemble(
    rows: &[Value],
    responses: Vec<HomeRow>,
    metadata: impl FnOnce() -> Option<Metadata>,
) -> Result<Value, String> {
    let responses = responses
        .into_iter()
        .enumerate()
        .map(|(position, response)| match response {
            HomeRow::Encoded(bytes) => decode_shelves(position, &bytes),
            HomeRow::Decoded(items) => Ok(items),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let metadata = metadata();
    let mut shelves = Vec::new();
    for (row, mut items) in rows.iter().zip(responses) {
        canonical::home_shelves(&mut items, metadata.as_ref().zip(row["data"].as_str()));
        shelves.extend(items);
    }
    Ok(Value::Object(serde_json::Map::from_iter([(
        "shelves".into(),
        Value::Array(shelves),
    )])))
}

fn publish(vm: &Vm, position: usize, report: bool, bytes: Vec<u8>) -> HomeRow {
    let Some(emit) = vm.event_sink.as_ref().filter(|_| report) else {
        return HomeRow::Encoded(bytes);
    };
    if bytes.len() > 400 * 1024 {
        return HomeRow::Encoded(bytes);
    }
    let Ok(mut shelves) = decode_shelves(position, &bytes) else {
        // Preserve final assembly's validation of malformed responses.
        return HomeRow::Encoded(bytes);
    };
    if shelves.is_empty() {
        return HomeRow::Encoded(bytes);
    }
    canonical::home_shelves(&mut shelves, None);
    // The callback borrows the event synchronously. Reuse its cards for final assembly.
    let mut event = json!({"runtimeEvent": {"position": position, "page": {}}});
    event["runtimeEvent"]["page"]["shelves"] = Value::Array(shelves);
    if serde_json::to_vec(&event).is_ok_and(|data| data.len() < 512 * 1024) {
        emit(&event);
    }
    // Keep compact bytes between tasks in the memory-limited helper and for large rows.
    if vm.execution.memory_pressure.is_none() && bytes.len() <= 32 * 1024 {
        if let Value::Array(items) = event["runtimeEvent"]["page"]["shelves"].take() {
            return HomeRow::Decoded(items);
        }
    }
    HomeRow::Encoded(bytes)
}

fn decode_shelves(position: usize, bytes: &[u8]) -> Result<Vec<Value>, String> {
    let mut response: Value = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    // Android permits a null HomePageResponse for an individual row.
    // Keep the original positions so later pages merge into the right shelf.
    if response.is_null() {
        return Ok(Vec::new());
    }
    let mut shelves = Vec::new();
    let has_next = response["hasNext"].clone();
    for (part, list) in response
        .get_mut("items")
        .and_then(Value::as_array_mut)
        .ok_or("home page items missing")?
        .iter_mut()
        .enumerate()
    {
        let mut shelf =
            json!({"id":format!("{position}:{part}"),"title":list["name"],"hasNextPage":has_next});
        shelf["items"] = list
            .get_mut("list")
            .map(Value::take)
            .ok_or("home shelf items missing")?;
        if let Some(horizontal) = list["isHorizontalImages"].as_bool() {
            shelf["artworkLayout"] = json!(if horizontal { "landscape" } else { "portrait" });
        }
        shelves.push(shelf);
    }
    Ok(shelves)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::{Arc, Mutex},
        time::{Duration, Instant},
    };
    #[test]
    fn null_home_sections_keep_later_shelf_identity() {
        let rows = [json!({"data":"a"}), json!({"data":"b"})];
        let page = assemble(
            &rows,
            vec![
                HomeRow::Encoded(b"null".to_vec()),
                HomeRow::Encoded(br#"{"hasNext":true,"items":[{"name":"B","list":[]}]}"#.to_vec()),
            ],
            || None,
        )
        .unwrap();
        assert_eq!(page["shelves"][0]["id"], "1:0");
        assert_eq!(page["shelves"][0]["hasNextPage"], true);
        assert!(assemble(&rows[..1], vec![HomeRow::Encoded(b"{}".to_vec())], || None).is_err());
    }

    fn runtime() -> Runtime {
        let libraries: Vec<&[u8]> = vec![
            include_bytes!("../../../../Resources/Cloudstream/cloudstream.dex"),
            include_bytes!("../../../../Resources/Cloudstream/jackson.dex"),
            include_bytes!("../../../../Resources/Cloudstream/kotlin-support.dex"),
            include_bytes!("../../../../Resources/Cloudstream/nicehttp.dex"),
            include_bytes!("../../../../Resources/Cloudstream/datetime.dex"),
            include_bytes!("../../../../Resources/Cloudstream/cryptography.dex"),
        ];
        let mut runtime = Runtime::prepare(
            include_bytes!("../../../../Tests/Fixtures/concurrent-lookup.cs3"),
            &libraries,
        )
        .unwrap();
        runtime
            .initialize_plugin("Lapp/cloudstream/ConcurrentLookupFixture;")
            .unwrap();
        runtime
    }
    #[test]
    fn published_rows_merge_with_compact_rows_in_metadata_order() {
        let mut runtime = runtime();
        let vm = runtime.context.vm();
        vm.event_sink = Some(Arc::new(|_| {}));
        let rows = [json!({"data":"a"}), json!({"data":"b"})];
        let bytes = br#"{"items":[{"name":"A","list":[1]},{"name":"B","list":[2]}]}"#.to_vec();
        let second = publish(vm, 1, true, bytes.clone());
        assert!(matches!(second, HomeRow::Decoded(_)));
        let mut padded = bytes.clone();
        padded.resize(33 * 1024, b' ');
        let first = publish(vm, 0, true, padded);
        assert!(matches!(first, HomeRow::Encoded(_)));
        let expected = assemble(
            &rows,
            vec![HomeRow::Encoded(bytes.clone()), HomeRow::Encoded(bytes)],
            || None,
        )
        .unwrap();
        assert_eq!(
            assemble(&rows, vec![first, second], || None).unwrap(),
            expected
        );
        let invalid = publish(vm, 0, true, b"{}".to_vec());
        assert!(assemble(&rows[..1], vec![invalid], || None).is_err());
    }
    #[test]
    fn explicit_sequential_sections_keep_order_and_delay() {
        let mut runtime = runtime();
        let provider = runtime.providers[0];
        runtime
            .context
            .invoke_on(provider, "setSequentialMainPage", "(Z)V", &[JValue::Int(1)])
            .unwrap();
        runtime
            .context
            .invoke_on(
                provider,
                "setSequentialMainPageDelay",
                "(J)V",
                &[JValue::Long(10)],
            )
            .unwrap();
        let arrivals = Arc::new(Mutex::new(Vec::new()));
        let observed = arrivals.clone();
        let transport: Transport = Arc::new(move |request| {
            let index: u8 = request.url.rsplit('/').next().unwrap().parse().unwrap();
            observed.lock().unwrap().push((index, Instant::now()));
            let mut response = dexvm::vm::native::http::HttpResp::ok("");
            response.code = 200 + index as i32;
            response.body = Some(vec![index + 1]);
            Ok(response)
        });
        let synchronous = transport.clone();
        runtime.set_http(move |request| synchronous(request));
        let updates = Arc::new(Mutex::new(Vec::new()));
        let captured = updates.clone();
        runtime.context.vm().event_sink = Some(Arc::new(move |event| {
            captured.lock().unwrap().push(event["runtimeEvent"].clone());
        }));
        let response = runtime
            .guest()
            .home_with_transport(0, 2, Some(transport), true, || {})
            .unwrap();
        let arrivals = arrivals.lock().unwrap();
        assert_eq!(
            arrivals.iter().map(|(index, _)| *index).collect::<Vec<_>>(),
            (0..8).collect::<Vec<_>>()
        );
        for pair in arrivals.windows(2) {
            assert!(pair[1].1.duration_since(pair[0].1) >= Duration::from_millis(10));
        }
        assert_eq!(response["shelves"].as_array().unwrap().len(), 8);
        for (index, shelf) in response["shelves"].as_array().unwrap().iter().enumerate() {
            let updates = updates.lock().unwrap();
            assert_eq!(updates[index]["position"], index);
            assert_eq!(updates[index]["page"]["shelves"][0]["id"], shelf["id"]);
            assert_eq!(shelf["title"], format!("Section {index}"));
        }
    }
    #[test]
    fn sequential_delay_observes_cancellation() {
        let mut control = dexvm::vm::execution::ExecutionControl::default();
        control.deadline = Some(Instant::now() + Duration::from_millis(20));
        let start = Instant::now();
        assert!(wait_between_pages(&control, 60_000).is_err());
        assert!(start.elapsed() < Duration::from_secs(1));
    }
    #[test]
    fn direct_link_provider_leaves_sdk_extractors_lazy() {
        let mut runtime = runtime();
        runtime.initialize_extractors().unwrap();
        let vm = runtime.context.vm();
        let registry = vm
            .ensure_class_by_desc("Lcom/lagradost/cloudstream3/utils/ExtractorApiKt;")
            .unwrap();
        assert_eq!(vm.classes[registry as usize].clinit_state, 0);
        vm.invoke_static(
            "Lcom/lagradost/cloudstream3/utils/ExtractorApiKt;",
            "getExtractorApis",
            "()Lcom/lagradost/cloudstream3/utils/AtomicMutableList;",
            vec![],
        )
        .unwrap();
        assert_eq!(vm.classes[registry as usize].clinit_state, 2);
    }
}
