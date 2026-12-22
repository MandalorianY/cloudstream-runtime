# Host interface · v1

A **host** binds a language to the native library and grants services to one
invocation. An **adapter** implements an extension ecosystem. A **consumer**
decides what to install, what to persist, and how to present the result. A new
platform needs a host, not another Cloudstream adapter or a fork of the VM.

## Minimum implementation

1. Build the [bridge](../../Bridge/Cargo.toml) for the execution environment.
   Use [Rust](../../Bridge/src/host.rs) or [C](../../Bridge/include/ExtensionRuntime.h).
   In Rust, read `host::contract()`. In C, check `er_runtime_abi_version() == ER_ABI_VERSION`
   and call `er_runtime_contract_json()`. It
   returns the limits and the compiled adapters' request and reply schemas.
   Build header and library from the same commit.
   The native ABI version and each adapter's schema version are independent.
2. Select the adapter in trusted host code. Verify the published package and
   catalog digest before use. Preserve the archive bytes. Supply its entry point,
   SDK choice, and an adapter request, not an Apple helper packet.
3. Run **off the UI thread**. Call `Invocation::execute` with
   `HostCapabilities::default()`, or `er_runtime_execute` with null
   callbacks. This is sufficient for the [offline example](../../Bridge/examples/headless.rs).
   Keep borrowed slices, NUL-terminated UTF-8 strings and callback state alive
   until return. Use independent invocations for concurrent work, never a global
   lock or a shared VM. Pending tickets may outlive the call.
4. Rust returns `Result<String, Failure>`. C returns `ERResult`: check `code`
   before using data. `missing` contains all unmet service bits. The owned UTF-8
   JSON is at most 16 MiB. Release `data` with `er_runtime_string_free` once,
   including errors. Use the structured `issue` (code, optional capability,
   retryable) for decisions; `error` is diagnostic text, not a protocol.
5. Map the value into the consumer's models. Do not equate discovered providers,
   resolved links or media headers with successful playback.

## Six capability groups

[capabilities.json](capabilities.json) is also returned under `capabilities`
by Rust and C contract discovery. It describes **supported vocabulary**, not
permissions. A host grants services for each invocation, not globally. A
callback must reject unsupported commands, not silently report success.

| Group       | Host responsibilities                                                                                                                                                                                                                                                                                               |
| ----------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Transport   | HTTP, redirects, cookies and WebSockets. The optional Rust `websocket` broker accepts `capability: "websocket"` without a browser.                                                                                                                                                                                  |
| Browser     | Use a real renderer only when the extension requests one. Own pages, scripts, dialogs, resource interception and cleanup.                                                                                                                                                                                           |
| Environment | Set `device.television` and `device.touchscreen` independently. The Rust `environment` broker handles display and connectivity without a renderer. `timezone_offset` maps an epoch in milliseconds to a signed UTC offset in milliseconds; the default is UTC everywhere. Apple explicitly selects the system zone. |
| Storage     | Immutable packages, per-user private files and preference snapshots. Use `er_runtime_fingerprint` to compute an owned lowercase digest, not as proof of trust.                                                                                                                                                      |
| Resources   | Cancellation, memory checks, request limits and scheduling at the host. The helper footprint limit is not a general default.                                                                                                                                                                                        |
| Events      | `events` delivers one-way updates. `guest_media` handles separate request/reply exchanges for guest-backed playback without a WebView.                                                                                                                                                                              |

Rust callers supply optional `HostCapabilities` fields with `..Default::default()`.
Native hosts can use `er_runtime_admits_request` with pre-admission counts
(64 requests per invocation, 256 for concurrent lookup, 64 per origin).
Use `er_runtime_retry_read` for at most one retry of a bodyless GET or HEAD
after a transient failure or HTTP 502/504, never after redirection or with
Retry-After. The host still enforces destination, DNS, TLS and resource rules.
An isolated client enforces its own limits without linking the interpreter.

The VM validates browser loads (GET/POST, up to 128 headers), limits evaluation
scripts to 256 KiB and bounds waits by the remaining invocation budget.
Renderers must still validate commands and enforce their own limits.

Rust hosts bind `websocket`, `environment`, `guest_media` and `browser`
independently. A browser broker does not grant the other capabilities.
C hosts route commands by capability and set the two `ERDeviceProfile`
flags independently (0 or 1). Neither flag enables probe-only tooling.

