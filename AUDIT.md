# Runtime extraction audit — 2026-10-09

The runtime/application separation was audited through source inspection, negative architectural checks, isolated compilation, interpreter regression tests, and app/helper integration tests. The issues below were fixed. No known extraction or dependency-boundary blocker remains in this reviewed scope.

| Finding | Fix and evidence |
|---|---|
| The interpreter retained an append-only process-wide native registry, allowing one host contract to affect later contexts. | Removed global registration and global lookup paths. Registration is per context. Vendor tests verify that another context cannot call those natives and that bytecode wins over native fallbacks. |
| The generic C entry point inserted its selector into adapter-owned JSON, changing the request payload. | Adapter composition lives in `Bridge/src/adapters.rs`; dispatch uses the explicit selector and forwards payload text verbatim. A separate echo adapter exercises this through the actual C entry point. |
| Legacy path invocation lacked a combined library limit and request size validation. Unsupported operations initialized guest code before failing. | Applied request and cumulative library budgets to the legacy path; the Cloudstream adapter rejects unsupported operations before loading the VM. C regression tests exercise these rejection paths. |
| Cancellation during process launch released admission before the launch completed. | Injected `RuntimeHelperLaunching` and retained admission until launch/teardown resolves. A suspended launcher proves the next request cannot start prematurely. Existing helper cancellation, deadline, crash, and recovery tests pass. |
| An injected operation handler constructed transport metadata and could omit reply bounds; generic HTTP forwarding also omitted a response bound. | Handlers return bytes. The generic helper owns reply metadata, process ID and response validation; the client bounds HTTP broker results. Operation identifiers are bounded in UTF-8 bytes, and the SDK handler checks the native ABI version. |
| The C HTTP callback borrowed a Swift object without an explicit lifetime guarantee under optimization. | The SDK handler retains the callback owner until all synchronous Rust workers return, then releases it with `defer`. Existing brokered HTTP integration tests exercise this path, and the optimized device build checks the release configuration. |
| Source export could partially overwrite a client before discovering a bad helper manifest, accept overlapping destinations, overwrite handwritten/symlinked files, or follow unsafe cleanup records. Metadata replacement also mishandled Unicode and placeholder-like names. | Both exports are preflighted before either is written. Canonical-source overlap and unmanaged file replacement are rejected; cleanup names stay within the export. Generated entries are recorded with other sources. Export tests cover malformed inputs, stale adapters, ownership preservation and metadata substitution. |
| Architectural gates omitted the new C API/import, vendor resource references, several Cargo dependency kinds, and workspace-inherited dependencies. URL literals could hide subsequent code from the app gate. | Added both ABI prefixes/imports, dynamic SDK-type checks, vendor includes, global-registry rejection, all dependency tables and workspace inheritance. Negative tests prove leaks are rejected. Literals/comments are masked while preserving diagnostic line numbers. |
| Vendored interpreter tests were excluded from workspace verification, used unavailable upstream fixtures, and still referenced removed compatibility helpers. A minimal feature build also failed. | Added the interpreter to the workspace, reused original runtime fixtures, added original multidex fixtures/generator, repaired affected tests and feature guards, and removed the stale secondary lockfile. No third-party dependency versions were changed. |

## Verification

- `make fix` and `make verify`: formatting/lint and architectural gates pass.
- Runtime tool regressions: 18 standard-library Python tests pass; app gate regressions: 4 pass.
- Isolated runtime verification: core tested independently, then all workspace libraries (218 tests, including 155 interpreter tests; one live test remains opt-in), and all targets checked. Minimal interpreter features also compile without warnings.
- Swift host exports: client/helper type-check with a different consumer identity; an unrelated byte-returning handler type-checks after removing the Cloudstream exports.
- Simulator: 283 app tests pass, including startup cancellation, arbitrary operations, transport versions, source settings, hostile input and process recovery.
- Optimized simulator: 15 production-configuration host/runtime integration tests pass, including brokered guest HTTP and cancellation/recovery.
- Device: the unsigned production build validates current helper/bridge integration and the `arm64`/`arm64e` slices.

The extraction unit remains the complete `Runtime/` directory. Swift exports still compile into consumer targets; they are not separate Swift modules. This review establishes the tested architectural and lifecycle boundaries, not universal extension compatibility or a complete hostile-bytecode security audit. Physical-device execution was not part of this audit.
