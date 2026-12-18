# Implement a host without the Apple app

Start with [the offline reference](../Hosts/Reference/main.rs). Run
`make sdk-fetch fixtures-build` once, then
`cargo run --locked -p cloudstream-runtime --example reference` and
`make conformance` in this checkout. The fixture makes eight independent HTTP
requests against an injected mock. It returns **empty search results, null
details and no playable links**; explicit fixture queries exercise all three
calls independently. This is not a test of live media, UI, or DRM.

For a native Rust event loop, [start and resume an owned invocation](../Contracts/v1/README.md#driving-a-suspended-invocation).
Use `er_executor_submit` for bounded native scheduling with a terminal callback.

## Choose a boundary

| Target                 | Entry point                                                                                       | What remains to implement                                                                                                                                                                                                |
| ---------------------- | ------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Linux native or server | Rust `host::Invocation` or [C](../Bridge/include/ExtensionRuntime.h)                                 | Bounded worker pool, storage per user, transport and optional renderer. Ubuntu CI runs standalone checks.                                                                                                                |
| Android | `make check-android` with `ANDROID_NDK_HOME`, Rust target `aarch64-linux-android`, and Clang/libclang | Builds an API 26 arm64 static library and links a C consumer into a shared library, without running it. Add your JNI layer and test each packaged ABI on devices. |
| Windows (WSL2) | Follow the Linux steps from an [Ubuntu shell in WSL2](https://learn.microsoft.com/en-us/windows/wsl/setup/environment). Keep the checkout in the Linux filesystem. | Produces a Linux application, not a Windows `.exe` or `.lib`. WSL2 is not a native Windows port. |
| Windows x64 (GNU) | Rust target `x86_64-pc-windows-gnu`, MinGW-w64 and Clang/libclang. Use the same target for the archive and consumer. | The archive and C smoke program cross-link. Running on Windows and linking with MSVC are not yet verified. |
| macOS | Rust/C or [shared in-process Swift sources](../Hosts/Apple/README.md) | Build and link the appropriate architecture, inject device policy and app services. Do not copy iOS helper entitlements. |
| iOS / tvOS | [Apple in-process export and native archive](../Hosts/Apple/README.md) | Add the sources, headers, SDK resources and matching archive to the consumer. Only the optional iOS isolated host needs a helper target and signing. |
| Browser client         | Authenticated application service with native runtime workers                                     | Map authorized catalog operations, not arbitrary package paths, HTTP requests or VM commands. Use the optional [worker message contract](../Contracts/v1/worker.schema.json) internally.                                    |
| Browser-local WASM     | No executable binding yet                                                                         | Independently port native QuickJS/build tooling, blocking frames, threading, clocks, randomness, storage and browser-origin transport. The C ABI contains native pointers, not serializable messages.                    |

## Link from a separate project

A native Rust consumer can depend on the `cloudstream-runtime` crate at
`<checkout>/Bridge`. If it installs the verified bundled SDK, also depend on
`cloudstream-adapter` at `<checkout>/Adapters/Cloudstream` and call
`cloudstream_adapter::operations::install_sdk`. Keep both dependencies on the
same revision and retain the SDK bytes for the process lifetime. Alternatively,
pass ordered SDK buffers per invocation and omit `useBundledSDK`. See [SDK setup](REFERENCE.md#loading-the-cloudstream-sdk).

A C consumer uses `Bridge/include` and the matching static library. Get the
target's extra linker flags from
`cargo rustc --locked --release -p cloudstream-runtime --lib --message-format=json -- --print native-static-libs`.
Keep the reported libraries in Cargo's order after the archive, and add the
native search paths from Cargo's `build-script-executed` messages. The flags
alone can miss dependency import libraries on Windows GNU. See
[`scripts/test-c-host.py`](../scripts/test-c-host.py) for the GCC/Clang link check.
Do not reuse one target's flags on another target.

## Implementation order and acceptance checks

1. **Boot without grants.** Read `host::contract()` or `er_runtime_contract_json`.
   Confirm ABI and adapter, byte limits, request/response definitions and backend
   support. Rust `host::profile(&host)` reports injected services; C callers know
   the services they expose in `ERHostServices.available`. Pass separate
   `ERExecutionPolicy.granted` and `required` masks. Neither is a player capability.
   Use [the host conformance probe](../Tests/Conformance/README.md) to compare a
   binding's observations, not just the shared runtime tests.
   Choose UTC (default), an epoch-offset callback, or an available system zone explicitly.
   Do not assume JPEG encoding, native text or optional cipher support. The
   interpreter uses system randomness via `getrandom`.
2. **Install.** Keep published bytes unchanged. The consumer owns repository
   refresh, provenance, update/rollback, enablement and file names. Bound reads;
   compare any trusted catalog digest before activation, never manufacture a
   trusted pin from untrusted bytes. Use `cs_runtime_archive` or Rust
   `cloudstream_adapter::package::{manifest,descriptor}`. Call discover with
   the verified snapshot. Keep registration order; use returned identity for
   persistence, not the VM object number. Invalidate indices on update.
3. **Execute.** One worker per active invocation, fresh VM, shared immutable
   cache within a host. Never hold the cache or UI lock over callbacks. Test two
   overlapping providers, cancel one, confirm the other completes. Stop network,
   browser and media work and drain outstanding tickets, including late replies.
   Use [host ownership rules](../Contracts/v1/README.md). Independently enforce
   resource policy; process isolation and crash recovery are consumer choices.
4. **Grant only implemented services.** Provide HTTP for connected providers,
   ordered duplicate headers, redirects, cookies scoped to identity, and
   independent cancellation. Browser, environment and sockets are separate.
   See [broker messages](../Contracts/v1/broker.schema.json). Check stale sessions,
   event order, cookie synchronization and cleanup after timeout. Do not
   silently turn missing operations into successful empty results.
5. **Persist.** Bind a trusted private directory per user/package if needed.
   Load typed preferences before every activation; merge changes against that
   submitted snapshot, including deletions, only on success. Never persist
   source overrides as generic edits. Render native settings or the declarative
   interface, replay actions, and verify a reversible edit after reopening.
   Respect requiresAndroidInterface; an unsupported settings renderer is not
   a successful empty form.
6. **Browse.** Use [the operation contract](../Adapters/Cloudstream/Contracts/v1/README.md).
   Map provider capabilities, home shelves, pagination, details, scoped seasons
   and recommendations. Keep opaque title and playback data unchanged.
   Route previews to one invocation; replace them with the authoritative result.
7. **Play only if needed.** Follow the [media handoff](../Adapters/Cloudstream/Contracts/v1/MEDIA.md).
   A server can stop at link resolution. Measure playback separately from
   resolution: verify advancing clock, decoded audio/video, seek, track changes,
   fresh links and release on cancellation.
8. **Qualify a port.** Run `make verify` without app sources, then exercise the
   actual binding and published unmodified packages. Report OS, build, digest,
   provider, operation and passed/failed/unsupported/blocked. A cross-build
   alone is neither a functional port nor proof of extension parity.

## Optional worker protocol

A trusted host may exchange a profile followed by concurrent start/cancel
requests. Scope IDs to a client and reject duplicate active IDs. A start carries
the adapter request; resolve packageId in the authorized store, never as a path.
The worker owns fingerprints, private paths, grants, preferences and deadlines.
Return ordered event payloads then one final result envelope or categorized
failure. Cancellation is idempotent; ignore stale events. Do not forward
credentials, raw diagnostics or storage snapshots to an untrusted frontend.
The schema is an integration design, not an installed listener or a WASM build.

## Selecting interpreter backends

`cargo check --locked -p cloudstream-runtime --no-default-features --lib`
keeps extension support but omits native graphics, optional native crypto
and system timezone providers. Select any subset with Cargo features
`native-graphics`, `native-crypto`, `system-timezone`. The interpreter build
selects a linked implementation only on supported targets. Inspect the returned
backend facts rather than assuming a requested provider exists. Apple is the
only linked implementation of these optional backends today.

For event-loop integration see [driver ownership](../Contracts/v1/README.md).
The [playback profile](../Adapters/Cloudstream/Contracts/v1/playback.schema.json)
belongs to the consumer, not the VM service grant mask.

## Consuming normalized media

- Use provider `supportedKinds` for feature admission and `mediaKind` on cards
  and details. A missing card kind is unknown. A single playable episode on
  a declared movie becomes `dataUrl`; multiple choices remain episodes.
- Display `episode` if present (including zero), else `displayNumber`. The latter
  counts retained rows per season and audio variant; it is **not** a durable
  coordinate. Persist episode identities in the consumer. Durations are seconds.
  Use the optional `airDateSeconds` for the episode’s Unix timestamp. The original
  SDK `date` remains in milliseconds.
- Use link `format` and opaque `deliveryID`; if selecting external audio, use
  the selected audio resource's delivery ID. Keep headers attached to each
  resource. IDs do not authorize a request. Apply URL, player and credential
  policies before deduplicating final playable deliveries.
- Use `langTag` if available, else display `lang`. Match `resolvedSource`
  against the lowercase link source; unowned captions belong to the completed
  result. Early link events do not establish subtitle ownership.
- Protected links retain their callback metadata. Optional `presentations`
  describe announced alternatives for that exact manifest and license. Always
  validate destinations and obtain playback permission independently. Platform
  DRM and certificate handling remain player responsibilities.

For offline testing, `cs_runtime_normalize` accepts a borrowed UTF-8 capture
(`operation`, `value`, optional `observations` array of successful HTTP response
texts; 16 MiB total). Free the returned envelope with `er_runtime_string_free`.
Never replay live output through this API: it is already normalized. Captures
can contain credentials; use synthetic fixtures, not production responses.

## Optional subtitle synchronization

Use [subtitle-sync](../Libraries/Media/Subtitles/) directly from Rust or its C header from
a native player. Supply timed captions, recognized words or speech intervals
in seconds. Drive the [alignment requests](../Libraries/Media/Subtitles/README.md#automatic-alignment)
rather than implementing a fallback order in the player. The native host
loads only requested resources and supplies a single transcript if requested.
No extension execution, browser, DRM implementation or Apple
framework is required. Omit the library if the player handles its own timing.
