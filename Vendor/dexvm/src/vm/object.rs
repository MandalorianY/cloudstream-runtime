//! Heap objects: the object arena, native-backed objects, and arrays.

use crate::vm::value::JValue;

/// One polymorphic serializer registration and its optional default handler.
pub type PolymorphicRegistration = (JValue, Vec<(JValue, JValue)>, Option<JValue>);

#[derive(Debug, Clone)]
pub enum EcSignatureKey {
    Private(Box<p256::SecretKey>),
    Public(Box<p256::PublicKey>),
}

/// Deferred RxJava 1 operations. Keeping callbacks in the heap payload lets
/// `fromCallable` and its operator chain run when the stream is consumed.
#[derive(Debug, Clone)]
pub enum RxOperator {
    Map(JValue),
    FlatMap(JValue),
    DoOnNext(JValue),
    ToList,
    OnErrorReturn(JValue),
    OnErrorResumeNext(JValue),
    DoOnTerminate(JValue),
}

#[derive(Clone, Debug)]
pub struct LazyGuestJob {
    pub scope: JValue,
    pub block: JValue,
}

pub(crate) trait ArrayElement: Copy {
    fn slice(array: &ArrayData) -> Option<&[Self]>;
}

// Keep allocation, accounting and register conversions in lockstep. Object
// arrays use the actual component class on the guest object, not this tag.
macro_rules! array_storage {
    ($($kind:ident($ty:ty), $desc:literal, $reg:ident, $decode:expr;)+) => {
        #[derive(Debug, Clone)]
        pub enum ArrayData {
            $($kind(Vec<$ty>),)+
            Obj(Vec<JValue>),
        }

        $(impl ArrayElement for $ty {
            fn slice(array: &ArrayData) -> Option<&[Self]> {
                match array { ArrayData::$kind(v) => Some(v), _ => None }
            }
        })+

        impl ArrayData {
            pub fn new(elem_desc: &str, len: usize) -> Self {
                match elem_desc {
                    $($desc => Self::$kind(vec![<$ty>::default(); len]),)+
                    _ => Self::Obj(vec![JValue::Null; len]),
                }
            }

            pub fn elem_desc(&self) -> &'static str {
                match self { $(Self::$kind(_) => $desc,)+ Self::Obj(_) => "Ljava/lang/Object;" }
            }

            pub fn len(&self) -> usize {
                match self { $(Self::$kind(v) => v.len(),)+ Self::Obj(v) => v.len() }
            }

            fn storage_bytes(&self) -> usize {
                self.len().saturating_mul(match self {
                    $(Self::$kind(_) => std::mem::size_of::<$ty>(),)+
                    Self::Obj(_) => std::mem::size_of::<JValue>(),
                })
            }

            pub fn get(&self, i: usize) -> JValue {
                match self {
                    $(Self::$kind(v) => JValue::$reg(v[i].into()),)+
                    Self::Obj(v) => v[i],
                }
            }

            pub fn set(&mut self, i: usize, value: JValue) {
                match self {
                    $(Self::$kind(v) => v[i] = ($decode)(value),)+
                    Self::Obj(v) => v[i] = value,
                }
            }

            pub(crate) fn fill(&mut self, range: std::ops::Range<usize>, value: JValue) {
                if range.is_empty() { return; }
                match self {
                    $(Self::$kind(v) => v[range].fill(($decode)(value)),)+
                    Self::Obj(v) => v[range].fill(value),
                }
            }
        }
    };
}

array_storage! {
    Byte(i8), "B", Int, |v: JValue| v.as_int() as i8;
    Char(u16), "C", Int, |v: JValue| v.as_int() as u16;
    Short(i16), "S", Int, |v: JValue| v.as_int() as i16;
    Int(i32), "I", Int, |v: JValue| v.as_int();
    Long(i64), "J", Long, |v: JValue| v.as_long();
    Bool(bool), "Z", Int, |v: JValue| v.truthy();
    Float(f32), "F", Float, |v| match v {
        JValue::Float(f) => f,
        JValue::Int(i) => i as f32,
        _ => panic!("float array store of {v:?}"),
    };
    Double(f64), "D", Double, |v| match v {
        JValue::Double(f) => f,
        JValue::Float(f) => f64::from(f),
        JValue::Long(l) => l as f64,
        JValue::Int(i) => f64::from(i),
        _ => panic!("double array store of {v:?}"),
    };
}

impl ArrayData {
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(crate) fn snapshot(&self) -> Vec<JValue> {
        (0..self.len()).map(|i| self.get(i)).collect()
    }
}

#[cfg(feature = "jsoup")]
pub use super::jsoup_document::JsoupDocRef;