### Browser driver and other command brokers

Example v1 exchange, with a host-generated session scoped to this invocation:

```json
{"capability":"browser","version":1,"timeoutMillis":5000,"command":{"op":"create","initiallyVisible":false}}
```

```json
{"session":"page-1","userAgent":"ExampleHost","networkOnly":true}
```

- Respond to `available` with an `available` boolean. If disabled, do not
  instantiate a page. Commands carry a remaining timeout, not a new job budget.
  Reject stale session IDs and unknown versions. Return an object with a string
  `error` on rejected operations. Never run guest callbacks on a renderer thread.
- After `create`, route commands by `session`. Navigation uses `load` (URL,
  method and headers) or `html` (URL and content). `progress` reports the
  renderer's current navigation estimate as a numeric `value` from 0 to 1.
  Read it from the scoped page on each request; do not infer completion from
  queued events or cache a prior navigation's result. `evaluate` accepts a
  `script` and returns a serialized JavaScript result in `value`. Document
  scripts return an `id` for removal. Drain `poll` as ordered `events`;
  navigation, messages, dialogs and resource requests belong to that page.
  `destroy`, cancellation and invocation completion must release the session.
- The v1 environment commands still use the browser envelope. `displayMetrics`
  returns widthPixels, heightPixels, densityDpi, density, scaledDensity, xdpi,
  ydpi and rtl. `networkPaths` returns active and available transport masks
  and a Boolean `metered` cost hint for the default path. Use the OS cost
  signal, not the transport class. No active path is treated as metered.
  Hosts may include a nonnegative 32-bit integer `downstreamKbps` for the
  active path only; absent or zero means unknown. Never send DNS servers,
  private DNS names or interface identifiers.
  Callback registration observes this snapshot, not an OS subscription.
  `videoDecoders` returns a `types` array of up to 16 video MIME types (64 ASCII
  bytes each). `videoDecoderSize` takes one advertised `mime` and integer `width`
  and `height` in 1...16384 and returns a Boolean `value`. These decoder-only
  environment queries never accept media, URLs or guest scripts. Size support
  is a representative decode capability, not a guarantee for every bitstream.
  `localNotification` accepts id (signed 32-bit), channel, title, body and sound
  (Boolean, default system sound only). Returns `accepted` Boolean. Host owns
  package identity, authorization and throttling; never prompt on guest request.
  Apple limits submission to interactive settings actions, not discovery or playback.
  `musicActive` returns a fresh Boolean `value` only. Apple hosts combine
  other-app audio with active, unmuted local playback. Do not return track,
  owner or device identifiers, change volume, or open a renderer. Reject the
  request when audio state is unavailable instead of assuming silence.
  Browser cookie operations use the same envelope; preserve scope and do not
  overwrite an explicit guest Cookie header.
- `playerVolumeStep` is an environment request for one relative step (-1 or +1).
  The host must authorize the caller and target a single owned player, never
  change system volume. Return boolean `accepted`; deny if ownership is unknown.
- `pagePixels` reads only an owned detached renderer that has never been presented.
  Reject interactive sessions, stale pages and unavailable renderers. Return
  `w`, `h` (up to 160000 pixels), `viewWidth`, `viewHeight` (display pixels,
  dimensions 1 to 16384) and `rgba` (base64, row-major straight RGBA8). Never
  capture a screen, native view hierarchy, another session or log pixel data.
- A main-frame `jsAlert` event carries `id`, `url` and `message` (8192 UTF-8 bytes
  maximum). `finishAlert` releases only that session's pending alert by id.
  Expire unhandled alerts and release on close. This never approves confirm,
  prompt or device permission requests.
- `windowVisibility` sets the renderer visibility flag for an owned session
  using boolean `visible`. It never presents a window, changes the host dialog
  lifecycle or authorizes capture. Returns an empty object.
- `viewport` reads a session's current scroll position. Optional signed
  `dx` and `dy` together scroll by that many display pixels before reading.
  Return integer pixel offsets `y` and `maxY` (0 ≤ y ≤ maxY ≤ 2147483647)
  and positive `scale` (display pixels per CSS pixel).
