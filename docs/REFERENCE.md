# Cloudstream Runtime reference

[Back to the quick start](../README.md)

- [Package scans and native playback evidence](#published-package-compatibility-scan)
- [Provider settings](#source-settings-adapters) and [preference replay](#extension-management-and-generic-preferences)
- [Progressive episode details](#progressive-provider-details) and [guest services](#guest-compatibility-services)
- [Interpreter changes](#local-interpreter-modifications) and [resource limits](#hostile-extension-regression-suite)
- [SDK library rebuilds](#bundled-library-bytecode) and [extraction audit](AUDIT.md)

## How it works

A **host** is the application calling the runtime. A **guest** is the extension
whose DEX bytecode runs in the virtual machine. For example, when a user searches:

1. The host provides verified package bytes, a search request and the services
   this invocation may use.
2. The [bridge](../Bridge/src/host.rs) selects the [Cloudstream adapter](../Adapters/Cloudstream/src).
   The adapter translates the request into calls to the extension's provider.
3. The [execution core](../Core/src/execution.rs) creates a fresh VM with execution limits.
   [dexvm](../Vendor/dexvm) interprets the guest bytecode. Independent calls can
   run concurrently and share immutable program data, not guest state.
4. If the guest needs an external service, the host handles the request within
   its grants and resumes the invocation. The adapter returns structured search
   results. Details and [stream resolution](../Adapters/Cloudstream/Contracts/v1/MEDIA.md)
   are separate operations.

The runtime doesn't include an extension catalog, a player or a complete Android
framework. A working search does not establish that an extractor or browser
flow will work. See the [architecture](ARCHITECTURE.md) and
[platform matrix](../Tests/Conformance/README.md) for the boundaries.

## How do I embed it?

| Host | Start here | What to implement |
| --- | --- | --- |
| Rust | [Minimal example](../Bridge/examples/headless.rs) or [reference host](../Hosts/Reference/main.rs) | Verify the package, create the invocation and service callbacks. |
| C or another native language | [C headers](../Bridge/include) and [example consumer](../Bridge/examples/contract.c) | Link the static library and [drive suspended requests](../Contracts/v1/README.md#driving-a-suspended-invocation). |
| Swift | [Apple host](../Hosts/Apple/README.md) | Choose in-process execution or the optional isolated iOS helper and inject platform services. |
| New platform | [Porting guide](PORTING.md) | Implement the host contract and test the capabilities you advertise. No Android JNI binding or browser-local WASM host is bundled. |

Build the library from the workspace root:

```sh
cargo build --locked --release -p cloudstream-runtime
```

On Linux and macOS, the default static archive is
`target/release/libcloudstream_runtime.a`. The [C smoke test](../scripts/test-c-host.py)
shows how to obtain the native linker flags from Cargo. Use the
[host contract](../Contracts/v1/README.md) for buffer ownership and cancellation,
and the [Cloudstream contract](../Adapters/Cloudstream/Contracts/v1/README.md)
for operation names, request examples and response schemas.

### Ownership and capability policy

Start with no grants. Enable only the [services](../Contracts/v1/capabilities.json)
needed for the operation. The host owns transport policy, including DNS and
redirect checks, private storage, preferences, cancellation and isolation.

A matching SHA-256 identifies the bytes you reviewed, not who published them.
In-process extensions share your application's address space. VM budgets
limit specific operations; they do not isolate untrusted code. Review the
[security policy](../SECURITY.md) before accepting third-party packages.

## Loading the Cloudstream SDK

The native library does **not** embed the SDK or look for it on disk.
For requests with `useBundledSDK: true`:

1. Run `make sdk-build`, then package the eight DEX files from [Resources/Cloudstream](../Resources/Cloudstream)
   in [inventory order](../Adapters/Cloudstream/SDK/inventory.json).
2. Install them once per process with `cloudstream_adapter::operations::install_sdk`
   in Rust or [`cs_runtime_install_sdk`](../Bridge/include/CloudstreamRuntime.h) in C.
3. Keep the bytes alive for the process lifetime. The adapter checks every
   SHA-256 before making the set available. A missing or changed file fails the installation.

The first bundled program parses the main SDK and indexes class descriptors in
the seven support files. Each support DEX is parsed once on first resolution,
including reflective and transitive lookups. The interpreter shares immutable
parsed files across guests but not class state. Application definitions win,
followed by the main SDK and support libraries in inventory order. This defers
parsing, not file installation or integrity checks. Explicitly supplied libraries
still undergo full validation up front.

Examples and probes load the resources relative to the working directory.
Set `CLOUDSTREAM_SDK_DIR` when launching them elsewhere. To rebuild the pinned
dependencies, see [bundled library bytecode](#bundled-library-bytecode).

## Verification

Run the smallest check that covers your change. The portable suite runs from
a copy of this workspace without a consuming application. Run `make sdk-build`
once. `make verify` and `make verify-ios` build missing or stale fixtures; for
other fixture-dependent commands, run `make fixtures-build` first.

| Command | What it checks |
| --- | --- |
| `make repository-check` | Repository metadata, documentation and pinned artifacts. |
| `make test` | Architecture boundaries, Python tests and Rust workspace library tests. |
| `make verify` | Standalone portable checks, including the core, adapter, examples and native C consumer. |
| `make conformance` | Host capabilities and offline contracts. Inspect `build/conformance/` for reports. |
| `make verify-ios` | Portable checks plus Swift tests and Apple host exports, including the isolated helper. |
| `make check-android` | Android cross-compilation with the NDK, not Android app parity. |
| `make sdk-build` | Rebuild missing or mismatched SDK DEX from pinned upstream JARs; `make sdk-verify` checks the local SDK offline. |
| `make fixtures-build` | Build first-party test packages and DEX files; `make fixtures-verify` checks the local build receipt offline. |
| `make sdk-check` | Read-only comparison against pinned SDK library inputs. |

A platform profile describes intended support. For measured results, follow the
[native evidence format](../Tests/Conformance/README.md). Live installation,
WebView presentation and decoded playback need a consuming app.

## Troubleshooting

| Symptom | First check |
| --- | --- |
| Make can't find Python | Run `make check PYTHON=/absolute/path/to/python3.14`. |
| Bindgen can't load Clang | Install libclang and set `LIBCLANG_PATH` to the directory containing the shared library. |
| The static library isn't in `target/release` | Check `CARGO_TARGET_DIR` and whether the build used an explicit target triple. |
| The SDK is rejected | Check the inventory order and run `make sdk-verify`. Restore the pinned bytes rather than changing the hashes. |
| A browser request fails | Check the host grants and platform implementation. A JavaScript engine cannot present a WebView. |
| A package registers but returns no streams | Test discovery, details and extraction separately. Record the first unsupported call with the [diagnostic tools](../Tools/Compatibility/README.md). |

## Deploying a host

The ABI and adapter contracts can change before release. Pin a reviewed commit
and ship its library, headers, Swift exports where applicable, and SDK inventory
together. Repeat conformance checks on the target host. If a revision regresses,
roll back the entire set to the last verified revision.

**Release artifacts are on hold.** The Git history is publicly visible. Review [readiness](READINESS.md),
[release requirements](RELEASING.md) and [license and provenance](#license-and-provenance)
before sharing binaries or repository history.

## Published-package compatibility scan

Start with a local fixture or point the same command at an unchanged package
outside the checkout. Never commit third-party packages, signed URLs or live traces.

```sh
make fixtures-build  # if the test fixtures are not installed
make diagnose PACKAGE=Tests/Fixtures/concurrent-lookup.cs3
```

For repository-wide checks, replace the example URL in
`make scan REPO=https://example.org/repo.json`. The [diagnostic guide](../Tools/Compatibility/README.md)
explains the dashboard, ranked gaps and replayable cases.


[Public extension compatibility](../.github/workflows/public-compatibility.yml)
runs Mondays at 04:17 UTC or manually on `main`. It checks the [reviewed catalogs](../Tools/Compatibility/catalog/public.py) independently of pull requests. The [per-extension reports](../Tools/Compatibility/ADVANCED.md#public-ci)
group missing APIs, flag new direct bytecode dependencies even on unexecuted paths, identify new and updated packages and flag regressions
against the last successful run.

### Update requirements

After SDK installation, `cs_runtime_update_requirements` accepts borrowed
archive bytes. It returns an owned JSON envelope with a sorted array of
`feature:kind:symbol` keys in `value`, or a failure. Free it with
`er_runtime_string_free`. Both Apple hosts verify the requested fingerprint
before scanning. The scan does not invoke guest code or transport. It follows
static initializer edges as well as direct calls and known callback objects.
Incomplete decoding and oversized inventories fail instead of returning a
partial set. Only direct instructions with feature attribution enter this set;
unmapped candidates, late-bound interface calls and reflective hints stay in
the broader offline audit.

### How far can an offline scan get?

The scanner runs discovery, Home and Search in fresh VMs and stops at the
first HTTP or browser request. An observed missing API before that boundary
is a linkage lead. Registration is not playback. See [saved snapshots and
advanced modes](../Tools/Compatibility/ADVANCED.md#inspect-a-saved-snapshot).

### What counts as playback evidence?

Use a native report from the same package and sample. The consumer measures
displayed video, decoded audio and playback-clock advancement separately.
Link resolution and a readable media prefix do not prove native playback.
See [native playback evidence](../Tools/Compatibility/ADVANCED.md#native-playback-evidence)
for the report formats and the consuming app’s options.

## Source settings adapters

Source settings are independent of the SwiftUI editor. `Adapters/Cloudstream/src/settings/source_settings` composes adapter discovery and guest invocation; it does not identify individual extensions. Its registered `MainAPI` adapter provides base-URL editing and enable/disable for any successfully initialized provider. Its optional singleton collection contract exposes internal sources and discovers backup capability separately. Extension-specific rejection is checked before saving. `SourceAdapterFactory` and `SourceSettingsAdapter` allow additional runtime contracts without adding extension-name branches to the editor.

`Tests/Sources/GenericSettingsFixture.java` is original test code. `scripts/build-settings-fixture.sh` regenerates `Tests/Fixtures/extension-settings-fixture.dex` with existing javac/D8 tools. Simulator tests execute against the bundled Cloudstream SDK. The fixture covers registered providers and a source registry with a settings snapshot keyed by stable IDs. The guest owns its URL validation and backup limit.

Provider descriptors include the guest MainAPI `supportedTypes` set. The Swift adapter maps the SDK video types to movie, series, and live capabilities rather than assigning every extension the same kinds. Generic fixtures include a live-only provider.

Provider/source identities derive from class and name, with an occurrence discriminator
for identical registrations. The application injects durable SwiftData identity
bindings; the runtime factory never reads platform persistence directly. Reordering
distinct registered providers keeps their source keys and application bindings stable.

## Extension management and generic preferences

Language selection, package enable/disable, installation, deletion, view state, and
rendering belong to the consuming application. The runtime returns adapter descriptions,
preference definitions, and semantic control trees; the consuming application supplies
its renderer.

`Plugin.openSettings` executes unchanged in the Cloudstream adapter. AndroidX preference definitions remain supported. Resource XML, views, fragments, AlertDialog buttons and choices, text validation, checkboxes, RecyclerView binding/reordering, SDK selection helpers, and Toast messages produce a bounded semantic tree. SwiftUI is one consumer; the Rust adapter has no SwiftUI or iOS dependencies. Controls invoke the extension's original listeners. No extension names, keys, or URLs are used to discover controls.

### How are settings replayed?

Each interaction recreates a fresh VM from the screen's initial preferences and replays its actions (maximum 128). Only new actions' preference writes are merged into current package storage, preserving intervening host edits. Targets must still be visible, enabled, and match their control type and label. Trees are bounded to 1024 visible nodes, 256 KiB of text, 512 children per group, depth 20, and 4096 retained objects. Shared or cyclic view parents are rejected. The helper does not retain a VM between interactions. The SDK application context makes `CloudStreamApp.getKey`/`setKey` use the same package-scoped persistence as `SharedPreferences`.

`custom-settings.cs3` is an original Android fixture covering XML inflation, nested dialogs, validation, reset, persistence, choices, disabled controls, and replay isolation. Rebuild it with `bash scripts/build-custom-settings-fixture.sh`; run the adapter tests with `cargo test --locked -p cloudstream-adapter`. The app's `PluginInterfaceRuntimeTests` exercises the isolated helper and Swift wire models. These checks cover the implemented Android surfaces; they are not a claim that the complete Android UI framework is emulated.

The compatibility investigation included [Movix's programmatic settings](https://github.com/Kraptor123/Cs-Karma/blob/master/Movix/src/main/kotlin/com/byayzen/MovixSettings.kt), [SoraStream's plugin registration](https://github.com/hexated/cloudstream-extensions-hexated/blob/master/SoraStream/src/main/kotlin/com/hexated/SoraStreamPlugin.kt), and [Cloudstream's example settings callback](https://github.com/recloudstream/TestPlugins/blob/master/ExampleProvider/src/main/kotlin/com/example/ExamplePlugin.kt).

### Progressive provider details

Cloudstream providers can optionally implement
`suspend fun loadWithDetailsPreview(url: String, onPreview: (LoadResponse) -> Unit): LoadResponse?`.
A provider can also implement the overload
`suspend fun loadWithDetailsPreview(url: String, preferredSeason: Int, onPreview: (LoadResponse) -> Unit): LoadResponse?`
so the host can request the viewer's resume season. Season zero can identify specials.
The adapter requests this method when the host subscribes to detail updates and uses the SDK's
`load` method for legacy providers or full-only callers. Publish a snapshot of one complete season
with the same episode coordinates and playback payloads that the final response will contain.
The callback carries the first preview within the helper's existing event size budget. `loadWithDetailsPreview`
returns the complete response, which remains the source for caching and bulk actions.

### Probe configuration

Repository compatibility probes accept `CLOUDSTREAM_PROBE_PLUGIN_CLASS`,
`CLOUDSTREAM_PROBE_QUERY`, `CLOUDSTREAM_PROBE_DETAILS`, and
`CLOUDSTREAM_PROBE_STREAMS` so packages are exercised through the same runtime.
Set `CLOUDSTREAM_PROBE_DESCRIBE=1` for registration only. Optional HTTP captures
and resolved stream output are local diagnostics and can contain sensitive URLs;
keep them outside published reports. Repository compatibility remains an adapter concern
and must be established separately for each tested package.

### Iterator-backed Kotlin sequences

`SequencesKt.asSequence(Iterator)` wraps the original cursor lazily and allows
one iterator acquisition, matching the
[Kotlin contract](https://kotlinlang.org/api/core/kotlin-stdlib/kotlin.sequences/as-sequence.html).
The native wrapper roots its iterator for GC and drops that reference when it
hands the cursor to the caller. A second acquisition throws a guest
`IllegalStateException`. Existing sequence transformations still materialize
when invoked; this addition does not replace them with a full lazy sequence
engine. Materialization through collection helpers retains its 20,000-element
iteration bound. Tests cover public dispatch, partially consumed cursors,
nulls/empty input, repeated consumption, guest exceptions and GC release.

### Guest compatibility services

The headless application tracks activity callback registrations for the life of
the invocation. Preference listeners are weak and observe committed changes in
the same package VM. Android's external storage API resolves to the package's
private directory, and `Settings.Secure.ANDROID_ID` resolves to an identifier
scoped to that directory. Java HTTP cookies use an explicit, in-memory jar with
issuing-host, path, expiration, and secure-transport checks. A bound server
socket returns Java `BindException`, so extensions can use their own fallback
when running in the headless helper.

Lazy Kotlin jobs retain their inputs on the guest heap until start, await,
join, or selection. Completion handlers execute once with the result's failure
cause, if any. They run on the cooperative scheduler and can wake waiting guest
jobs. The optional iOS helper checks memory headroom before
copying each XPC response body. Each invocation can overlap up to eight HTTP
requests when memory permits. The native JSON, string, numeric, and
collection methods are shared by all packages.

## Local interpreter modifications

Changed source files retain the upstream Apache license. Changes correct inherited field
allocation and declaring-class lookup; primitive default initialization; double shifting
of high-bit constants; long shifts with int distances; interface static-field lookup;
expanded archive limits; and missing Java APIs for ConcurrentHashMap constructors,
GregorianCalendar hierarchy/constructors, Void.TYPE, StringBuilder.setCharAt, enum
constants, and reflective array allocation. The bridge adds bounded BitSet operations
and explicit host-owned plugin registration hooks. Playback compatibility fixes cover
genuine extractor registration/callbacks, Kotlin regex sequences and UTF-16 ranges, Java
combining-mark regex blocks, Kotlin Base64 decoding, reversed byte arrays, cursor-based
StringReader reads, typed array copies, ThreadLocal initialization, AtomicReference
comparison, StringBuilder replacement/character-buffer appends, and delegated
SecureRandom SPI calls. Successful extractor callbacks are retained when a later
extractor fails; an operation with no usable callbacks still fails explicitly.
Unsupported APIs fail; they are not replaced with fabricated catalog results.

The Android Media3 bridge supports metadata probes, not sample delivery or playback.
It peeks for five 188-byte MPEG-TS packets, reads at most 64 KiB from the guest
DataReader, and reports AVC or HEVC dimensions from the first clear video PES
stream via TrackOutput.format. Missing sequence headers produce no format.
AtomicFile reads use the existing bounded private-file reader; deletion uses the
same permissions as File.delete.

### Hostile extension regression suite

`Tests/Sources/SecurityFixture.java` contains original malicious plugins. They attempt endless JavaScript, excessive QuickJS memory, unbounded sleep, huge arrays/buffers, retained heap growth, native string/arithmetic growth, decompression bombs, and host filesystem/environment/process access. `scripts/build-security-fixtures.sh` regenerates the small `.cs3` packages using the existing javac/D8 toolchain. These packages are test resources only. Swift tests simulate a malicious repository download with valid size/hash metadata and exercise production installation and activation; no package is uploaded to a public repository. Rust tests additionally exercise deadlines, in-flight cancellation, encoded-value nesting, archive expansion, and 1,024 deterministic malformed DEX header mutations.

```sh
cargo test --locked --workspace --lib
```

Every app activation, including plugin settings, checks the installed fingerprint
against the package snapshot used for execution. The digest can be reused only for the
same immutable snapshot. Guest execution has a 60-second wall-clock deadline in addition
to instruction/depth budgets; QuickJS has a 32 MiB heap, 256 KiB stack, and an interrupt
handler. Native sleep observes cancellation/deadlines. Guest arrays, strings, and byte
buffers are capped at 8 MiB; arena accounting limits charged guest allocation to 256 MiB
and live objects to 400,000 for normal provider calls. Native payloads are charged to
the objects that retain them. Resizing replaces the previous charge, and collection
credits the full amount. Bounded scratch allocations use the host memory check at
allocation time. Evaluation stays at 128 MiB / 200,000 objects. In iOS app playback, one
VM shares its heap across guest jobs and overlaps up to eight broker requests. Initial
playback can return its first supported link. Explicit source discovery and retries
collect alternatives. The fallback resolver without a concurrent host transport uses
separate workers. Those workers each retain a 128 MiB / 400,000-object limit, bounding
four concurrent workers to 512 MiB of charged guest allocation. If every useful worker
fails and a worker hits its allocation guard, the adapter joins and drops all workers
before retrying the original request serially once with 256 MiB, preserving its original
deadline. A working sibling prevents that retry. These are guest allocation budgets, not
measured total process RSS. Each QuickJS engine reserves its maximum heap and retains
charges for its cached script source until it clears the cache or is collected. Native
Rhino realms share the VM’s live-byte budget and keep a 12 MiB limit per realm. The
Rhino allocator credits frees and reallocations as they happen. Native string and
arithmetic helpers bound obvious growth operations. ZIP expansion is checked against
actual bytes, and guest decompression is capped at 8 MiB. DEX tables, member counts,
method code units, and encoded-value recursion are checked before allocation.

## Bundled library bytecode

`Adapters/Cloudstream/SDK/libraries.json` pins input coordinates, SHA-256 fingerprints, and class selection. `scripts/build-sdk-libraries.py` verifies local Gradle-cache inputs before D8 conversion. `Adapters/Cloudstream/SDK/inventory.json` pins the library order and SHA-256 of every DEX. Run `python3.14 scripts/sdk_inventory.py` after intentional inventory updates to regenerate both Rust and Swift bindings.

The app bundles Gson 2.11.0, Jackson 2.13.1, Kotlin stdlib 2.3.21, selected coroutine support 1.9.0, Kotlin IO 0.9.1, NiceHttp 0.4.18, kotlinx-datetime 0.8.0, Kotlin cryptography 0.6.0, and Rhino 1.8.1. Gson, Jackson, Kotlin, datetime, and cryptography use Apache-2.0. NiceHttp uses GPL-3.0. License copies live under `Adapters/Cloudstream/SDK/Licenses`. Rhino's notices ship in `Resources/Cloudstream/Rhino-LICENSE.txt`, with [source for 1.8.1](https://github.com/mozilla/rhino/tree/Rhino1_8_1_Release). Java ServiceLoader mappings derive from actual META-INF/services declarations and execute declared constructors.

### Rebuilding SDK libraries

The stdlib DEX includes upstream classes except those already supplied by the VM's native bindings. `excludeClasses` records the intersection of VM-owned classes and the pinned JAR, with `preserveUpstreamClasses` retaining classes that the previous bundle already supplied. The probe reads the VM class and native method tables directly at build time. To rebuild the support libraries, set `ANDROID_HOME` to an Android SDK with
Build Tools 36.0.0 (Kotlin support) and 37.0.0 (other libraries). Populate
the Gradle cache with the pinned artifacts.
`ANDROID_SDK_ROOT` is also accepted. Use `--cache` and `--d8` to override
discovery. A single `--d8` override replaces both pinned versions. These tools
are not needed for normal builds. Use `make sdk-check` for a read-only comparison
of all seven dependency DEX files and service mappings. The [Cloudstream SDK
conversion](../Sources/README.md#verify-both-dex-conversions) is separate.

To intentionally regenerate the dependency files from the repository root:

```sh
mkdir -p build
cargo run --locked -p cloudstream-runtime --bin runtime-probe -- --stdlib-native-classes > build/stdlib-natives.txt
python3.14 scripts/build-sdk-libraries.py --native-kotlin-inventory build/stdlib-natives.txt
python3.14 scripts/sdk_inventory.py
make repository-check
```

Use the compatibility scan to identify dependencies missing across repositories. Prefer
a pinned upstream library shared by the app when several repositories need it. Each
extension supplies its own classes and private dependencies.

The Kotlin support DEX includes upstream Kotlin IO 0.9.1 and selected compiler support
classes for coroutine probes, mutable captures, enum entries, and unsigned arrays. The
runtime exposes software P-256 key generation, PKCS#8 private keys, X.509 public keys,
and SHA256withECDSA via RustCrypto P-256. Requests for unavailable KeyStore providers
return the corresponding Java exception so guest fallback paths can run.

Additional interpreter changes cover Java collections/reflection, Kotlin lazy state,
UUID construction, guest Iterable traversal, and garbage-collection rooting. Repeated
collection must not duplicate free arena slots, and cached class objects remain rooted.
Runtime tests verify those regressions. Unsupported extractor, Android WebView, and
security/cryptography APIs can still prevent other sources from resolving. These bounds
are not a hostile-bytecode security certification.

## License and provenance

Copyright (c) 2026 konotori.

Original runtime code is licensed under the [GNU General Public License, version 3 only](../LICENSE) (`GPL-3.0-only`). Vendored code, SDK
resources and third-party test packages retain their own licenses. This
checkout includes compiled third-party artifacts, even when the native
library is built separately. Check [distribution requirements](../CONTRIBUTING.md#distribution-review)
before publishing a source snapshot or binary.

- dexvm 0.2.1: https://github.com/tachibana-shin/dexvm , pinned commit `38d3438d7e36b5c2c17414029fd36b2d717eefcb`, Apache-2.0; vendored source and LICENSE under Vendor/dexvm. Transitive versions are locked in Cargo.lock. QuickJS uses the bindgen feature to generate missing Apple Simulator bindings.
- Cloudstream SDK and NiceHttp: see the [source records and conversion checks](../Sources/README.md) and the [pinned artifact register](../distribution.json). The Cloudstream SDK retains its [GPL-3.0 license](../Adapters/Cloudstream/SDK/LICENSE).
- `catalog.cs3` is built from [CatalogFixture.java](../Tests/Sources/CatalogFixture.java) with `bash scripts/build-isolation-fixture.sh --catalog`. It exercises the Apple bridge and a synthetic offline Home workload (20 shelves × 20 cards). Timings are not comparable to live providers.
- Keep published packages outside the checkout. Run `make diagnose PACKAGE=/absolute/path/to/extension.cs3` locally; do not commit the package or generated reports.
- RuntimeFixture.java is original test code. Its compiled DEX covers field shadowing, default primitive values, wide shifts, and an endless loop. Regenerate it and the original multidex fixture with `scripts/build-core-fixtures.sh` (javac --release 8 and D8 --min-api 26).
