//! Exhaustive payload vocabulary for host-backed guest objects.

use super::*;

#[derive(Clone)]
pub enum Native {
    GraphicsShader(Box<GraphicsShader>),
    /// java.lang.String payload.
    Str(String),
    /// Java array storage.
    Array(ArrayData),
    /// java.lang.Class instance: wraps a class id, or a primitive descriptor.
    ClassObj(ClassOrPrim),
    /// java.lang.Throwable and subclasses.
    Throwable {
        trace: std::rc::Rc<[(u32, u32, u32)]>,
        message: Option<String>,
        cause: JValue,
    },
    TraceElement(u32, u32, u32),
    Timer {
        thread: JValue,
        cancelled: bool,
        busy: bool,
    },
    TimerTask {
        used: bool,
        cancelled: bool,
        last: i64,
    },
    StyledText {
        text: String,
        spans: Vec<(JValue, i32, i32, i32)>,
    },
    ForegroundColor(i32),
    /// java.lang.StringBuilder.
    StringBuilder(String),
    // boxed primitives
    IntBox(i32),
    LongBox(i64),
    FloatBox(f32),
    DoubleBox(f64),
    CharBox(u16),
    BoolBox(bool),
    ShortBox(i16),
    ByteBox(i8),
    /// java.lang.Enum instances.
    Enum {
        name: String,
        ordinal: i32,
    },
    GeneratorSequence {
        block: JValue,
    },
    GeneratorIterator {
        block: Option<JValue>,
        scope: JValue,
        continuation: JValue,
        delegate: Option<JValue>,
        next: Option<JValue>,
        done: bool,
        failed: bool,
    },
    GeneratorScope {
        iterator: JValue,
    },
    // Only the queue is a strong edge. Clear unmarked referents before slot reuse.
    WeakReference {
        referent: Option<JValue>,
        queue: Option<JValue>,
        enqueued: bool,
    },
    ReferenceQueue(std::collections::VecDeque<JValue>),
    CoroutineContext(Vec<JValue>),
    SelectClauses(Vec<(JValue, JValue)>),
    AwaitClause(JValue),
    CoroutineContextElement {
        key: JValue,
    },
    MapBackedSet(JValue),
    CoroutineScope {
        context: JValue,
    },
    BrowserScript {
        view: JValue,
        id: String,
    },
    AndroidView {
        properties: Box<ViewProperties>,
        context: JValue,
        parent: JValue,
        children: Vec<JValue>,
        text: JValue,
        click: JValue,
    },
    // Keep infrequently used large payloads outside the inline arena slot.
    AndroidDialog(Box<AndroidDialogState>),
    BrowserView(Box<BrowserViewState>),
    BrowserSettings {
        network_only: bool,
        zoom: [bool; 3],
        text_zoom: i32,
        session: String,
        user_agent: String,
    },
    BrowserRequest {
        url: String,
        method: String,
        headers: Vec<(String, String)>,
        main_frame: bool,
    },
    BrowserResponse {
        mime: JValue,
        encoding: JValue,
        status: i32,
        reason: JValue,
        headers: JValue,
        data: JValue,
    },
    HostContinuation {
        completion: JValue,
        result: Option<JValue>,
        error: JValue,
        hooks: Vec<JValue>,
    },
    ReflectConstructor {
        class: u32,
        slot: u32,
    },
    ReflectMethod {
        class: u32,
        slot: u32,
    },
    ReflectAnnotation {
        dex: u32,
        elements: crate::dex::Annotation,
    },
    /// java.lang.reflect.Field (from Class.getDeclaredField).
    Field {
        class: u32,
        name: u32,
    },
    TypeVariable {
        name: String,
        bounds: Vec<JValue>,
    },
    GenericArrayType(JValue),
    ParameterizedType {
        raw: u32,
        owner: JValue,
        arguments: Vec<JValue>,
    },
    WildcardType {
        upper: JValue,
        lower: Option<JValue>,
    },
    /// java.util.concurrent.atomic.AtomicBoolean.
    AtomicBool(bool),
    /// java.util.concurrent.atomic.AtomicInteger.
    AtomicInt(i32),
    AtomicLong(i64),
    /// java.util.concurrent.CountDownLatch count.
    CountDownLatch(i32),
    /// kotlinx.coroutines Mutex state; coroutines execute synchronously here.
    Mutex {
        locked: bool,
        owner: JValue,
    },
    /// Synchronous guest coroutine semaphore; no host threads share this state.
    CoroutineSemaphore {
        available: i32,
        capacity: i32,
    },
    /// Buffered channel for the synchronous guest coroutine scheduler.
    CoroutineChannel {
        overflow: i32,
        values: std::collections::VecDeque<JValue>,
        capacity: usize,
        closed: bool,
        cause: JValue,
    },
    CoroutineChannelIterator {
        channel: JValue,
        reserved: Option<JValue>,
    },
    SharedFlow(Box<crate::vm::native::kotlinx::shared_flow::Buffer>),
    StateFlow {
        value: JValue,
        revision: u64,
    },
    TextWriter {
        destination: WriterDestination,
        pending: Vec<u16>,
        capacity: usize,
        closed: bool,
    },
    FileTreeWalk {
        root: String,
        depth: usize,
    },
    FileTreeIterator {
        pending: Vec<(std::path::PathBuf, usize)>,
        next: Option<String>,
        depth: usize,
    },
    /// java.time.LocalDate (days since epoch).
    LocalDay(i64),
    LocalNanos(i64),
    LocalDateAndTime {
        days: i64,
        nanos: i64,
    },
    /// java.time.Instant / ZonedDateTime (epoch millis).
    EpochMillis(i64),
    List(Vec<JValue>),
    /// java.util.HashMap / LinkedHashMap.
    Map(Vec<(JValue, JValue)>),
    Lru {
        capacity: usize,
        entries: Vec<(JValue, JValue)>,
    },
    JsonCursor {
        source: String,
        position: usize,
    },
    /// java.util.WeakHashMap holds values strongly and keys weakly.
    WeakMap(Vec<(JValue, JValue)>),
    /// java.util.HashSet / LinkedHashSet.
    Set(Vec<JValue>),
    /// Iterators.
    Iter(IterKind),
    /// Kotlin's iterator-backed sequence: hand out the original iterator once.
    IteratorSequence {
        iterator: Option<JValue>,
    },
    /// java.util.Map.Entry.
    MapEntry {
        map: u32,
        idx: usize,
    },
    WeakMapEntry {
        map: JValue,
        key: JValue,
    },
    /// java.util.regex.Pattern (source kept for `pattern()`/`toString()`).
    Pattern {
        re: std::rc::Rc<fancy_regex::Regex>,
        source: String,
    },
    /// java.util.regex.Matcher.
    Matcher(MatcherState),
    /// okhttp3.ResponseBody with a binary payload (image bytes etc.).
    RespBody(ResponseContent),
    /// okhttp3.RequestBody: serialized bytes plus the media type supplied by
    /// the extension (used for the `Content-Type` request header).
    RequestBody {
        data: Vec<u8>,
        content_type: Option<String>,
    },
    /// An actual partial read followed by a transport exception, not EOF.
    InterruptedStream {
        bytes: std::rc::Rc<Vec<u8>>,
        pos: usize,
    },
    /// Retain the wrapped guest stream, not a second copy of its buffer.
    DataStream(JValue),
    /// java.io.ByteArrayInputStream: cursor over in-memory bytes.
    ByteArrayInputStream {
        bytes: std::rc::Rc<Vec<u8>>,
        pos: usize,
    },
    /// java.io.InputStreamReader decoded text.
    Reader(String),
    #[cfg(feature = "android")]
    JsonReader {
        reader: JValue,
        buffer: JValue,
        cursor: Option<Box<crate::vm::native::android::json_reader::Cursor>>,
    },
    BufferedReader {
        reader: JValue,
        buffer: JValue,
        position: usize,
        end: usize,
        skip_lf: bool,
        closed: bool,
    },
    CharacterReader {
        units: Vec<u16>,
        position: usize,
        closed: bool,
    },
    /// java.io.ByteArrayOutputStream accumulated bytes.
    ByteArrayOutputStream(Vec<u8>),
    GzipOutputStream {
        target: JValue,
        bytes: Vec<u8>,
        finished: bool,
        closed: bool,
    },
    LimitedOutputStream {
        bytes: Vec<u8>,
        limit: usize,
    },
    /// java.io.OutputStream view that appends to an okio Buffer.
    OkioOutputStream(u32),
    /// java.util.ResourceBundle key/value entries.
    ResourceBundle(Vec<(String, String)>),
    /// okio.BufferedSource / okio.Buffer sharing a byte cursor.
    OkioBuf {
        bytes: std::rc::Rc<Vec<u8>>,
        pos: usize,
    },
    /// okio Sink / BufferedSink backed by a permission-checked host file.
    OkioSink {
        path: String,
        bytes: Vec<u8>,
        closed: bool,
    },
    /// okhttp3.OkHttpClient built from a builder: keeps interceptor lists.
    OkHttpClient(OkHttpConfig),
    /// okhttp3.Call: request plus the originating client (chain execution).
    Call {
        request: JValue,
        client: JValue,
        canceled: bool,
    },
    /// okhttp3.Interceptor$Chain under execution.
    Chain {
        interceptors: Vec<JValue>,
        pos: usize,
        request: JValue,
        call: JValue,
    },
    /// okhttp3.Response$Builder for interceptor rewrites.
    ResponseBuilder {
        code: i32,
        message: String,
        headers: Vec<(String, String)>,
        body: Option<JValue>,
        request: Option<JValue>,
        prior: Option<JValue>,
    },
    /// java.security.MessageDigest: algorithm code + accumulated input.
    ///
    /// 0 = SHA-256, 1 = SHA-1, 2 = MD5, 3 = SHA-384, 4 = SHA-512.
    MessageDigest {
        algo: u8,
        buf: Vec<u8>,
    },
    #[cfg(feature = "java")]
    ClientManager(Option<std::rc::Rc<ClientIdentity>>),
    #[cfg(feature = "java")]
    RsaPrivate(p256::elliptic_curve::zeroize::Zeroizing<Vec<u8>>),
    /// Ephemeral KeyStore; None means it has not been loaded.
    #[cfg(feature = "java")]
    CertificateKeyStore(Option<Vec<CertificateEntry>>),
    /// A snapshot of requested trust, never a transport authorization.
    #[cfg(feature = "java")]
    TrustManagerFactory(Option<TrustStoreIntent>),
    /// java.security.SecureRandom: OS-backed marker (no seeded PRNG state).
    SecureRandom(u64),
    DelegatedSecureRandom(u32),
    /// javax.crypto.Cipher: AES GCM/CBC/ECB state machine.
    CipherState(Box<CipherState>),
    /// javax.crypto.spec.SecretKeySpec key bytes.
    Key(Vec<u8>),
    /// javax.crypto.spec.GCMParameterSpec: tag bits + IV.
    GcmSpec {
        tag_bits: i32,
        iv: Vec<u8>,
    },
    /// javax.crypto.spec.PBEKeySpec: password + salt + iteration/length params.
    PbeKeySpec {
        password: Vec<u8>,
        salt: Vec<u8>,
        iterations: i32,
        key_len_bits: i32,
    },
    /// javax.crypto.Mac: initial keyed state and current state.
    Mac {
        algorithm: String,
        states: Option<Box<(MacState, MacState)>>,
    },
    /// java.util.zip.Inflater: accumulates `setInput` bytes, then
    /// decompresses in one shot on the first `inflate` call.
    Inflater {
        input: Vec<u8>,
        nowrap: bool,
        output: Option<Vec<u8>>,
        out_pos: usize,
    },
    /// java.util.concurrent.Semaphore: available permit count. This VM is
    /// single-threaded, so acquire/tryAcquire never actually block.
    Semaphore(i32),
    /// java.util.zip.ZipInputStream: eagerly-extracted (name, content)
    /// entries plus a cursor for `getNextEntry`.
    ZipReader {
        entries: Vec<(String, Vec<u8>)>,
        idx: i32,
    },
    /// Immutable ZIP snapshot; entries are inflated only when opened.
    ZipFile(std::rc::Rc<Vec<u8>>),
    ApplicationZip,
    InterfaceAddress(std::net::IpAddr, u8),
    GuestDomain(bool),
    GuestCodeSource,
    /// ZIP entries are looked up by name in their receiving archive.
    ZipEntry {
        name: String,
        size: i64,
    },
    /// java.math.BigInteger: arbitrary-precision signed integer.
    BigInt(num_bigint::BigInt),
    EcPrivate(Box<p256::SecretKey>),
    RsaPublic(Vec<u8>),
    RsaFactory,
    EcPublic(Box<p256::PublicKey>),
    EcSignature(Box<(sha2::Sha256, Option<EcSignatureKey>)>),
    /// java.math.BigDecimal: unscaled value + scale (the standard Java
    /// representation).
    BigDecimal {
        unscaled: num_bigint::BigInt,
        scale: i32,
    },
    CodingAction(CodingAction),
    CharsetDecoder {
        name: String,
        malformed: CodingAction,
        unmappable: CodingAction,
    },
    /// java.nio.ByteBuffer: backing bytes plus a read/write cursor.
    ByteBuffer {
        data: Vec<u8>,
        pos: usize,
        limit: usize,
        big_endian: bool,
    },
    /// java.io.PrintStream (writes to the VM output sink).
    PrintStream,
    /// java.util.Random (xorshift64*).
    Random(u64),
    /// Kotlin seeded Random: XorWow words and Weyl counter.
    KotlinRandom([u32; 6]),
    /// java.util.Date (epoch millis).
    Date(i64),
    /// java.util.Calendar (UTC epoch millis; host timezone-independent).
    Calendar {
        millis: i64,
        lenient: bool,
        first_day: i32,
        min_days: i32,
        pending: Option<Box<[i32; 7]>>,
    },
    /// java.util.Locale and other inert Java objects.
    Opaque,
    /// java.lang.Thread, including a background start deferred during registration.
    Thread {
        name: String,
        priority: i32,
        daemon: bool,
        alive: bool,
        interrupted: bool,
        started: bool,
        pending: bool,
        kotlin_block: bool,
        group: JValue,
        runnable: JValue,
    },
    /// Android SharedPreferences handle and a transactional editor.
    SharedPreferences(String),
    SharedPreferencesEditor {
        name: String,
        edits: Vec<PreferenceEdit>,
        clear: bool,
    },
    /// android.content.Intent: action/data and primitive/object extras.
    Intent {
        flags: i32,
        action: Option<String>,
        data: Option<String>,
        extras: Vec<(String, JValue)>,
    },
    /// android.app.Activity lifecycle state. UI launching remains host-owned.
    AndroidWindow {
        decor: JValue,
        attributes: JValue,
        bar_colors: [i32; 2],
    },
    Activity {
        window: JValue,
        intent: JValue,
        content_view: JValue,
        focused_view: JValue,
        requested_orientation: i32,
        fragment_manager: JValue,
        finished: bool,
    },
    /// AndroidX Preference state used by headless settings screens.
    Preference {
        key: Option<JValue>,
        title: Option<JValue>,
        summary: Option<JValue>,
        default_value: JValue,
        enabled: bool,
        visible: bool,
        options: Box<PreferenceOptions>,
    },
    PreferenceScreen {
        children: Vec<JValue>,
        title: Option<JValue>,
    },
    /// android.graphics.Bitmap: ARGB 32-bit pixel buffer.
    Bitmap {
        width: i32,
        height: i32,
        pixels: Vec<u32>,
    },
    /// Guest path commands (opcode and up to six coordinates).
    GraphicsPath(Vec<[f32; 7]>),
    /// android.graphics.Canvas: destination bitmap (arena id).
    Canvas {
        bitmap: u32,
        transform: [f32; 6],
        /// Immutable bitset in a guest int array. Saved states share it.
        clip: Option<u32>,
        stack: Vec<([f32; 6], Option<u32>)>,
    },
    /// android.graphics.Paint drawing state.
    Paint {
        color: i32,
        text_size: f32,
        stroke_width: f32,
        style: i32,
    },
    /// org.json.JSONObject: insertion-ordered key/value pairs.
    JsonObj(Vec<(String, JValue)>),
    /// org.json's singleton sentinel, distinct from a missing Java reference.
    JsonNull,
    /// org.json.JSONArray: indexed values.
    JsonArr(Vec<JValue>),
    /// app.cash.quickjs.QuickJs host engine (real QuickJS via rquickjs).
    #[cfg(feature = "quickjs")]
    QuickJs(std::rc::Rc<QuickJsHost>),
    #[cfg(feature = "quickjs")]
    Rhino(crate::vm::native::rhino::RhinoValue),
    /// java.io.File: real host path. Every `File` method operates on the
    /// actual filesystem (mkdirs/exists/lastModified/resolve/...).
    File {
        path: String,
    },
    AtomicFile {
        path: String,
        pending: Option<String>,
    },
    /// java.lang.reflect.Type produced by `FullTypeReference.getType()`:
    /// carries the concrete descriptor from the receiver's generic signature.
    Type {
        desc: String,
    },
    /// java.util.TimeZone (zone id string, e.g. "UTC", "GMT+07:00").
    TimeZone(String),
    DefaultTimeZone,
    /// java.text.SimpleDateFormat: pattern + resolved time zone id.
    DateFormatter {
        pattern: String,
        zone: String,
    },
    /// java.text.ParsePosition (current index).
    ParsePosition(i32),
    /// java.util.ArrayDeque (a FIFO list for our purposes).
    ArrayDeque(Vec<JValue>),
    ArrayStream(Option<JValue>),
    BlockingQueue {
        items: std::collections::VecDeque<JValue>,
        capacity: usize,
    },
    ThreadPool {
        shutdown: bool,
        core: usize,
        maximum: usize,
        workers: usize,
        keep_alive_ns: i64,
        queue: JValue,
        factory: JValue,
        rejection: JValue,
    },
    ExecutorWorker {
        pool: JValue,
        first: JValue,
    },
    CompletionService {
        executor: JValue,
        queue: JValue,
    },
    ExecutorFuture {
        state: ExecutorTask,
        completion: JValue,
    },
    GuestPool(u32),
    GuestListener {
        timeout: u32,
        reuse_address: bool,
        port: u16,
        pending: std::collections::VecDeque<JValue>,
        capacity: usize,
        closed: bool,
    },
    GuestSocket {
        connect_timeout: u32,
        keep_alive: bool,
        reuse_address: bool,
        origin: Option<String>,
        timeout: u32,
        tcp_no_delay: bool,
        port: u16,
        input: JValue,
        output: JValue,
        closed: bool,
    },
    StreamDelegate(JValue),
    PriorityQueue {
        comparator: JValue,
        items: Vec<JValue>,
    },
    /// java.util.concurrent.locks.ReentrantLock.
    ReentrantLock {
        locked: bool,
    },
    /// okhttp3.OkHttpClient$Builder: accumulated interceptor lists.
    OkHttpBuilder(OkHttpConfig),
    /// okhttp3.HttpUrl / HttpUrl$Builder: URL being built.
    HttpUrl(String),
    /// java.net URLConnection state. Network I/O always uses the injected host callback.
    UrlConnection {
        url: String,
        method: &'static str,
        headers: Vec<(String, String)>,
        connect_timeout: i32,
        read_timeout: i32,
        proxy: Option<std::num::NonZeroU32>,
        follow_redirects: bool,
        use_caches: bool,
        do_output: bool,
        output: Option<std::num::NonZeroU32>,
        committed: bool,
        response: Option<std::rc::Rc<crate::vm::native::http::ConnectionResponse>>,
    },
    /// okhttp3.FormBody / FormBody$Builder: name/value pairs.
    FormBody(Vec<(String, String)>),
    MultipartBuilder {
        boundary: String,
        media_type: String,
        bytes: Vec<u8>,
    },
    /// okhttp3.Request produced by the RequestsKt helpers or Request$Builder.
    Request {
        url: String,
        method: String,
        headers: Vec<(String, String)>,
        body: Option<JValue>,
    },
    /// okhttp3.Request$Builder under construction.
    RequestBuilder {
        url: String,
        method: String,
        headers: Vec<(String, String)>,
        body: Option<JValue>,
    },
    /// okhttp3.Headers / Headers$Builder: name/value pairs.
    Headers(Vec<(String, String)>),
    /// okhttp3.Response produced by the host HTTP bridge. `body` is the raw
    /// payload (lossy UTF-8 for text responses); `None` means an empty body.
    /// `prior` is the response before a redirect (Null when there is none).
    Response {
        code: i32,
        message: String,
        headers: Vec<(String, String)>,
        body: Option<ResponseContent>,
        request: JValue,
        prior: JValue,
    },
    /// okhttp3.CacheControl: parsed `Cache-Control` request header.
    CacheControl {
        max_age: i64,
        no_cache: bool,
        no_store: bool,
        max_stale: i64,
    },
    /// okhttp3.CacheControl$Builder (chained `maxAge(...)` before `build()`).
    CacheControlBuilder {
        max_age: i64,
        no_cache: bool,
        no_store: bool,
        max_stale: i64,
    },
    /// okhttp cache lifecycle state (disk cache itself is intentionally host-owned).
    Cache {
        closed: bool,
    },
    /// Android application callbacks registered during this guest invocation.
    ApplicationCallbacks {
        activity: Vec<JValue>,
        components: Vec<JValue>,
    },
    /// One guest's explicit Java HTTP cookie store and acceptance policy.
    CookieManager {
        store: JValue,
        policy: JValue,
    },
    CookieStore(Vec<JValue>),
    CookiePolicy(bool),
    /// Only guest references and an opaque connection ID enter the helper.
    HostWebSocket {
        request: JValue,
        listener: JValue,
        id: Option<String>,
        running: bool,
        finished: bool,
    },
    /// okhttp dispatcher configuration for synchronous host execution.
    Dispatcher {
        executor: JValue,
        max_requests: i32,
        max_requests_per_host: i32,
    },
    /// kotlin.Result failure marker: holds the wrapped throwable.
    ResultFailure(JValue),
    BoxedResult(JValue),
    /// State shared by guest coroutine jobs and explicit futures.
    Deferred {
        value: JValue,
        error: JValue,
        completed: bool,
        completion_handles: Vec<JValue>,
        lazy: Option<Box<LazyGuestJob>>,
    },
    CoroutineCompletionHandle(Option<JValue>),
    ComparatorSelectors(JValue),
    /// RxJava 1 Observable/BlockingObservable. Execution is synchronous, but
    /// callable sources and operators remain lazy until the stream is consumed.
    RxObservable {
        values: Vec<JValue>,
        error: JValue,
        callable: JValue,
        operators: Vec<RxOperator>,
    },
    /// java.net.URI (raw string form, parsed on demand).
    URI(String),
    /// okhttp3.Timeout: configurable timeout values on a call.
    Timeout {
        millis: i64,
    },
    /// okhttp3.Cookie. Cookie persistence remains host-owned.
    Cookie {
        name: String,
        value: String,
        expires_at: i64,
        scope: Option<Box<CookieScope>>,
    },
    /// kotlin.time.Duration value-class payload (nanoseconds).
    Duration(i64),
    /// kotlin.time.TimeSource.Monotonic reading in milliseconds from the VM's clock origin.
    MonotonicTimeMark(i64),
    /// org.jsoup parsed document. Payloads mirror the jsoup-compatible layer
    /// in rakuyomi's `html_element.rs`: `dom_query` documents with stable
    /// per-document node ids (a node id is only meaningful inside its own
    /// document tree).
    #[cfg(feature = "jsoup")]
    JsoupDoc(JsoupDocRef),
    /// org.jsoup single element: (document, node id).
    #[cfg(feature = "jsoup")]
    JsoupElement {
        doc: JsoupDocRef,
        id: dom_query::NodeId,
    },
    /// org.jsoup Elements: (document, node ids).
    #[cfg(feature = "jsoup")]
    JsoupElements {
        doc: JsoupDocRef,
        ids: Vec<dom_query::NodeId>,
    },
    /// kotlin Lazy wrapper holding the initializer function (Function0).
    Lazy(JValue),
    ThreadLocal(Option<JValue>),
    /// kotlin Pair (two elements).
    Pair(JValue, JValue),
    /// kotlin Triple (three elements).
    Triple(JValue, JValue, JValue),
    /// kotlin.ranges.IntRange (current, last) — the cursor doubles as iterator
    /// position for IntIterator subclasses.
    IntRange(i32, i32),
    /// kotlin.ranges.IntProgression (first, last, step).
    IntProgression(i32, i32, i32),
    IntProgressionIterator {
        next: i32,
        last: i32,
        step: i32,
        has_next: bool,
    },
    /// kotlin.ranges.CharRange (first, last), chars as u16 code units.
    CharRange(i32, i32),
    /// kotlin.ranges.LongRange (first, last).
    LongRange(i64, i64),
    /// kotlin.text.HexFormat (and its Builder — the builder mutates the
    /// same state until `build()` snapshots it).
    HexFormat(HexFormatState),
    /// kotlin.text.HexFormat$BytesHexFormat$Builder — holds a reference to
    /// the outer Builder/HexFormat so its setters mutate the shared state.
    HexFormatBytesBuilder(JValue),
    /// Array descriptor stored on a Class instance of an array type.
    ArrayDesc(ArrayData),
    /// kotlinx.serialization JsonElement tree node (JsonObject/JsonArray/
    /// JsonPrimitive/JsonNull objects).
    Json(JsonVal),
    /// kotlinx.serialization decoder state over a JsonElement node.
    JsonDecoder {
        element: JValue,
        members: Option<Vec<(String, JValue)>>,
        index: i32,
        /// SerializersModule attached to the Json that started the decode,
        /// used by `PolymorphicSerializer.deserialize`.
        module: Option<JValue>,
    },
    /// kotlin.Lazy (SynchronizedLazyImpl): memoized Function0.
    KotlinLazy {
        f: JValue,
        value: Option<JValue>,
        /// Coroutines currently inside the initializer. Android blocks other
        /// threads and fails on same-thread recursion; a cooperative VM parks
        /// the evaluating thread, so distinct coroutines must be allowed to
        /// evaluate the same lazy concurrently.
        evaluating: Vec<Option<usize>>,
    },
    /// kotlinx.serialization PolymorphicSerializer (base class KClass).
    Polymorphic {
        base: JValue,
    },
    /// kotlinx.serialization SerializersModule: polymorphic base -> (subclass
    /// KClass, serializer, defaultDeserializer lambda) registrations.
    SerializersModule {
        polys: Vec<PolymorphicRegistration>,
    },
    /// kotlinx.serialization Json instance carrying a SerializersModule.
    JsonWithModule {
        module: JValue,
        lenient: bool,
        trailing_comma: bool,
    },
    /// kotlinx.serialization encoder state for one JSON value. Structured
    /// serializers append descriptor-named members before `endStructure`.
    JsonEncoder {
        value: Option<JsonVal>,
        elements: Vec<(String, JsonVal)>,
    },
    /// kotlinx.serialization.protobuf decoder over parsed wire fields.
    ProtoDecoder {
        fields: std::vec::IntoIter<(u32, WireValue)>,
        /// The matched tag awaiting an element decode call.
        pending: Option<(u32, WireValue)>,
    },
    /// kotlinx.serialization PluginGeneratedSerialDescriptor.
    SerialDescriptor {
        name: String,
        elements: Vec<String>,
        /// Per-element annotation objects (pushed via `pushAnnotation` right
        /// after `addElement`), used by the protobuf decoder to map wire
        /// field numbers (@ProtoNumber) back to descriptor indexes.
        element_annotations: Vec<Vec<JValue>>,
    },
    /// kotlinx.serialization JsonElement serializer marker.
    JsonElementSerializer,
    /// kotlinx.serialization EnumSerializer (constants in order + serial
    /// names).
    EnumSerializer {
        values: Vec<JValue>,
        names: Vec<String>,
    },
    /// kotlinx.serialization ArrayListSerializer(elementSerializer).
    ArrayListSerializer {
        child: JValue,
    },
    /// kotlinx.serialization LinkedHashMapSerializer(keySerializer, valueSerializer).
    LinkedHashMapSerializer {
        key: JValue,
        value: JValue,
    },
    /// StringSerializer / IntSerializer / LongSerializer singleton marker.
    PrimitiveSerializer(PrimitiveSerializerKind),
}
