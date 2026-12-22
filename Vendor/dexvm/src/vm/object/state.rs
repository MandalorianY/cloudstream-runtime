use super::roots::{push, push_all};
use super::*;

#[derive(Clone, Copy)]
pub enum ExecutorTask {
    Pending(JValue),
    Running,
    Cancelled,
    Complete(Result<JValue, u32>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CodingAction {
    Report,
    Replace,
    Ignore,
}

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
    StringSet(std::collections::BTreeSet<String>),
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

    pub(super) fn capacity(&self) -> usize {
        self.bytes()
            .or_else(|| self.0.prefix.borrow().clone())
            .map_or(0, |bytes| bytes.capacity())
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
    pub tls_factory: Option<std::num::NonZeroU32>,
    pub connection_pool: Option<std::num::NonZeroU32>,
    pub dispatcher: JValue,
    pub dns: Option<std::num::NonZeroU32>,
    pub proxy_selector: Option<std::num::NonZeroU32>,
}

impl Default for OkHttpConfig {
    fn default() -> Self {
        Self {
            interceptors: Vec::new(),
            network_interceptors: Vec::new(),
            proxy: None,
            follow_redirects: true,
            tls_factory: None,
            connection_pool: None,
            dispatcher: JValue::Null,
            dns: None,
            proxy_selector: None,
        }
    }
}

#[derive(Clone)]
pub struct AndroidDialogState {
    pub created: bool,
    pub custom_title: JValue,
    pub no_title: bool,
    pub sheet_behavior: JValue,
    pub back_dispatcher: JValue,
    pub message: JValue,
    pub item_buttons: Vec<JValue>,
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
    pub positive_button: JValue,
    pub neutral_button: JValue,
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
            pub(super) fn collect_refs(&self, out: &mut Vec<u32>) {
                $(push_all(&self.$array, out);)*
                push_all(&[$(self.$reference),*], out);
            }
        }
    };
}

view_state! {
    refs [sheet_owner, transformation, insets, typeface, handler, observer, layout, tag, background, touch_listener, image, content_description, insets_listener, root_insets, foreground, dialog_click, attach_changes, layout_changes, scroll_listener];
    arrays [progress_tints: 3];
    id: i32 = -1;
    next_focus: [i32; 4] = [-1; 4];
    descendant_focusability: i32 = 0x20000;
    clip_children: bool = true;
    layout_requested: bool = true;
    laid_out: bool = false;
    frame: Option<[i32; 4]> = None;
    scroll: [i32; 2] = [0; 2];
    nested_scrolling: bool = false;
    attached: bool = false;
    pressed: bool = false;
    long_clickable: bool = false;
    alpha: f32 = 1.0;
    enabled: bool = true;
    focusable: bool = false;
    touch_focusable: bool = false;
    layout_direction: u8 = 2;
    system_ui: i32 = 0;
    visibility: i32 = 0;
    minimum: [i32; 2] = [0; 2];
    padding: [i32; 4] = [0; 4];
    measured: [i32; 2] = [0; 2];
    background_resource: i32 = 0;
    indeterminate: bool = false;
    elevation: JValue = JValue::Float(0.0);
    translation_y: JValue = JValue::Float(0.0);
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
    pub find_listener: JValue,
    pub find_query: Option<String>,
    pub chrome_client: JValue,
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
            pub(super) fn trace(&self, out: &mut Vec<u32>) {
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
    pub(crate) platform: Option<crate::vm::platform::LegacyCipher>,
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
pub(crate) type CertificateEntry = (String, Box<[u8]>, Option<std::rc::Rc<ClientIdentity>>);

#[cfg(feature = "java")]
pub struct ClientIdentity {
    pub(crate) key: p256::elliptic_curve::zeroize::Zeroizing<Vec<u8>>,
    pub(crate) chain: Vec<Vec<u8>>,
    pub(crate) password: p256::elliptic_curve::zeroize::Zeroizing<Vec<u16>>,
    pub(crate) rsa: bool,
}
#[cfg(feature = "java")]
impl ClientIdentity {
    pub(crate) fn size(&self) -> usize {
        self.key.capacity() + self.chain.iter().map(Vec::capacity).sum::<usize>()
            + self.password.capacity() * 2 + self.chain.capacity() * std::mem::size_of::<Vec<u8>>()
            + std::mem::size_of::<Self>()
    }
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
}
