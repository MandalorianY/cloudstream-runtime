#ifndef EXTENSION_RUNTIME_H
#define EXTENSION_RUNTIME_H
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
typedef int (*ERCancellationCallback)(void *user);
typedef int (*ERMemoryPressureCallback)(size_t upcoming_bytes, void *user);
typedef struct {
    const uint8_t *data;
    size_t length;
} ERRuntimeBuffer;
typedef struct {
    const uint8_t *data;
    size_t length;
    void *owner;
    void (*release)(void *owner);
} ERRuntimePackage;
// Only narrows native jar candidates. Leading dot denotes a domain cookie.
uint8_t er_runtime_cookie_eligible(const char *url, const char *domain, const char *path,
                                   uint8_t secure);
uint8_t er_runtime_sync_cookies(uint8_t active, uint8_t explicit_cookie);
uint8_t er_runtime_forward_credentials(const char *from, const char *to);
uint8_t er_runtime_admits_request(uint8_t concurrent, size_t total, size_t origin);
uint8_t er_runtime_retry_read(uint8_t read_only, uint8_t transient, int32_t status,
                              uint8_t redirected, uint8_t retry_after);
uint32_t er_runtime_abi_version(void);
// Owned UTF-8 JSON with input limits and compiled adapter schemas. Free with
// er_runtime_string_free.
char *er_runtime_contract_json(void);
// Borrow bytes; free the returned lower-case SHA-256 with er_runtime_string_free. Null on failure.
char *er_runtime_fingerprint(const uint8_t *data, size_t length);
typedef struct {
    uint8_t television;
    uint8_t touchscreen;
} ERDeviceProfile;
// Borrowed spans: UTF-8 header pairs; body and clientIdentity are binary.
// Identity: zero parts, or confidential PKCS#8 plus leaf-first DER chain.
// Never log or persist. Reject unsupported identities rather than dropping them.
// A null body is absent; a non-null empty body is distinct. Negative timeouts are absent.
typedef struct {
    ERRuntimeBuffer url;
    ERRuntimeBuffer method;
    ERRuntimeBuffer body;
    ERRuntimeBuffer proxyKind;
    ERRuntimeBuffer proxyHost;
    const ERRuntimeBuffer * headers;
    size_t headerCount;
    int64_t connectMillis;
    int64_t readMillis;
    uint16_t proxyPort;
    uint8_t followRedirects;
    uint8_t useCaches;
    uint32_t poolEpoch;
    const ERRuntimeBuffer * clientIdentity;
    size_t clientIdentityCount;
} ERHTTPRequestV1;
// Commands: browser JSON, byte 1 + WebSocket JSON, or byte 0 + guest media frame.
// Empty one-way command cancels outstanding requests. HTTP metadata uses big-endian
// u16 fields and length-prefixed UTF-8 strings; see Contracts/v1/README.md.
// One borrowed request or command. Copy before returning; never retain user.
// A null ticket denotes a one-way event/control. Complete non-null tickets exactly once,
// including cancellation. Completion borrows metadata and an optional raw HTTP body.
typedef void (*ERSubmitV1)(const ERHTTPRequestV1 *http, const ERRuntimeBuffer *command,
                           void *ticket, void *user);
void er_runtime_complete_v1(void *ticket, const uint8_t *metadata, size_t length,
                            const uint8_t *body, size_t size, uint8_t has_body);
// Transfers one immutable package reference even on failure. Release must be thread safe.
// Device flags are 0 or 1. The caller must keep callbacks and user alive until return.
// A nonempty expected SHA-256 is checked before dispatch. Mismatch consumes the owner and returns
// ER_INTEGRITY_MISMATCH. Cache handles are shareable. Keep the handle alive until all calls have
// joined. Request bytes and required operation are borrowed for this call.
typedef struct ERProgramCache ERProgramCache;
const ERProgramCache *er_program_cache_new(void);
void er_program_cache_free(const ERProgramCache *cache);
// Offset east of UTC in milliseconds for the supplied Unix epoch milliseconds.
typedef int32_t (*ERTimezoneOffset)(int64_t epochMillis, void *user);
#include "ERRecords.h"

// Consumes and clears invocation.package even on rejection. Other fields are borrowed.
// Execute on a worker; different invocations and callbacks can overlap. available
// describes the broker; granted and required are invocation-local. A missing
// requirement fails before guest execution. Return nonzero from cancelled to stop.
// Invocation sizes are limited by ER_MAX_*; valid inputs over those limits return
// ER_RESOURCE_LIMIT. Malformed package ownership returns ER_INVALID_PACKAGE.
// ERResult.code is authoritative. missing is the mask of unmet requirements.
// Free result.data once via er_runtime_string_free. length excludes the NUL.
ERResult er_runtime_execute(ERInvocation *invocation, const ERHostServices *services,
                            const ERExecutionPolicy *policy);
// Both entry points consume package and copy request/library bytes before returning.
// Keep callbacks and user live through destroy or the terminal callback. All handle
// operations must be on the creating thread, never concurrently or reentrantly.
typedef struct ERExecution ERExecution;
ERExecution *er_execution_create(ERInvocation *, const ERHostServices *, const ERExecutionPolicy *);
// -1: out owns the terminal result. Otherwise resume after this many milliseconds
// or earlier on transport completion. Destroy once, even after cancellation.
int64_t er_execution_resume(ERExecution *, ERResult *out);
void er_execution_cancel(ERExecution *);
void er_execution_destroy(ERExecution *);

// Executor is shareable. stackBudget bounds active invocation stacks, not guest heaps.
// Destroy closes admission; accepted jobs still finish. Never race submit with destroy.
typedef struct ERExecutor ERExecutor;
ERExecutor *er_executor_create(size_t threads, size_t stackBudget);
void er_executor_destroy(ERExecutor *);
// Exactly one terminal callback, possibly inline on rejection. Owns result.data.
typedef void (*ERFinish)(ERResult result, void *context);
void er_executor_submit(ERExecutor *, ERInvocation *, const ERHostServices *,
                        const ERExecutionPolicy *, ERFinish, void *);
void er_runtime_string_free(char *value);
#ifdef __cplusplus
}
#endif
#endif
