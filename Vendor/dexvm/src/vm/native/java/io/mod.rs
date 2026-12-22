//! java.io host shims.

use crate::vm::native::*;

pub(crate) fn lazy_file_separator(vm: &mut Vm) -> JValue {
    new_str(vm, "/")
}

mod buffered_output_stream;
mod buffered_reader;
mod byte_array_input_stream;
mod byte_array_output_stream;
mod data_stream;
#[cfg(feature = "android")]
mod file;
#[cfg(feature = "android")]
mod file_walk;
mod gzip;
mod input_stream_reader;
mod output_stream;
mod print_stream;
#[cfg(feature = "android")]
mod private_storage;
#[cfg(feature = "android")]
mod writer;
#[cfg(feature = "android")]
mod zip_file;

#[cfg(test)]
pub(crate) use byte_array_input_stream::*;
#[cfg(feature = "android")]
pub(crate) use output_stream::*;
pub(crate) use print_stream::*;

/// All java.io native tables, grouped for `register`.
pub(crate) const IO_TABLE: &[&[NativeEntry]] = &[
    buffered_output_stream::TABLE,
    buffered_reader::TABLE,
    byte_array_input_stream::TABLE,
    byte_array_output_stream::TABLE,
    data_stream::TABLE,
    gzip::TABLE,
    input_stream_reader::TABLE,
    output_stream::TABLE,
    print_stream::TABLE,
];
#[cfg(feature = "android")]
pub(crate) const FILE_TABLE: &[&[NativeEntry]] = &[
    file::TABLE,
    file_walk::TABLE,
    private_storage::TABLE,
    zip_file::TABLE,
    writer::TABLE,
];
