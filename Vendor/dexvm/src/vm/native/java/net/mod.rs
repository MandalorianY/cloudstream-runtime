//! java.net host shims.

use crate::vm::native::*;

mod connection;
pub(crate) mod proxy;
mod cookie_manager;
mod inet_address;
mod guest_listener;
mod http_socket;
mod uri;
mod url;
pub(crate) use url::form_text;
#[cfg(feature = "okhttp")]
pub(crate) use url::form_decode;
#[cfg(any(feature = "android", feature = "okhttp"))]
pub(crate) use url::form_encode;
pub(crate) use cookie_manager::{accept_all_cookies, accept_no_cookies, accept_original_cookies};

// The guest has no default proxy selector. The HTTP broker owns proxy routing.
const PROXY_SELECTION: &[NativeEntry] = binding_table! {
    ["Ljava/net/ProxySelector;"]
        instance "<init>" "()V" => return_void;
        static "getDefault" "()Ljava/net/ProxySelector;" => return_void;
};

/// All java.net native tables, grouped for `register`.
pub(crate) const NET_TABLE: &[&[NativeEntry]] = &[
    inet_address::TABLE,
    proxy::TABLE,
    uri::TABLE,
    url::TABLE,
    connection::TABLE,
    cookie_manager::TABLE,
    guest_listener::TABLE,
    http_socket::TABLE,
    PROXY_SELECTION,
];