- `webContentsDebugging` requests inspection for the calling scope only. Return
  `accepted: false` if enabling is denied. Apple permits this only in an
  explicitly opted-in development or debug simulator process. The `geolocation` setting can
  disable the page API before loading; enabling is never a location grant.
- HTTP `clientIdentity` is a borrowed array of binary buffers. Zero parts
  means no identity. Otherwise supply one unencrypted PKCS#8 private key
  followed by 1–16 leaf-first DER certificates. Parts must be nonempty,
  at most 64 KiB each and 256 KiB combined, included in the 512 KiB HTTP
  request budget. Treat the entire array as confidential. Never log, persist
  or serialize it into headers, HTTP payloads or diagnostics. Bind it only
  to the requested HTTPS origin, without changing server trust. Hosts unable
  to honor the identity must reject the request, never retry without it.
- HTTP `poolEpoch` is a transport reuse boundary, not a header or cache flag.
  Zero uses the ordinary client. After guest pool eviction, do not reuse
  connections from an earlier epoch. Keep active transfers and other scopes
  intact. Hosts without connection reuse need no separate pool.
- `clearWebStorage` clears the calling extension's ephemeral JavaScript storage
  (local, session, IndexedDB and Web SQL) without touching cookies, caches or
  any shared store. `deleteWebSQLOrigin` takes an exact origin in `url` and
  covers **only Web SQL**, per Android's `WebStorage.deleteOrigin` contract.
  Return `accepted: true` only after completion or when no matching data exists.
  Apple hosts reject legacy Web SQL records rather than deleting an entire
  domain: WebKit's record grouping cannot preserve sibling origins.
- A browser `download` event carries the policy-validated main document's URL,
  `mime`, `disposition` and signed byte `length` (-1 if unknown). The Apple host
  cancels the navigation and sends only metadata, never a body or file handle.
- Socket `connect` takes URL and headers. Route subsequent messages by `id`.
  Poll for an event with `kind`; binary payloads are base64. Close or cancel
  only the selected invocation's sockets.
- For browser and socket `poll`, a positive `waitMillis` requests a bounded
  wait for the next event. Drain queued events immediately. A zero or absent
  wait requests a nonblocking drain. Wake waiting clients on close or cancel.
- Cloudstream guest media uses a binary demand frame: byte 0 followed by the
  16 ASCII hex bytes of the timeline token. Return the selected segment ordinal
  as a big-endian uint16. A delivery repeats the frame, then the two ordinal
  bytes and 1–2,097,152 raw bytes. Echo the ordinal only after acceptance.
  Reject a mismatched token, ordinal or inactive request with an empty reply.
  Routes never leave the guest.

## Service interfaces

All grants below are optional for the offline example. Implement the ones
required by the extensions you advertise. Unsupported capabilities must fail
explicitly. Never silently substitute a successful response.

| Service                   | Rust interface                             | ABI 3 binding                                                         | Consumer responsibility                                                                                                                          |
| ------------------------- | ------------------------------------------ | --------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------ |
| Package and SDK           | `Invocation`                               | `ERRuntimePackage` and `ERRuntimeBuffer` libraries                    | Transfer immutable package bytes and borrow ordered libraries.                                                                                   |
| HTTP                      | `http: HTTPTransport`                      | `ERSubmitV1` with `ERHTTPRequestV1`                                   | Enforce allowed destinations, redirects, cookies, timeouts and byte limits. Preserve repeated headers and raw bodies.                            |
| Browser or other commands | `browser: BrowserTransport`                | `ERSubmitV1` with `capability`, `version`, `command`, `timeoutMillis` | Dispatch supported commands to a scoped broker. Reject unknown capabilities and versions. Browser automation is not required for all extensions. |
| Partial results           | `events: EventSink`                        | `ERSubmitV1` with `runtimeEvent`                                      | Forward only to the requesting operation. The final result is authoritative.                                                                     |
| Cancellation              | `cancelled`, `cancel_http`                 | Poll callback; empty one-way command                                  | Stop only this invocation's work, including pending HTTP. Don't free state early.                                                                |
| Resource budgets          | `memory_pressure`, `exact_memory_pressure` | `memoryPressure`, `exactMemoryPressure`                               | Nonzero rejects an upcoming allocation. Apply limits appropriate to this host, not another platform's helper.                                    |
| Private files             | `private_files`                            | `privateFiles`                                                        | Trusted absolute package-private path, never a guest-selected path. Omit to deny.                                                                |
| Preferences               | Adapter request/reply                      | Same JSON                                                             | Scope by package and user. Merge changed keys against the submitted snapshot so concurrent replies do not erase unrelated edits.                 |
| Display and playback      | Outside the VM                             | No renderer ABI                                                       | Translate catalog, settings, media, subtitles and errors. A headless host needs no player.                                                       |
| Isolation                 | Outside the VM                             | Optional host IPC                                                     | Choose in-process or a separate worker; own startup, shutdown, job admission and crash recovery.                                                 |

