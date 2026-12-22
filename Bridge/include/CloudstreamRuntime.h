#ifndef CLOUDSTREAM_RUNTIME_H
#define CLOUDSTREAM_RUNTIME_H
#include <stddef.h>
#include <stdint.h>
#include "ExtensionRuntime.h"
#ifdef __cplusplus
extern "C" {
#endif
// Install once in SDK inventory order. On success the immutable bytes (not the buffer table)
// must remain mapped for the lifetime of the process.
uint8_t cs_runtime_install_sdk(const ERRuntimeBuffer *files, size_t count);
char *cs_runtime_archive(const uint8_t *package, size_t length);
// Requires the installed SDK. Returns {value:[feature:kind:symbol,...]} or a failure envelope.
char *cs_runtime_update_requirements(const uint8_t *package, size_t length);
char *cs_runtime_inspect_data(const uint8_t *package, size_t length, const uint8_t *sdk,
                              size_t sdk_length, const char *plugin_class);
// JSON return buffers belong to Rust and must be freed by er_runtime_string_free.
// Borrowed {operation,value} SDK capture, <=16 MiB. Returns {value} or a failure envelope.
char *cs_runtime_normalize(const uint8_t *data, size_t length);
char *cs_runtime_evaluate(const char *package_path, const char *request_json);
#ifdef __cplusplus
}
#endif
#endif
