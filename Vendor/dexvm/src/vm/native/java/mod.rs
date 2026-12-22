use crate::vm::native::*;

mod beans;
pub(crate) mod civil;
mod io;
mod lang;
mod math;
mod net;
#[cfg(feature = "okhttp")]
pub(crate) use net::{form_decode,resolve_inet_address};
#[cfg(any(feature = "android", feature = "okhttp"))]
pub(crate) use net::form_encode;
pub(crate) use net::form_text;
pub(crate) use net::proxy;
pub(crate) use net::{accept_all_cookies, accept_no_cookies, accept_original_cookies};
pub(crate) use nio::normalize_charset as http_charset;
mod nio;
mod reference;
mod security;
pub(crate) use security::client_identity;
#[cfg(all(test, feature = "java"))]
pub(crate) use security::test_client_factory;
mod text;
#[path = "time/mod.rs"]
mod r#time;
mod util;

pub(crate) mod javax_crypto;

pub(crate) use self::io::*;
pub(crate) use self::nio::*;
pub(crate) use lang::*;
pub(crate) use math::lazy_biginteger;
pub(crate) use r#time::{
    lazy_chrono_unit_days, lazy_chrono_unit_hours, lazy_chrono_unit_millis,
    lazy_chrono_unit_minutes, lazy_chrono_unit_months, lazy_chrono_unit_seconds,
    lazy_chrono_unit_weeks, lazy_chrono_unit_years, lazy_localdate_max, lazy_localdate_min,
    lazy_zone_offset_utc,
};
pub(crate) use text::*;
pub(crate) use util::*;

/// Collect every java.* native table for `register`.
pub(crate) fn java_tables(out: &mut Vec<&'static [NativeEntry]>) {
    out.push(reference::TABLE);
    out.push(beans::TABLE);
    out.extend(lang::LANG_TABLE.iter().copied());
    out.extend(math::MATH_TABLE.iter().copied());
    out.extend(io::IO_TABLE.iter().copied());
    #[cfg(feature = "android")]
    out.extend(io::FILE_TABLE.iter().copied());
    out.extend(net::NET_TABLE.iter().copied());
    out.extend(nio::NIO_TABLE.iter().copied());
    out.extend(security::SECURITY_TABLE.iter().copied());
    out.push(javax_crypto::JAVAX_CRYPTO_TABLE);
    out.extend(text::TEXT_TABLE.iter().copied());
    out.extend(r#time::TIME_TABLE.iter().copied());
    out.extend(util::UTIL_TABLE.iter().copied());
}