### Private document tree

With a trusted package-private directory, the settings adapter can open a single
private document tree (`content://dexvm.private/tree/documents`). This is the
package's own quota-bound storage, **not** iOS Files, a system picker, or a
media library. Omitting the directory denies the tree. The Apple host selects
the root separately for each storage identity; guests cannot choose host paths.
OpenDocumentTree only returns this preauthorized tree. OpenDocument and
CreateDocument picker launches remain unavailable.

The guest may remember read/write flags across VM launches or release them.
These flags never expand filesystem permissions; the private-directory grant
is still required. Documents support creation, rename without replacement,
nonrecursive deletion, bounded streams and a metadata cursor without filtering
or sorting. The cursor reports opaque files as `application/octet-stream`.
No external content authority is accepted.

### Private image collection

The Android Pictures collection uses the same quota-bound package root, not
Photos or a shared gallery. Without private storage, image export is denied.
The guest may reserve a named PNG under Pictures with `is_pending=1`, write
and close its output stream, then publish with `is_pending=0`. Publication
checks the PNG signature and refuses replacement. Only matching item URIs
under `content://dexvm.private/images` can be read or deleted. The legacy
scanner validates up to 64 package-local PNG paths and returns the private
URIs to the completion listener. Neither path triggers an OS media scan.

### Policy and contract generation

[Native contract](native.json) defines the records, invocation byte limits,
service masks, timezone modes and [statuses](STATUS.md). Run
`python3.14 scripts/generate-native.py` from the runtime root. It emits Rust and C
records, shared invocation sizes for Rust, C and Swift, and status and issue
types. Standalone verification checks the generated files and [issue schema](error.schema.json).

The compiled service vocabulary is not permission. For each invocation advertise
only installed brokers (`available`), select allowed services (`granted`) and
declare mandatory ones (`required`). The enabled set is the intersection. Missing
requirements fail before dispatch. Rust callers use `host::admit` on their injected
services; Swift brokers compose `availableServices`. Enforce destination, session
and resource checks independently inside each broker.

Host identity is optional (`userAgent`); explicit guest headers take precedence.
Use raw body bytes and preserve repeated headers. Rust interprets text on access,
including BOM precedence. Use `er_runtime_forward_credentials` before forwarding
credentials on a redirect and `er_runtime_sync_cookies` before consulting browser
storage. Neither helper authorizes a destination. Rust matches guest cookie
scope; native browser jars remain responsible for public suffixes and storage.

### C execution and ownership

Call `er_runtime_execute` with a trusted adapter identifier and one immutable
package reference. Ownership transfers even on failure. A nonempty expected
SHA-256 must match or execution returns `ER_INTEGRITY_MISMATCH`. The thread-safe package release
callback may run after execution returns, so its owner must be independent of
invocation state. Request and library bytes are copied at admission. Keep callbacks and user
state alive until synchronous return, handle destruction or the executor's terminal callback. Supply request JSON as an `ERRuntimeBuffer` of borrowed
UTF-8 bytes, without a trailing NUL. Initialize every field of `ERInvocation`, `ERHostServices` and `ERExecutionPolicy` (zero-initialization denies all services).
Rebuild native clients against the matching pre-release header.
An otherwise valid input above a native size ceiling returns `ER_RESOURCE_LIMIT`.
Invalid package ownership still returns `ER_INVALID_PACKAGE`.

