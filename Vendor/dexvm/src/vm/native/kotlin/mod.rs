//! Kotlin native bridge modules.
//!
//! This file intentionally contains module declarations and table exports only.

mod collections;
#[cfg(test)]
mod compatibility_tests;
mod encoding;
mod intrinsics;
mod io;
mod jvm;
mod lazy;
mod monotonic;
mod random;
mod ranges;
mod reflection;
mod result;
mod sequences;
mod statics;
mod support;
mod text;
pub(crate) mod time;
mod tuples;
mod unsigned;

pub(crate) use collections::TABLE as COLLECTIONS_TABLE;
pub(crate) use encoding::{default_instance as lazy_base64_default, TABLE as ENCODING_TABLE};
pub(crate) use intrinsics::TABLE as INTRINSICS_TABLE;
pub(crate) use io::TABLE as IO_TABLE;
pub(crate) use jvm::TABLE as JVM_TABLE;
pub(crate) use lazy::{
    lazy_lazy_mode_none, lazy_lazy_mode_publication, lazy_lazy_mode_synchronized,
    TABLE as LAZY_TABLE,
};
#[cfg(feature = "kotlin")]
pub(crate) use lazy::{
    lazy_regex_option_comments, lazy_regex_option_dot_matches_all, lazy_regex_option_ignore_case,
    lazy_regex_option_literal, lazy_regex_option_multiline, lazy_regex_option_unix_lines,
};
pub(crate) use ranges::TABLE as RANGES_TABLE;
pub(crate) use result::TABLE as RESULT_TABLE;
pub(crate) use sequences::TABLE as SEQUENCES_TABLE;
pub(crate) use statics::{lazy_enum_value, unit_instance as lazy_unit_instance};
pub(crate) use support::opaque_inst;
pub(crate) use support::TABLE as SUPPORT_TABLE;
pub(crate) use text::*;
pub(crate) use time::TABLE as TIME_TABLE;
pub(crate) use tuples::TABLE as TUPLES_TABLE;
pub(crate) use unsigned::TABLE as UNSIGNED_TABLE;

pub(crate) use monotonic::{singleton as lazy_monotonic_source, TABLE as MONOTONIC_TABLE};