/// A parsed JSON value tree (kotlinx.serialization JsonElement model).
#[derive(Debug, Clone, PartialEq)]
pub enum JsonVal {
    Object(Vec<(String, JsonVal)>),
    Array(Vec<JsonVal>),
    Str(String),
    Int(i64),
    Double(f64),
    Bool(bool),
    Null,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PreferenceValue {
    Bool(bool),
    String(String),
    Int(i32),
    Long(i64),
    Float(f32),
}

#[derive(Debug, Clone)]
pub enum PreferenceEdit {
    Put(String, PreferenceValue),
    Remove(String),
}

/// Primitive serializers used by compiler-generated kotlinx.serialization
/// bytecode.  The serializer implementations themselves are host-backed; the
/// generated model serializers remain ordinary DEX bytecode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrimitiveSerializerKind {
    Boolean,
    String,
    Int,
    Long,
    Float,
    Double,
}

/// protobuf wire-format value (kotlinx-serialization-protobuf shim).
#[derive(Debug, Clone)]
pub enum WireValue {
    Varint(i64),
    Fixed64(u64),
    Bytes(Vec<u8>),
    Fixed32(u32),
}

#[derive(Clone)]
pub struct ResponseContent(std::rc::Rc<ResponseContentData>);

struct ResponseContentData {
    prefix: std::cell::RefCell<Option<std::rc::Rc<Vec<u8>>>>,
    // Response and ResponseBody aliases share the same one-shot payload.
    bytes: std::cell::RefCell<Option<std::rc::Rc<Vec<u8>>>>,
    length: usize,
    media_type: Option<String>,
}

impl ResponseContent {
    pub fn interrupted(prefix: Vec<u8>, media_type: Option<String>) -> Self {
        Self(std::rc::Rc::new(ResponseContentData {
            prefix: std::cell::RefCell::new(Some(prefix.into())),
            bytes: Default::default(),
            length: usize::MAX,
            media_type,
        }))
    }

    pub fn take_prefix(&self) -> Option<std::rc::Rc<Vec<u8>>> {
        self.0.prefix.take()
    }

    pub fn new(bytes: std::rc::Rc<Vec<u8>>, media_type: Option<String>) -> Self {
        let length = bytes.len();
        Self(std::rc::Rc::new(ResponseContentData {
            prefix: Default::default(),
            bytes: std::cell::RefCell::new(Some(bytes)),
            length,
            media_type,
        }))
    }

    pub fn bytes(&self) -> Option<std::rc::Rc<Vec<u8>>> {
        self.0.bytes.borrow().clone()
    }

    pub fn take_bytes(&self) -> Option<std::rc::Rc<Vec<u8>>> {
        self.0.prefix.take();
        self.0.bytes.take()
    }

    pub fn content_length(&self) -> usize {
        self.0.length
    }

    pub fn media_type(&self) -> Option<&str> {
        self.0.media_type.as_deref()
    }
}

impl From<Vec<u8>> for ResponseContent {
    fn from(bytes: Vec<u8>) -> Self {
        Self::new(bytes.into(), None)
    }
}

impl Default for ResponseContent {
    fn default() -> Self {
        Self::from(Vec::new())
    }
}

#[derive(Clone)]
pub struct CookieScope {
    pub declared_domain: Option<String>,
    pub host: String,
    pub path: String,
    pub secure: bool,
}

/// A fixed-size incremental MAC; guest input is never accumulated in the heap.
#[derive(Clone)]
pub enum MacState {
    Sha1(hmac::Hmac<sha1::Sha1>),
    Sha256(hmac::Hmac<sha2::Sha256>),
    Sha512(hmac::Hmac<sha2::Sha512>),
    Md5(hmac::Hmac<md5::Md5>),
}

/// Native (Rust-backed) objects. Objects of shim classes carry one of these
/// instead of interpreted fields.
#[derive(Clone)]
pub enum WriterDestination {
    Stream {
        output: JValue,
        charset: String,
        bom: bool,
        auto_flush: bool,
    },
    Memory,
    File(String),
    Delegate(JValue),
}

#[derive(Debug, Clone)]
pub struct OkHttpConfig {
    pub interceptors: Vec<JValue>,
    pub network_interceptors: Vec<JValue>,
    pub proxy: Option<std::num::NonZeroU32>,
    pub follow_redirects: bool,
    pub connection_pool: Option<std::num::NonZeroU32>,
    pub dispatcher: JValue,
    pub dns: JValue,
}

impl Default for OkHttpConfig {
    fn default() -> Self {
        Self {
            interceptors: Vec::new(),
            network_interceptors: Vec::new(),
            proxy: None,
            follow_redirects: true,
            connection_pool: None,
            dispatcher: JValue::Null,
            dns: JValue::Null,
        }
    }
}