- `available`: bitwise OR of ER_HTTP, ER_BROWSER (includes cookie commands),
  ER_SOCKET, ER_ENVIRONMENT, ER_MEDIA and ER_EVENTS. Nonzero requires submit.
  ER_ALL_SERVICES means the broker accepts every category, not that every
  command will succeed. Return explicit unsupported errors for missing features.
- `timezoneOffset`: synchronous signed milliseconds east of UTC at the supplied
  Unix epoch in milliseconds. Set `timezoneMode` to `ER_TIMEZONE_CALLBACK`
  with a thread-safe callback, `ER_TIMEZONE_UTC` (zero), or `ER_TIMEZONE_SYSTEM`.
  System requires the advertised backend; it never silently chooses UTC when
  unavailable. Rust hosts can inject `host::system_timezone()` after checking
  that it returns Some. Never assume a fixed offset across DST.

- `cache`: create once per consumer with `er_program_cache_new`; call
  `er_program_cache_free` after the last invocation joins. Null disables reuse
  across calls. Rust consumers can share `HostCapabilities.programs` explicitly.
- `requiredOperation`: a trusted operation constraint, independent of the JSON.
- `ERResult.changed`: returned byte for this invocation. Zero means no state update;
  one means the response includes changed adapter state. Only merge on success.

The isolated Apple client uses constants generated from [transport.rs](transport.rs)
by `scripts/generate-transport.py`. Standalone verification checks their freshness.

`ERSubmitV1` receives either a typed HTTP request or a command span.
Browser commands and events use UTF-8 JSON. Socket commands prefix their
JSON envelope with byte 1; binary media frames start with byte 0. An empty
one-way span cancels the invocation’s outstanding requests.
HTTP headers are ordered name/value pairs. Preserve the optional proxy kind,
host and port, and distinguish an absent body from an empty one. Submissions
can overlap. Copy any needed input before returning from the callback and
never retain the user pointer.

- A null ticket denotes a one-way event or control such as `cancelOutstanding`.
  Do not complete it.
- Complete each non-null ticket exactly once with `er_runtime_complete_v1`,
  even after cancellation. Completion may be inline or late. Buffers are
  borrowed only for the completion call. Pass null pointers and zero lengths
  and flags on failure.
- Rust HTTP callbacks return `HttpResult`: return `Ok(HttpResp)` for a server
  response, including 4xx and 5xx, or `Err(TransportFailure)` if no response
  exists. C and Apple hosts signal network failure with empty metadata, no
  body and `has_body = 0`. Never manufacture an HTTP status for a failure.
- HTTP replies use at most 32 KiB of binary metadata plus a separate body
  (16 MiB combined). All numbers are big-endian uint16. Strings are a byte
  length followed by UTF-8. Send status, pair count, ordered header name/value
  strings, then a redirect flag. For flag 1 append the destination URL, method,
  header-name count and names. Both counts are capped at 512. Finish with a
  length and up to 4096 raw interrupted-media prefix bytes (zero length when
  absent). A prefix is not a complete body. Set `has_body` for a present body,
  including an empty one.
- JSON command replies carry at most 1 MiB of JSON and no separate body.

Both scheduled jobs and direct native transport frames can park pending a
completion. The native driver yields at interpreter checkpoints as well as
transport and timer waits. Never block inside the submit callback itself.
The synchronous C wrapper drives the same handle to completion on its caller.
The low-level Rust borrowed API can still be driven with a custom readiness
hook. A host without a suspension hook should use a dedicated worker.

## Host readiness

[Porting checklist](../../docs/PORTING.md) · [broker commands and events](broker.schema.json)
· [optional worker protocol](worker.schema.json). The compiled contract exports
the broker schema and backend facts; Rust hosts can inspect `host::profile`.
These describe availability, not authority to invoke a service.

## What changes per platform?

These are implementation requirements, **not shipped ports**.

