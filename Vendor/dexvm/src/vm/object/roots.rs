use super::*;

pub(super) fn push_all(values: &[JValue], out: &mut Vec<u32>) {
    for value in values {
        if let JValue::Obj(id) = value {
            out.push(*id);
        }
    }
}

pub(super) fn push(value: Option<&JValue>, out: &mut Vec<u32>) {
    if let Some(JValue::Obj(id)) = value {
        out.push(*id);
    }
}

impl Native {
    pub(crate) fn collect_refs(&self, out: &mut Vec<u32>) {
        match self {
            Native::Array(ArrayData::Obj(v)) => push_all(v, out),
            #[cfg(feature = "android")]
            Native::JsonReader { reader, buffer, .. } => push_all(&[*reader, *buffer], out),
            Native::BufferedReader { reader, buffer, .. } => push_all(&[*reader, *buffer], out),
            // ProtoDecoder holds no JValue references (only wire data).
            Native::ProtoDecoder { .. } => {}
            Native::Mutex { owner, .. } => push(Some(owner), out),
            Native::Timer { thread, .. } => push(Some(thread), out),
            Native::TraceElement(..) | Native::TimerTask { .. } => {}
            Native::Throwable { cause, .. } => push(Some(cause), out),
            Native::ResultFailure(t) | Native::BoxedResult(t) => push(Some(t), out),
            Native::Deferred {
                value,
                error,
                completion_handles,
                lazy,
                ..
            } => {
                push_all(&[*value, *error], out);
                push_all(completion_handles, out);
                if let Some(job) = lazy {
                    push_all(&[job.scope, job.block], out);
                }
            }
            Native::CoroutineCompletionHandle(handler) => push(handler.as_ref(), out),
            Native::ComparatorSelectors(selectors) => push(Some(selectors), out),
            Native::CoroutineChannel { values, cause, .. } => {
                for value in values {
                    push(Some(value), out);
                }
                push(Some(cause), out);
            }
            Native::CoroutineChannelIterator { channel, reserved } => {
                push(Some(channel), out);
                push(reserved.as_ref(), out);
            }
            Native::SharedFlow(buffer) => {
                for value in &buffer.values {
                    push(Some(value), out);
                }
            }
            Native::StateFlow { value, .. } => push(Some(value), out),
            Native::TextWriter { destination, .. } => {
                if let WriterDestination::Delegate(writer)
                | WriterDestination::Stream { output: writer, .. } = destination
                {
                    push(Some(writer), out);
                }
            }
            Native::RxObservable {
                values,
                error,
                callable,
                operators,
            } => {
                push_all(values, out);
                push_all(&[*error, *callable], out);
                for operator in operators {
                    match operator {
                        RxOperator::Map(callback)
                        | RxOperator::FlatMap(callback)
                        | RxOperator::DoOnNext(callback)
                        | RxOperator::OnErrorReturn(callback)
                        | RxOperator::OnErrorResumeNext(callback)
                        | RxOperator::DoOnTerminate(callback) => push(Some(callback), out),
                        RxOperator::ToList => {}
                    }
                }
            }
            Native::List(v) | Native::Set(v) | Native::ArrayDeque(v) | Native::CookieStore(v) => {
                push_all(v, out)
            }
            Native::ApplicationCallbacks {
                activity,
                components,
            } => {
                push_all(activity, out);
                push_all(components, out);
            }
            Native::ArrayStream(array) => push(array.as_ref(), out),
            Native::BlockingQueue { items, .. } => {
                for item in items {
                    push(Some(item), out);
                }
            }
            Native::HostWebSocket {
                request, listener, ..
            } => push_all(&[*request, *listener], out),
            Native::Dispatcher { executor, .. } => push(Some(executor), out),
            Native::ThreadPool {
                queue,
                factory,
                rejection,
                ..
            } => {
                push_all(&[*queue, *factory, *rejection], out);
            }
            Native::ExecutorWorker { pool, first } => {
                push_all(&[*pool, *first], out);
            }
            Native::CompletionService { executor, queue } => push_all(&[*executor, *queue], out),
            Native::ExecutorFuture { state, completion } => {
                push(Some(completion), out);
                match state {
                    ExecutorTask::Pending(value) | ExecutorTask::Complete(Ok(value)) => {
                        push(Some(value), out)
                    }
                    ExecutorTask::Complete(Err(exception)) => out.push(*exception),
                    ExecutorTask::Running | ExecutorTask::Cancelled => {}
                }
            }
            Native::GuestListener { pending, .. } => {
                for socket in pending {
                    push(Some(socket), out);
                }
            }
            Native::GuestSocket { input, output, .. } => {
                push_all(&[*input, *output], out);
            }
            Native::StreamDelegate(input) => push(Some(input), out),
            Native::PriorityQueue { comparator, items } => {
                push(Some(comparator), out);
                push_all(items, out);
            }
            Native::CookieManager { store, policy } => {
                push_all(&[*store, *policy], out);
            }
            Native::GeneratorSequence { block } => push(Some(block), out),
            Native::GeneratorScope { iterator } => push(Some(iterator), out),
            Native::GeneratorIterator {
                delegate,
                block,
                scope,
                continuation,
                next,
                ..
            } => {
                push(block.as_ref(), out);
                push_all(&[*scope, *continuation], out);
                push(delegate.as_ref(), out);
                push(next.as_ref(), out);
            }
            Native::SelectClauses(clauses) => {
                for (job, block) in clauses {
                    push_all(&[*job, *block], out);
                }
            }
            Native::AwaitClause(job) => push(Some(job), out),
            Native::CoroutineContext(values) => push_all(values, out),
            Native::CoroutineContextElement { key } => push(Some(key), out),
            Native::MapBackedSet(map) => push(Some(map), out),
            Native::CoroutineScope { context } => push(Some(context), out),
            Native::StyledText { spans, .. } => {
                for (span, ..) in spans {
                    push(Some(span), out);
                }
            }
            Native::ForegroundColor(_) => {}
            Native::BrowserScript { view, .. } => push(Some(view), out),
            Native::AndroidView {
                properties,
                context,
                parent,
                children,
                text,
                click,
            } => {
                push_all(&[*context, *parent], out);
                push_all(children, out);
                push_all(&[*text, *click], out);
                properties.collect_refs(out);
            }
            Native::AndroidDialog(dialog) => {
                push_all(&dialog.item_buttons, out);
                for value in [
                    dialog.message,
                    dialog.sheet_behavior,
                    dialog.back_dispatcher,
                    dialog.window,
                    dialog.context,
                    dialog.title,
                    dialog.custom_title,
                    dialog.content,
                    dialog.cancel,
                    dialog.dismiss,
                    dialog.on_show,
                    dialog.key_listener,
                    dialog.negative_button,
                    dialog.positive_button,
                    dialog.neutral_button,
                    dialog.browser,
                ] {
                    push(Some(&value), out);
                }
            }
            Native::BrowserView(view) => {
                view.properties.collect_refs(out);
                push_all(
                    &[
                        view.dialog,
                        view.context,
                        view.parent,
                        view.settings,
                        view.client,
                        view.chrome_client,
                        view.find_listener,
                        view.settings_metadata,
                    ],
                    out,
                );
                for (_, value) in &view.interfaces {
                    push(Some(value), out);
                }
            }
            Native::BrowserResponse {
                mime,
                encoding,
                reason,
                headers,
                data,
                ..
            } => {
                for value in [mime, encoding, reason, headers, data] {
                    push(Some(value), out);
                }
            }
            Native::HostContinuation {
                completion,
                result,
                error,
                hooks,
            } => {
                push(Some(completion), out);
                push(result.as_ref(), out);
                push(Some(error), out);
                push_all(hooks, out);
            }
            Native::Map(v) | Native::Lru { entries: v, .. } => {
                for (k, val) in v {
                    push_all(&[*k, *val], out);
                }
            }
            Native::WeakMap(entries) => {
                for (_, value) in entries {
                    push(Some(value), out);
                }
            }
            Native::Iter(k) => match k {
                IterKind::List { list, .. } => out.push(*list),
                IterKind::MapEntries { map, .. }
                | IterKind::MapKeys { map, .. }
                | IterKind::MapValues { map, .. } => out.push(*map),
                IterKind::Set { set, .. } => out.push(*set),
                #[cfg(feature = "jsoup")]
                IterKind::Jsoup { .. } => {}
            },
            Native::IteratorSequence { iterator } => push(iterator.as_ref(), out),
            Native::MapEntry { map, .. } => out.push(*map),
            Native::WeakMapEntry { map, key } => {
                push_all(&[*map, *key], out);
            }
            Native::OkioOutputStream(buffer) => out.push(*buffer),
            Native::GzipOutputStream { target, .. } => push(Some(target), out),
            Native::WeakReference { queue, .. } => push(queue.as_ref(), out),
            Native::ReferenceQueue(entries) => {
                for entry in entries {
                    push(Some(entry), out);
                }
            }
            Native::Lazy(v) | Native::DataStream(v) => push(Some(v), out),
            Native::TypeVariable { bounds, .. } => push_all(bounds, out),
            Native::GenericArrayType(component) => push(Some(component), out),
            Native::ParameterizedType {
                owner, arguments, ..
            } => {
                push(Some(owner), out);
                push_all(arguments, out);
            }
            Native::WildcardType { upper, lower } => {
                push(Some(upper), out);
                push(lower.as_ref(), out);
            }
            Native::ThreadLocal(v) => push(v.as_ref(), out),
            Native::KotlinLazy { f, value, .. } => {
                push(Some(f), out);
                if let Some(v) = value {
                    push(Some(v), out);
                }
            }
            Native::Thread {
                group, runnable, ..
            } => {
                push_all(&[*group, *runnable], out);
            }
            Native::Pair(a, b) => {
                push_all(&[*a, *b], out);
            }
            Native::HexFormat(_) => {}
            Native::HexFormatBytesBuilder(parent) => push(Some(parent), out),
            Native::Triple(a, b, c) => {
                push_all(&[*a, *b, *c], out);
            }
            Native::UrlConnection { proxy, output, .. } => {
                if let Some(output) = output {
                    out.push(output.get() - 1);
                }
                if let Some(proxy) = proxy {
                    out.push(proxy.get() - 1);
                }
            }
            Native::OkHttpBuilder(config) | Native::OkHttpClient(config) => {
                push_all(&config.interceptors, out);
                push_all(&config.network_interceptors, out);
                if let Some(pool) = config.connection_pool {
                    out.push(pool.get() - 1);
                }
                push(Some(&config.dispatcher), out);
                if let Some(proxy) = config.proxy {
                    out.push(proxy.get() - 1);
                }
                for edge in [config.dns, config.proxy_selector, config.tls_factory]
                    .into_iter()
                    .flatten() {
                    out.push(edge.get() - 1);
                }
            }
            Native::Call {
                request, client, ..
            } => {
                push_all(&[*request, *client], out);
            }
            Native::Chain {
                interceptors,
                request,
                call,
                ..
            } => {
                push_all(interceptors, out);
                push_all(&[*request, *call], out);
            }
            Native::ResponseBuilder {
                body,
                request,
                prior,
                ..
            } => {
                push(body.as_ref(), out);
                push(request.as_ref(), out);
                push(prior.as_ref(), out);
            }
            Native::Request { body, .. } => push(body.as_ref(), out),
            Native::RequestBuilder { body, .. } => push(body.as_ref(), out),
            Native::Response { request, prior, .. } => {
                push_all(&[*request, *prior], out);
            }
            #[cfg(feature = "java")]
            Native::CertificateKeyStore(_) | Native::TrustManagerFactory(_) | Native::RsaPrivate(_) | Native::ClientManager(_) => {}
            Native::Polymorphic { base } => push(Some(base), out),
            Native::SerializersModule { polys } => {
                for (base, subs, default) in polys {
                    push(Some(base), out);
                    for (_, serializer) in subs {
                        push(Some(serializer), out);
                    }
                    if let Some(d) = default {
                        push(Some(d), out);
                    }
                }
            }
            Native::JsonWithModule { module, .. } => push(Some(module), out),
            Native::EnumSerializer { values, .. } => push_all(values, out),
            Native::Json(_)
            | Native::JsonEncoder { .. }
            | Native::SerialDescriptor { .. }
            | Native::JsonElementSerializer
            | Native::PrimitiveSerializer(_) => {}
            Native::JsonDecoder {
                element, members, ..
            } => {
                push(Some(element), out);
                if let Some(m) = members {
                    for (_, v) in m {
                        push(Some(v), out);
                    }
                }
            }
            Native::ArrayListSerializer { child } => push(Some(child), out),
            Native::LinkedHashMapSerializer { key, value } => {
                push_all(&[*key, *value], out);
            }
            Native::Intent { extras, .. } => {
                for (_, value) in extras {
                    push(Some(value), out);
                }
            }
            Native::AndroidWindow {
                decor, attributes, ..
            } => {
                push_all(&[*decor, *attributes], out);
            }
            Native::Activity {
                window,
                intent,
                content_view,
                focused_view,
                fragment_manager,
                ..
            } => {
                push_all(
                    &[
                        *window,
                        *intent,
                        *content_view,
                        *focused_view,
                        *fragment_manager,
                    ],
                    out,
                );
            }
            Native::Preference {
                key,
                title,
                summary,
                default_value,
                options,
                ..
            } => {
                push(key.as_ref(), out);
                push(title.as_ref(), out);
                push(summary.as_ref(), out);
                push(Some(default_value), out);
                options.trace(out);
            }
            Native::PreferenceScreen { children, title } => {
                push_all(children, out);
                push(title.as_ref(), out);
            }
            Native::GraphicsShader(shader) => {
                if let GraphicsShader::Image { bitmap, .. } = shader.as_ref() {
                    out.push(*bitmap);
                }
            }
            Native::Canvas {
                bitmap,
                clip,
                stack,
                ..
            } => {
                out.push(*bitmap);
                out.extend(*clip);
                out.extend(stack.iter().filter_map(|(_, mask)| *mask));
            }
            Native::DelegatedSecureRandom(spi) => out.push(*spi),
            Native::JsonObj(pairs) => {
                for (_, value) in pairs {
                    push(Some(value), out);
                }
            }
            Native::JsonArr(items) => push_all(items, out),
            #[cfg(feature = "quickjs")]
            Native::QuickJs(_) => {}
            #[cfg(feature = "quickjs")]
            Native::Rhino(value) => value.roots(out),
            #[cfg(feature = "jsoup")]
            Native::JsoupDoc(_) => {}
            #[cfg(feature = "jsoup")]
            Native::JsoupElement { .. } | Native::JsoupElements { .. } => {}
            Native::ArrayDesc(ArrayData::Obj(v)) => push_all(v, out),
            Native::JsonNull
            | Native::JsonCursor { .. }
            | Native::Str(_)
            | Native::Array(_)
            | Native::ClassObj(_)
            | Native::ReflectConstructor { .. }
            | Native::ReflectMethod { .. }
            | Native::ReflectAnnotation { .. }
            | Native::StringBuilder(_)
            | Native::IntBox(_)
            | Native::LongBox(_)
            | Native::FloatBox(_)
            | Native::DoubleBox(_)
            | Native::CharBox(_)
            | Native::BoolBox(_)
            | Native::ShortBox(_)
            | Native::ByteBox(_)
            | Native::Enum { .. }
            | Native::Pattern { .. }
            | Native::Matcher(_)
            | Native::MessageDigest { .. }
            | Native::SecureRandom(_)
            | Native::CipherState(_)
            | Native::Key(_)
            | Native::GcmSpec { .. }
            | Native::PbeKeySpec { .. }
            | Native::Mac { .. }
            | Native::Inflater { .. }
            | Native::Semaphore(_)
            | Native::ZipReader { .. }
            | Native::ZipFile(_)
            | Native::ApplicationZip
            | Native::InterfaceAddress(_, _)
            | Native::GuestDomain(_)
            | Native::GuestCodeSource
            | Native::ZipEntry { .. }
            | Native::BigInt(_)
            | Native::EcPrivate(_)
            | Native::RsaPublic(_)
            | Native::RsaFactory
            | Native::EcPublic(_)
            | Native::EcSignature(_)
            | Native::BigDecimal { .. }
            | Native::CodingAction(_)
            | Native::CharsetDecoder { .. }
            | Native::ByteBuffer { .. }
            | Native::PrintStream
            | Native::Random(_)
            | Native::KotlinRandom(_)
            | Native::Date(_)
            | Native::Calendar { .. }
            | Native::GuestPool(_)
            | Native::Opaque
            | Native::SharedPreferences(_)
            | Native::SharedPreferencesEditor { .. }
            | Native::Bitmap { .. }
            | Native::Paint { .. }
            | Native::GraphicsPath(_)
            | Native::File { .. }
            | Native::AtomicFile { .. }
            | Native::TimeZone(_)
            | Native::DefaultTimeZone
            | Native::DateFormatter { .. }
            | Native::ParsePosition(_)
            | Native::ReentrantLock { .. }
            | Native::HttpUrl(_)
            | Native::FormBody(_)
            | Native::MultipartBuilder { .. }
            | Native::Headers(_)
            | Native::Cookie { .. }
            | Native::CookiePolicy(_)
            | Native::Field { .. }
            | Native::AtomicBool(_)
            | Native::AtomicInt(_)
            | Native::AtomicLong(_)
            | Native::CountDownLatch(_)
            | Native::CoroutineSemaphore { .. }
            | Native::LocalDay(_)
            | Native::LocalNanos(_)
            | Native::LocalDateAndTime { .. }
            | Native::EpochMillis(_)
            | Native::Duration(_)
            | Native::MonotonicTimeMark(_)
            | Native::IntRange(..)
            | Native::IntProgression(..)
            | Native::IntProgressionIterator { .. }
            | Native::CharRange(..)
            | Native::LongRange(..)
            | Native::ArrayDesc(_)
            | Native::RespBody(_)
            | Native::RequestBody { .. }
            | Native::InterruptedStream { .. }
            | Native::ByteArrayInputStream { .. }
            | Native::Reader(_)
            | Native::FileTreeWalk { .. }
            | Native::FileTreeIterator { .. }
            | Native::CharacterReader { .. }
            | Native::ByteArrayOutputStream(_)
            | Native::LimitedOutputStream { .. }
            | Native::ResourceBundle(_)
            | Native::CacheControl { .. }
            | Native::CacheControlBuilder { .. }
            | Native::Cache { .. }
            | Native::URI(_)
            | Native::Timeout { .. }
            | Native::OkioBuf { .. }
            | Native::OkioSink { .. }
            | Native::BrowserSettings { .. }
            | Native::BrowserRequest { .. }
            | Native::Type { .. } => {}
        }
    }
}