#[derive(Clone)]
pub struct AndroidDialogState {
    pub sheet_behavior: JValue,
    pub window: JValue,
    pub outside_cancel: bool,
    pub context: JValue,
    pub title: JValue,
    pub content: JValue,
    pub cancel: JValue,
    pub dismiss: JValue,
    pub on_show: JValue,
    pub key_listener: JValue,
    pub negative_button: JValue,
    pub browser: JValue,
    pub showing: bool,
    pub cancelable: bool,
}

// Storage, defaults and GC edges come from the same component schema.
// Scalar registers contain unboxed values only.
macro_rules! view_state {
    (refs [$($reference:ident),*]; arrays [$($array:ident: $n:literal),*];
     $($field:ident: $ty:ty = $default:expr;)+) => {
        #[derive(Clone)]
        pub struct ViewProperties {
            $(pub $reference: JValue,)*
            $(pub $array: [JValue; $n],)*
            $(pub $field: $ty,)+
        }
        impl Default for ViewProperties {
            fn default() -> Self {
                Self {
                    $($reference: JValue::Null,)*
                    $($array: [JValue::Null; $n],)*
                    $($field: $default,)+
                }
            }
        }
        impl ViewProperties {
            fn collect_refs(&self, out: &mut Vec<u32>) {
                $(push_all(&self.$array, out);)*
                push_all(&[$(self.$reference),*], out);
            }
        }
    };
}

view_state! {
    refs [transformation, insets, typeface, handler, observer, layout, tag, background, touch_listener];
    arrays [progress_tints: 2];
    alpha: f32 = 1.0;
    enabled: bool = true;
    focusable: bool = false;
    touch_focusable: bool = false;
    layout_direction: u8 = 2;
    system_ui: i32 = 0;
    visibility: i32 = 0;
    minimum: [i32; 2] = [0; 2];
    background_resource: i32 = 0;
    indeterminate: bool = false;
    elevation: JValue = JValue::Float(0.0);
    translation_x: JValue = JValue::Float(0.0);
    max_lines: JValue = JValue::Int(i32::MAX);
    clickable: JValue = JValue::Int(0);
    clip_to_outline: JValue = JValue::Int(0);
    all_caps: JValue = JValue::Int(0);
    weight_sum: JValue = JValue::Float(-1.0);
    line_spacing: [JValue; 2] = [JValue::Float(0.0), JValue::Float(1.0)];
}

#[derive(Clone)]
pub struct BrowserViewState {
    pub settings_metadata: JValue,
    pub properties: ViewProperties,
    pub translation: [f32; 2],
    pub interaction: [bool; 5],
    pub session: String,
    pub dialog: JValue,
    pub context: JValue,
    pub parent: JValue,
    pub settings: JValue,
    pub client: JValue,
    pub intercepts_requests: bool,
    pub interfaces: Vec<(String, JValue)>,
}

// A preference may own listeners and dialog metadata independently of its
// persisted value. Generate the GC edges from the same field list as storage.
macro_rules! preference_options {
    ($($field:ident),+ $(,)?) => {
        #[derive(Clone, Default)]
        pub struct PreferenceOptions {
            pub entries: Vec<JValue>,
            pub entry_values: Vec<JValue>,
            $(pub $field: Option<JValue>,)+
        }
        impl PreferenceOptions {
            fn trace(&self, out: &mut Vec<u32>) {
                push_all(&self.entries, out);
                push_all(&self.entry_values, out);
                $(push(self.$field.as_ref(), out);)+
            }
        }
    };
}

preference_options! {
    change_listener, click_listener, bind_listener, dialog_title, dialog_message,
    summary_on, summary_off, text,
}

/// Cipher mode mirrors JCE: 1 = ENCRYPT, 2 = DECRYPT, 0 = unset.
#[derive(Clone)]
pub struct CipherState {
    #[cfg(vm_crypto)]
    pub(crate) platform: Option<super::apple_cipher::Cryptor>,
    pub pending: Vec<u8>,
    pub feedback: Vec<u8>,
    pub transformation: String,
    pub mode: u8,
    pub key: Vec<u8>,
    pub iv: Vec<u8>,
    pub tag_bits: usize,
    pub aad: Vec<u8>,
}

#[derive(Clone)]
pub enum GraphicsShader {
    Gradient {
        start: [f32; 2],
        end: [f32; 2],
        radial: bool,
        mode: i32,
        stops: Vec<(f32, u32)>,
    },
    Image {
        bitmap: u32,
        modes: [i32; 2],
    },
}

#[derive(Clone)]
#[cfg(feature = "java")]
pub enum TrustStoreIntent {
    System,
    CertificateFingerprints(Vec<[u8; 32]>),
}