| Consumer                                | Binding and scheduling                                                                                                                             | Services to provide for a full client                                                                                                                            |
| --------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Cloudstream iOS / tvOS (first consumer) | Existing Swift exports and C library; in-process by default                                                                                        | App HTTP, scoped storage, cancellation, UI and player; optional signed isolation on iOS. [Apple build guide](../../Hosts/Apple/README.md)                        |
| Android                                 | Cross-build the native library, wrap it in JNI or another native binding, manage callback thread attachment and reference lifetime                 | App network policy, cancellation, private storage, optional browser broker, settings renderer and player. Guest Android compatibility is not an Android host.    |
| Desktop / server                        | Link Rust or C in a worker or process pool                                                                                                         | Per-user storage and network policy, job cancellation and limits. No renderer for a service. Verify native dependencies on each target.                          |
| Browser frontend                        | Use a separately hosted runtime behind an authenticated, bounded application API                                                                   | Server owns execution, package policy and network access. The browser handles rendering, playback and cancellation. Do not expose a raw arbitrary-request proxy. |
| Browser-local execution                 | **Not supported yet.** Requires a separate feasibility port for native dependencies, threads, non-suspendable VM frames, filesystem and scheduling | Design worker messaging, asynchronous transport, browser-origin restrictions and storage. No WebAssembly artifact is provided.                                   |

## Acceptance checklist for a binding

Run the [fixture request](../../Adapters/Cloudstream/Contracts/v1/example.json)
against `Tests/Fixtures/custom-settings.cs3` without network. Assert a settings
interface and preferences. Compare Rust and the binding on invalid versions,
bad fingerprints and denied capabilities. Run two concurrent jobs; cancel one
and check that the other finishes. Exercise release paths on errors and
success, then reboot the host and verify persisted settings. Only claim live
features tested with the original published packages on the target platform.

### Driving a suspended invocation

Choose one owner for each invocation:

- **Event loop**: call `er_execution_create`, then `er_execution_resume` on
  that same thread. A negative return transfers a terminal result; otherwise
  queue another resume after the returned delay in milliseconds, or earlier on
  completion. Zero means an immediate cooperative yield. Never resume recursively.
  Cancel on the owner thread. Always destroy the handle once.
- **Bounded executor**: share an `er_executor_create(threads, stackBudget)`
  pool. The stack reservation is divided evenly across workers, 8 MiB per live
  invocation including parked stacks. It excludes guest stacks, heaps and
  buffers. Each lane queues at most another lane's capacity. Saturation returns
  a resource error through the same terminal callback, potentially inline.
  The worker verifies the owned package before dispatch, once the job can run.
  The Apple hosts use two lanes and a 32 MiB invocation stack budget. Use
  `er_executor_submit` and an invocation-local cancellation predicate. Destroying
  a pool closes admission but does not revoke accepted callbacks.
- **Synchronous**: use `er_runtime_execute` only off the UI or event-loop thread.

Complete all host tickets exactly once, including after cancellation. Do not retain
the user pointer in asynchronous transport work. Free terminal result data once.
Timeouts are monotonic; the driver checks cancellation on wakes and at most
50 ms apart during transport waits. CPU checkpoints yield after 64 groups of
1,024 interpreted instructions. Native library calls are not preempted.

Rust hosts that drive readiness inside a callback supply both
`HostCapabilities.submit` and `suspend`. To return to an outer event loop
instead, use [the native Rust driver](../../Bridge/src/pending/resumable.rs):

1. Call `pending::OwnedInvocation::start(host)` with a nonblocking `submit`
   and no `suspend`. Creation is lazy. Keep the handle on its original thread.
2. Call `resume(&waker)`. On `Step::Waiting(deadline)`, schedule another
   resume when woken or at the optional monotonic deadline, whichever comes
   first. Queue wakes even during resume; never reenter it. A timer may be
   pending with no outstanding requests.
3. Copy borrowed submissions before returning if necessary. Consume each
   completion once, inline or on any thread. Dropping it reports transport
   failure. `pending()` snapshots outstanding HTTP and command IDs local to
   this invocation. IDs are diagnostic, not transferable completion tokens.
4. On `Step::Complete(result)` stop driving. Further resumes return `None`.
   To cancel, call `cancel()` and resume for the terminal result, or drop
   the handle to drain parked jobs. Supply an invocation-local `cancel_http`
   to stop underlying I/O. Retired tickets cannot deliver to another run.

This holds live native stacks, not a serializable checkpoint or a WASM backend.
Bound active handles and keep them off the UI thread.

For browser cookie reads apply `er_runtime_cookie_eligible` only to candidates
already accepted by the owning jar. It narrows domain, secure and path scope;
it never expands storage permissions or overrides expiry, public suffix or
partition checks. Isolated clients must independently enforce their own policy.