#[cfg(feature = "java")]
pub(crate) type CertificateEntry = (String, Box<[u8]>);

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
    SharedFlow(Box<super::native::kotlinx::shared_flow::Buffer>),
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
        cursor: Option<Box<super::native::android::json_reader::Cursor>>,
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
    /// Ephemeral certificate-only KeyStore; None means it has not been loaded.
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
    ZipEntryName(String),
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
    /// Guest path commands (opcode and up to four coordinates).
    GraphicsPath(Vec<[f32; 5]>),
    /// android.graphics.Canvas: destination bitmap (arena id).
    Canvas {
        bitmap: u32,
        transform: [f32; 6],
        stack: Vec<[f32; 6]>,
    },
    /// android.graphics.Paint drawing state.
    Paint {
        color: i32,
        text_size: f32,
        stroke_width: f32,
        style: i32,
    },
    /// android.graphics.Rect (integer bounds).
    Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    },
    /// android.graphics.RectF (float bounds).
    RectF {
        left: f32,
        top: f32,
        right: f32,
        bottom: f32,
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
    Rhino(super::native::rhino::RhinoValue),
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
    ExecutorFuture {
        callable: JValue,
        outcome: Option<Result<JValue, u32>>,
    },
    GuestListener {
        port: u16,
        pending: std::collections::VecDeque<JValue>,
        capacity: usize,
        closed: bool,
    },
    GuestSocket {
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
    ActivityCallbacks(Vec<JValue>),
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

/// app.cash.quickjs.QuickJs host state: one rquickjs runtime/context plus the
/// compiled-script token registry (`compile` returns the token; `execute`
/// replays the stored source since QuickJS bytecode export is not exposed).
#[cfg(feature = "quickjs")]
pub struct QuickJsHost {
    pub heap_limit: usize,
    pub rt: std::rc::Rc<rquickjs::Runtime>,
    pub ctx: std::rc::Rc<rquickjs::Context>,
    pub next: std::cell::RefCell<u64>,
    pub scripts: std::cell::RefCell<std::collections::HashMap<Vec<u8>, (String, String)>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ClassOrPrim {
    Class(u32),
    /// Primitive descriptor for `Integer.TYPE`-style class constants.
    Primitive(u8),
}

#[derive(Debug, Clone)]
pub enum IterKind {
    List {
        list: u32,
        idx: usize,
    },
    MapEntries {
        map: u32,
        idx: usize,
    },
    MapKeys {
        map: u32,
        idx: usize,
    },
    MapValues {
        map: u32,
        idx: usize,
    },
    Set {
        set: u32,
        idx: usize,
    },
    #[cfg(feature = "jsoup")]
    Jsoup {
        doc: JsoupDocRef,
        ids: Vec<dom_query::NodeId>,
        idx: usize,
    },
}

#[derive(Debug, Clone)]
pub struct MatcherState {
    pub pattern: std::rc::Rc<fancy_regex::Regex>,
    pub text: std::rc::Rc<String>,
    pub pos: usize,
    /// (start, end) of the most recent find()/matches().
    pub last: Option<(usize, usize)>,
    /// Capture groups of the most recent find()/matches(): index 0 is the
    /// whole match, then one entry per capturing group (None = unmatched).
    /// Empty when the state was built without group information.
    pub groups: Vec<Option<(usize, usize)>>,
}

/// kotlin.text.HexFormat configuration. The `BytesHexFormat$Builder` shares
/// the same state struct; the prefix/separator live in the byte sub-format.
#[derive(Clone)]
pub struct HexFormatState {
    pub uppercase: bool,
    pub byte_prefix: String,
    pub byte_separator: String,
}

/// A heap object. `class` is a class id; `fields` holds interpreted fields by
/// resolved offset; `native` carries the Rust-side payload for shim classes.
#[derive(Clone)]
pub struct JObject {
    pub class: u32,
    pub fields: Vec<JValue>,
    pub native: Option<Native>,
}

impl std::fmt::Debug for JObject {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JObject")
            .field("class", &self.class)
            .field("fields", &self.fields)
            .field("native", &self.native.as_ref().map(std::mem::discriminant))
            .finish()
    }
}

fn push_all(values: &[JValue], out: &mut Vec<u32>) {
    for value in values {
        if let JValue::Obj(id) = value {
            out.push(*id);
        }
    }
}

fn push(value: Option<&JValue>, out: &mut Vec<u32>) {
    if let Some(JValue::Obj(id)) = value {
        out.push(*id);
    }
}

impl JObject {
    /// Appends every object id referenced from this object (fields plus any
    /// JValue held inside a native payload) to `out`. Used by the mark phase
    /// of [`Arena::gc`].
    pub(crate) fn collect_refs(&self, out: &mut Vec<u32>) {
        push_all(&self.fields, out);
        if let Some(n) = &self.native {
            n.collect_refs(out);
        }
    }
}

impl Native {
    pub(crate) fn pending_job(lazy: Option<Box<LazyGuestJob>>) -> Self {
        Self::Deferred {
            value: JValue::Null,
            error: JValue::Null,
            completed: false,
            completion_handles: Vec::new(),
            lazy,
        }
    }

    pub(crate) fn completed_job(value: JValue, error: JValue) -> Self {
        Self::Deferred {
            value,
            error,
            completed: true,
            completion_handles: Vec::new(),
            lazy: None,
        }
    }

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
            Native::List(v)
            | Native::Set(v)
            | Native::ArrayDeque(v)
            | Native::CookieStore(v)
            | Native::ActivityCallbacks(v) => push_all(v, out),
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
            Native::ExecutorFuture { callable, outcome } => {
                push(Some(callable), out);
                match outcome {
                    Some(Ok(value)) => push(Some(value), out),
                    Some(Err(exception)) => out.push(*exception),
                    None => {}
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
                for value in [
                    dialog.sheet_behavior,
                    dialog.window,
                    dialog.context,
                    dialog.title,
                    dialog.content,
                    dialog.cancel,
                    dialog.dismiss,
                    dialog.on_show,
                    dialog.key_listener,
                    dialog.negative_button,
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
            Native::Lazy(v) => push(Some(v), out),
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
                push(Some(&config.dns), out);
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
            Native::CertificateKeyStore(_) | Native::TrustManagerFactory(_) => {}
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
            Native::AndroidWindow { decor, attributes, .. } => {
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
            Native::Canvas { bitmap, .. } => out.push(*bitmap),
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
            | Native::ZipEntryName(_)
            | Native::BigInt(_)
            | Native::EcPrivate(_)
            | Native::RsaPublic(_)
            | Native::RsaFactory
            | Native::EcPublic(_)
            | Native::EcSignature(_)
            | Native::BigDecimal { .. }
            | Native::ByteBuffer { .. }
            | Native::PrintStream
            | Native::Random(_)
            | Native::Date(_)
            | Native::Calendar { .. }
            | Native::Opaque
            | Native::SharedPreferences(_)
            | Native::SharedPreferencesEditor { .. }
            | Native::Bitmap { .. }
            | Native::Paint { .. }
            | Native::Rect { .. }
            | Native::RectF { .. }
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

/// Host-selected allocation bounds. These charge guest data, not total process RSS.
#[derive(Clone, Copy, Debug)]
pub struct HeapLimits {
    pub bytes: usize,
    pub objects: usize,
}

impl Default for HeapLimits {
    fn default() -> Self {
        Self {
            bytes: 128 * 1024 * 1024,
            objects: 200_000,
        }
    }
}

/// Fixed-size chunks keep stable integer handles without copying a live heap
/// into a second, larger allocation as a long catalog grows.
#[derive(Debug, Default)]
pub struct ObjectSlots {
    chunks: Vec<Vec<JObject>>,
    len: usize,
}

impl ObjectSlots {
    const CHUNK: usize = (16 * 1024) / std::mem::size_of::<JObject>();
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    fn push(&mut self, object: JObject) {
        if self.len % Self::CHUNK == 0 {
            self.chunks.push(Vec::with_capacity(Self::CHUNK));
        }
        self.chunks[self.len / Self::CHUNK].push(object);
        self.len += 1;
    }
    pub fn get(&self, index: usize) -> Option<&JObject> {
        self.chunks
            .get(index / Self::CHUNK)?
            .get(index % Self::CHUNK)
    }
    pub fn get_mut(&mut self, index: usize) -> Option<&mut JObject> {
        self.chunks
            .get_mut(index / Self::CHUNK)?
            .get_mut(index % Self::CHUNK)
    }
    pub fn iter(&self) -> impl Iterator<Item = &JObject> {
        self.chunks.iter().flatten()
    }
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut JObject> {
        self.chunks.iter_mut().flatten()
    }
    pub(super) fn pair_mut(&mut self, lo: usize, hi: usize) -> (&mut JObject, &mut JObject) {
        debug_assert!(lo < hi);
        let (a, b) = (lo / Self::CHUNK, hi / Self::CHUNK);
        if a == b {
            let (left, right) = self.chunks[a].split_at_mut(hi % Self::CHUNK);
            (&mut left[lo % Self::CHUNK], &mut right[0])
        } else {
            let (left, right) = self.chunks.split_at_mut(b);
            (
                &mut left[a][lo % Self::CHUNK],
                &mut right[0][hi % Self::CHUNK],
            )
        }
    }
}
impl std::ops::Index<usize> for ObjectSlots {
    type Output = JObject;
    fn index(&self, index: usize) -> &JObject {
        self.get(index).expect("object slot")
    }
}
impl std::ops::IndexMut<usize> for ObjectSlots {
    fn index_mut(&mut self, index: usize) -> &mut JObject {
        self.get_mut(index).expect("object slot")
    }
}

/// Simple growing arena with mark-sweep reclamation between top-level calls.
/// Object ids are stable `u32` handles; the garbage collector never moves
/// objects, so handles never dangle — dead objects are handed to a free list
/// and reused by later allocations.
#[derive(Debug, Default)]
pub struct Arena {
    pub objects: ObjectSlots,
    free: Vec<u32>,
    allocated: Vec<SlotAllocation>,
    pub(super) generation: usize,
    pub(super) native_roots: Vec<u32>,
    pub(super) root_allocations: bool,
    pub enforce_limits: bool,
    pub limits: HeapLimits,
    charged_bytes: usize,
    #[cfg(feature = "quickjs")]
    native_heap: Option<std::rc::Rc<NativeHeapBudget>>,
}

/// Native engines can allocate during guest callbacks, while the arena is borrowed.
/// Keep a shared live-byte ledger that their allocators can consult without reentering it.
#[cfg(feature = "quickjs")]
#[derive(Debug, Default)]
pub(crate) struct NativeHeapBudget {
    live: std::cell::Cell<usize>,
    allowance: std::cell::Cell<usize>,
}

#[cfg(feature = "quickjs")]
impl NativeHeapBudget {
    pub(crate) fn permits_growth(&self, bytes: usize) -> bool {
        bytes <= self.allowance.get().saturating_sub(self.live.get())
    }

    pub(crate) fn resize(&self, previous: usize, current: usize) {
        self.live.set(
            self.live
                .get()
                .saturating_sub(previous)
                .saturating_add(current),
        );
    }
}

#[derive(Debug, Default)]
struct SlotAllocation {
    generation: usize,
    bytes: usize,
}

impl Arena {
    const OBJECT_BYTES: usize = 256;

    #[cfg(feature = "quickjs")]
    pub(crate) fn can_reserve_native_object(&self, bytes: usize) -> bool {
        !self.enforce_limits
            || (self.live_count() < self.limits.objects
                && bytes.saturating_add(Self::OBJECT_BYTES) <= self.remaining_charged_bytes())
    }

    pub(super) fn release_trailing_chunks(&mut self, reclaimed: usize) {
        if reclaimed < ObjectSlots::CHUNK {
            return;
        }
        let live_end = self
            .allocated
            .iter()
            .rposition(|slot| slot.generation != 0)
            .map_or(0, |index| index + 1);
        // Keep one spare chunk for the next burst, without moving live handles.
        let chunks = live_end.div_ceil(ObjectSlots::CHUNK) + 1;
        if chunks < self.objects.chunks.len() {
            let len = chunks * ObjectSlots::CHUNK;
            self.objects.chunks.truncate(chunks);
            self.objects.len = len;
            self.allocated.truncate(len);
            self.free.retain(|&id| (id as usize) < len);
        }
    }

    #[cfg(any(feature = "android", feature = "quickjs"))]
    pub(crate) fn remaining_charged_bytes(&self) -> usize {
        self.limits.bytes.saturating_sub(self.total_charged_bytes())
    }

    fn total_charged_bytes(&self) -> usize {
        #[cfg(feature = "quickjs")]
        if let Some(budget) = &self.native_heap {
            return self.charged_bytes.saturating_add(budget.live.get());
        }
        self.charged_bytes
    }

    #[cfg(feature = "quickjs")]
    pub(crate) fn native_heap_budget(&mut self) -> std::rc::Rc<NativeHeapBudget> {
        let budget = self
            .native_heap
            .get_or_insert_with(Default::default)
            .clone();
        self.update_native_allowance();
        budget
    }

    fn update_native_allowance(&self) {
        #[cfg(feature = "quickjs")]
        if let Some(budget) = &self.native_heap {
            let allowance = if self.enforce_limits {
                self.limits.bytes.saturating_sub(self.charged_bytes)
            } else {
                usize::MAX
            };
            budget.allowance.set(allowance);
        }
    }

    /// Keep a native payload's current allocation on the slot that owns it.
    pub(crate) fn update_payload_size(&mut self, id: u32) {
        let Some(object) = self.get(id) else { return };
        let bytes = Self::object_bytes(object.fields.capacity(), object.native.as_ref());
        let slot = &mut self.allocated[id as usize];
        self.charged_bytes = self
            .charged_bytes
            .saturating_sub(slot.bytes)
            .saturating_add(bytes);
        slot.bytes = bytes;
        self.update_native_allowance();
        let charged = self.total_charged_bytes();
        if self.enforce_limits && charged > self.limits.bytes {
            std::panic::panic_any(HeapLimit);
        }
    }
    fn object_bytes(field_capacity: usize, native: Option<&Native>) -> usize {
        let payload = match native {
            Some(Native::Array(array)) => array.storage_bytes(),
            Some(Native::StyledText { text, spans }) => {
                text.capacity() + spans.capacity() * std::mem::size_of::<(JValue, i32, i32, i32)>()
            }
            Some(Native::Str(value) | Native::StringBuilder(value) | Native::Reader(value)) => {
                value.capacity()
            }
            Some(Native::List(values) | Native::Set(values)) => {
                values.capacity() * std::mem::size_of::<JValue>()
            }
            Some(Native::Map(values) | Native::WeakMap(values)) => {
                values.capacity() * std::mem::size_of::<(JValue, JValue)>()
            }
            Some(Native::SharedFlow(buffer)) => buffer.bytes(),
            Some(Native::CoroutineChannel { values, .. }) => {
                values.capacity() * std::mem::size_of::<JValue>()
            }
            Some(Native::RespBody(body)) => body
                .bytes()
                .or_else(|| body.0.prefix.borrow().clone())
                .map_or(0, |bytes| bytes.capacity()),
            Some(Native::InterruptedStream { bytes, .. }) => bytes.capacity(),
            Some(
                Native::ZipFile(bytes)
                | Native::OkioBuf { bytes, .. }
                | Native::ByteArrayInputStream { bytes, .. },
            ) => bytes.capacity(),
            Some(
                Native::ByteArrayOutputStream(bytes)
                | Native::LimitedOutputStream { bytes, .. }
                | Native::GzipOutputStream { bytes, .. }
                | Native::ByteBuffer { data: bytes, .. },
            ) => bytes.capacity(),
            Some(Native::OkioSink { bytes, .. }) => bytes.capacity(),
            Some(Native::MultipartBuilder {
                boundary,
                media_type,
                bytes,
            }) => boundary.capacity() + media_type.capacity() + bytes.capacity(),
            Some(Native::TextWriter { pending, .. }) => {
                pending.capacity() * std::mem::size_of::<u16>()
            }
            Some(
                Native::BigInt(value)
                | Native::BigDecimal {
                    unscaled: value, ..
                },
            ) => (value.bits() as usize).div_ceil(8),
            Some(Native::EcPrivate(_)) => std::mem::size_of::<p256::SecretKey>(),
            Some(Native::RsaPublic(data)) => data.capacity(),
            Some(Native::EcPublic(_)) => std::mem::size_of::<p256::PublicKey>(),
            Some(Native::EcSignature(_)) => {
                std::mem::size_of::<(sha2::Sha256, Option<EcSignatureKey>)>()
                    + std::mem::size_of::<p256::PublicKey>()
                        .max(std::mem::size_of::<p256::SecretKey>())
            }
            #[cfg(feature = "java")]
            Some(Native::CertificateKeyStore(Some(entries))) => {
                entries.capacity() * std::mem::size_of::<CertificateEntry>()
                    + entries
                        .iter()
                        .map(|(alias, der)| alias.capacity() + der.len())
                        .sum::<usize>()
            }
            #[cfg(feature = "java")]
            Some(Native::TrustManagerFactory(Some(TrustStoreIntent::CertificateFingerprints(
                ids,
            )))) => ids.capacity() * std::mem::size_of::<[u8; 32]>(),
            Some(Native::FileTreeIterator { pending, next, .. }) => {
                pending.capacity() * std::mem::size_of::<(std::path::PathBuf, usize)>()
                    + pending
                        .iter()
                        .map(|(path, _)| path.capacity())
                        .sum::<usize>()
                    + next.as_ref().map_or(0, String::capacity)
            }
            Some(Native::GraphicsShader(shader)) => {
                std::mem::size_of::<GraphicsShader>()
                    + match shader.as_ref() {
                        GraphicsShader::Gradient { stops, .. } => stops.capacity() * 8,
                        GraphicsShader::Image { .. } => 0,
                    }
            }
            Some(Native::GraphicsPath(commands)) => commands.capacity() * 20,
            Some(Native::Canvas { stack, .. }) => stack.capacity() * 24,
            Some(Native::Bitmap { pixels, .. }) => pixels.capacity() * 4,
            #[cfg(feature = "quickjs")]
            Some(Native::QuickJs(engine)) => {
                engine.heap_limit
                    + engine
                        .scripts
                        .borrow()
                        .values()
                        .map(|(source, name)| source.capacity() + name.capacity() + 8)
                        .sum::<usize>()
            }
            _ => 0,
        };
        Self::OBJECT_BYTES + field_capacity * std::mem::size_of::<JValue>() + payload
    }

    pub fn alloc(&mut self, class: u32, fields: Vec<JValue>, native: Option<Native>) -> u32 {
        let bytes = Self::object_bytes(fields.capacity(), native.as_ref());
        self.charged_bytes = self.charged_bytes.saturating_add(bytes);
        self.update_native_allowance();
        let charged = self.total_charged_bytes();
        // This API is infallible upstream. The production C boundary catches this
        // deliberate unwind and discards the entire VM, including pending writes.
        if self.enforce_limits
            && (charged > self.limits.bytes || self.live_count() >= self.limits.objects)
        {
            std::panic::panic_any(HeapLimit);
        }
        self.generation += 1;
        let allocation = SlotAllocation {
            generation: self.generation,
            bytes,
        };
        if let Some(f) = self.free.pop() {
            self.allocated[f as usize] = allocation;
            self.objects[f as usize] = JObject {
                class,
                fields,
                native,
            };
            if self.root_allocations {
                self.native_roots.push(f);
            }
            return f;
        }
        let id = self.objects.len() as u32;
        if self.root_allocations {
            self.native_roots.push(id);
        }
        self.allocated.push(allocation);
        self.objects.push(JObject {
            class,
            fields,
            native,
        });
        id
    }

    pub fn get(&self, id: u32) -> Option<&JObject> {
        self.objects
            .get(id as usize)
            .filter(|_| self.is_allocated(id))
    }

    pub fn get_mut(&mut self, id: u32) -> Option<&mut JObject> {
        if self.is_allocated(id) {
            self.objects.get_mut(id as usize)
        } else {
            None
        }
    }

    /// Returns a slot to the free list for reuse by a later [`Arena::alloc`].
    pub(crate) fn is_allocated(&self, id: u32) -> bool {
        self.allocated
            .get(id as usize)
            .is_some_and(|slot| slot.generation != 0)
    }

    pub(super) fn slot_generation(&self, id: u32) -> usize {
        self.allocated[id as usize].generation
    }
    pub(super) fn allocated_before(&self, generation: usize) -> impl Iterator<Item = u32> + '_ {
        self.allocated
            .iter()
            .enumerate()
            .filter_map(move |(id, slot)| {
                (slot.generation != 0 && slot.generation <= generation).then_some(id as u32)
            })
    }
    pub(crate) fn reclaim(&mut self, id: u32) -> bool {
        let Some(live) = self.allocated.get_mut(id as usize) else {
            return false;
        };
        if live.generation == 0 {
            return false;
        }
        // Credit both the original allocation and the payload's subsequent growth.
        self.charged_bytes = self.charged_bytes.saturating_sub(live.bytes);
        *live = SlotAllocation::default();
        // Drop guest data at collection time, rather than retaining it until reuse.
        self.objects[id as usize].fields = Vec::new();
        self.objects[id as usize].native = None;
        self.update_native_allowance();
        self.free.push(id);
        true
    }

    pub fn live_count(&self) -> usize {
        self.objects.len() - self.free.len()
    }
}

#[test]
#[cfg(target_pointer_width = "64")]
fn large_native_payloads_do_not_expand_every_guest_slot() {
    assert!(std::mem::size_of::<JObject>() <= 136);
}

#[test]
fn recycled_slots_release_only_their_own_budget() {
    let mut arena = Arena {
        enforce_limits: true,
        limits: HeapLimits {
            bytes: 640,
            objects: 4,
        },
        ..Arena::default()
    };
    let retained = arena.alloc(1, vec![], None);
    arena.get_mut(retained).unwrap().native = Some(Native::Str(String::with_capacity(64)));
    arena.update_payload_size(retained);
    for _ in 0..16 {
        let temporary = arena.alloc(1, vec![], Some(Native::StringBuilder(String::new())));
        arena.get_mut(temporary).unwrap().native =
            Some(Native::StringBuilder(String::with_capacity(64)));
        arena.update_payload_size(temporary);
        assert!(arena.reclaim(temporary));
        assert!(!arena.reclaim(temporary));
    }
    assert!(arena.get(retained).is_some());
    assert_eq!(arena.charged_bytes, 320);
    arena.get_mut(retained).unwrap().native = None;
    arena.update_payload_size(retained);
    assert_eq!(arena.charged_bytes, 256);
}

#[test]
fn releasing_empty_chunks_preserves_the_remaining_guest_handles() {
    let mut arena = Arena::default();
    let live = arena.alloc(1, vec![], None);
    for _ in 1..ObjectSlots::CHUNK * 4 {
        arena.alloc(2, vec![], None);
    }
    for id in 1..arena.objects.len() as u32 {
        assert!(arena.reclaim(id));
    }
    arena.release_trailing_chunks(ObjectSlots::CHUNK * 4 - 1);

    assert_eq!(arena.objects.len(), ObjectSlots::CHUNK * 2);
    assert_eq!(arena.live_count(), 1);
    assert_eq!(arena.get(live).unwrap().class, 1);
    let next = arena.alloc(3, vec![], None);
    assert_eq!(arena.get(next).unwrap().class, 3);
    assert_eq!(arena.live_count(), 2);
}

#[derive(Debug)]
pub struct HeapLimit;
