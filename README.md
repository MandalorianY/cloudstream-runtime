# Cloudstream DEX Runtime

Run Cloudstream CS3 extensions without Android or a UI. This Rust runtime interprets DEX bytecode and exposes Rust, C and Swift interfaces.

Alternative title: Yet Another Rust Rewrite

Embed the DEX interpreter in an application or drive it from a command line.
The host supplies network access, storage and browser interaction. The runtime
returns structured results, not a player or a catalog of extensions.

**Pre-release · [GPL-3.0-only](LICENSE) · [Open-source readiness](READINESS.md)**
The native ABI and adapter contracts can change. Pin a reviewed commit and
use its matching headers, Swift exports and SDK inventory.

Try an offline settings fixture from this checkout:

```sh
cargo run --locked -p cloudstream-runtime --example headless
```

[Setup](#run-without-an-app) · [How it works](#how-it-works) · [SDK](#loading-the-cloudstream-sdk) ·
[Porting](PORTING.md) · [Verification](#verification) · [Compatibility scans](#published-package-compatibility-scan) ·
[Troubleshooting](#troubleshooting) · [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md) ·
[Changelog](CHANGELOG.md) · [License and provenance](#license-and-provenance)

## Run without an app

Use current stable Rust/Cargo, a native C/C++ toolchain, Clang with libclang,
Python 3.14 (any patch release) and Make. Make uses `python3.14` on PATH. Override it with `make check PYTHON=/path/to/python3.14`.
On Ubuntu, install native prerequisites with
`sudo apt-get install build-essential clang libclang-dev pkg-config`.
On macOS, install the Xcode command line tools. The Apple verification suite
also needs full Xcode with Swift 6.3 or later and the iOS 26 simulator SDK or newer.
No account, signing certificate, database, app checkout or extension repository
is needed for the offline example. Start at the root of this repository:

```sh
rustc --version
python3.14 --version
cargo fetch --locked
cargo run --locked -p cloudstream-runtime --example reference
make verify
```

The settings example above prints `Headless settings fixture passed`. The reference
host exercises discovery, search, details, streams, cancellation and settings
with mock HTTP. It deliberately returns no playable links. Verification copies only
this repository, tests the core separately from the adapter, runs the workspace
and Python tests, executes the example and checks a native C consumer on Linux
and macOS. Initial dependency downloads may require network access.

## How it works

1. A [Rust host](Hosts/Reference/main.rs) or [C consumer](Bridge/examples/contract.c)
   supplies the package bytes, a request and explicit service grants.
2. The [bridge](Bridge/src/host.rs) selects the adapter. The [core](Core/src/lib.rs)
   applies execution limits; the [Cloudstream adapter](Adapters/Cloudstream/src)
   maps operations to guest code executed by [dexvm](Vendor/dexvm).
3. The host answers allowed requests. The adapter returns catalog items,
   episodes or [stream and subtitle metadata](Adapters/Cloudstream/Contracts/v1/MEDIA.md).
   The consuming application handles playback.

See the [architecture](ARCHITECTURE.md) and [host contract](Contracts/v1/README.md)
before granting services. In-process execution shares the application's process.
The [Apple host](Hosts/Apple/README.md) also supports an isolated iOS helper.
An offline browser command test does not prove that a platform can present a
WebView. There is no bundled Android JNI binding or browser-local WASM host.

### How do I embed it?

```sh
cargo build --locked --release -p cloudstream-runtime
```

On Linux and macOS the default static library path is
`target/release/libcloudstream_runtime.a`. Use the [C headers](Bridge/include)
from the same revision. The [native smoke test](scripts/test-c-host.py) shows
how to obtain native linker flags from Cargo. See [porting](PORTING.md) for
other targets. Deploy the host, library and SDK together; roll back the whole
set to the last verified revision if conformance changes unexpectedly.

## Troubleshooting

| Symptom                         | First check                                                                                                     |
| ------------------------------- | --------------------------------------------------------------------------------------------------------------- |
| Make cannot find Python         | Set `PYTHON` to the Python 3.14 executable, not the system Python.                                              |
| Bindgen cannot locate Clang     | Install libclang and point `LIBCLANG_PATH` at the directory containing its shared library.                      |
| SDK rejected                    | Check `CLOUDSTREAM_SDK_DIR` and run `make repository-check`; restore exact bytes rather than editing digests.   |
| Browser interaction unavailable | Check the host grants and [platform matrix](Tests/Conformance/README.md). Headless JavaScript is not a WebView. |
| Changing the build directory    | Set `CARGO_TARGET_DIR` for Cargo output. Reports still go under `build/conformance/`.                           |

## Loading the Cloudstream SDK

Production libraries do not embed SDK DEX files. For requests using
`useBundledSDK: true`, install the eight immutable files from
[Resources/Cloudstream](Resources/Cloudstream) once per process, in
[inventory order](Adapters/Cloudstream/SDK/inventory.json). The adapter
checks every SHA-256 before publishing the set. Rust hosts call
`cloudstream_adapter::operations::install_sdk`; C hosts call
[`cs_runtime_install_sdk`](Bridge/include/CloudstreamRuntime.h). Keep the bytes
alive for the process lifetime. Missing or modified resources fail closed.
The adapter's unit tests embed fixtures; library builds do not.

The examples and compatibility probe read `Resources/Cloudstream` relative to the
working directory. Set `CLOUDSTREAM_SDK_DIR` to that directory when running
from elsewhere. The library itself does not search the filesystem.

## Integrate or contribute

Run `make conformance` for the [host capability matrix](Tests/Conformance/README.md)
and offline checks. Reports are written to `build/conformance/`.

- [Host interface and platform checklist](Contracts/v1/README.md): required inputs, service grants, concurrency, callback ownership and porting work.
- [Machine-readable service contract](Contracts/v1/capabilities.json): transport, browser, environment, storage, resources and events.
- [Rust consumer](Bridge/examples/headless.rs) · [C header](Bridge/include/ExtensionRuntime.h) · [C consumer](Bridge/examples/contract.c).
- [Cloudstream v1 contract](Adapters/Cloudstream/Contracts/v1/README.md): schemas, operations and example request.
- [Architecture](ARCHITECTURE.md) · [Contributing](CONTRIBUTING.md) · [Apple host integration](Hosts/Apple/README.md).
- [Standalone compatibility tools](#published-package-compatibility-scan) · [Extraction audit](AUDIT.md).

Use [Tools/Compatibility](Tools/Compatibility/) to inspect extension packages
and report compatibility. Use [scripts](scripts/) to build, generate, export
and verify the runtime itself. Keep new commands with the task they serve,
regardless of the language they use.

## Ownership and capability policy

A host supplies verified package bytes and injects capabilities per invocation.
No network, browser, private directory or renderer is implicitly provided.
Private preferences belong to the consumer, not to the VM. Each invocation
creates a fresh VM; only immutable program data can be shared across calls.
The default execution policy and resource budgets are in [Core](Core/src/lib.rs).
Resource limits are not a security audit or process isolation. A consumer must
choose its trust model and isolation policy before running third-party code.

## License and provenance

Copyright (c) 2026 konotori.

Original runtime code is licensed under the [GNU General Public License, version 3 only](LICENSE) (`GPL-3.0-only`). Vendored code, SDK
resources and third-party test packages retain their own licenses. This
checkout includes compiled third-party artifacts, even when the native
library is built separately. Check [distribution requirements](CONTRIBUTING.md#distribution-review)
before publishing a source snapshot or binary.

- dexvm 0.2.1: https://github.com/tachibana-shin/dexvm , pinned commit `38d3438d7e36b5c2c17414029fd36b2d717eefcb`, Apache-2.0; vendored source and LICENSE under Vendor/dexvm. Transitive versions are locked in Cargo.lock. QuickJS uses the bindgen feature to generate missing Apple Simulator bindings.
- Cloudstream SDK and NiceHttp: see the [source records and conversion checks](Sources/README.md) and the [pinned artifact register](distribution.json). The Cloudstream SDK retains its [GPL-3.0 license](Adapters/Cloudstream/SDK/LICENSE).
- `catalog.cs3` is built from [CatalogFixture.java](Tests/Sources/CatalogFixture.java) with `bash scripts/build-isolation-fixture.sh --catalog`. It exercises the Apple bridge and a synthetic offline Home workload (20 shelves × 20 cards). Timings are not comparable to live providers.
- Keep published packages outside the checkout. Run `make diagnose PACKAGE=/absolute/path/to/extension.cs3` locally; do not commit the package or generated reports.
- RuntimeFixture.java is original test code. Its compiled DEX covers field shadowing, default primitive values, wide shifts, and an endless loop. Regenerate it and the original multidex fixture with `scripts/build-core-fixtures.sh` (javac --release 8 and D8 --min-api 26).

## Local interpreter modifications

Changed source files retain the upstream Apache license. Changes correct inherited field allocation and declaring-class lookup; primitive default initialization; double shifting of high-bit constants; long shifts with int distances; interface static-field lookup; expanded archive limits; and missing Java APIs for ConcurrentHashMap constructors, GregorianCalendar hierarchy/constructors, Void.TYPE, StringBuilder.setCharAt, enum constants, and reflective array allocation. The bridge adds bounded BitSet operations and explicit host-owned plugin registration hooks. Playback compatibility fixes cover genuine extractor registration/callbacks, Kotlin regex sequences and UTF-16 ranges, Java combining-mark regex blocks, Kotlin Base64 decoding, reversed byte arrays, cursor-based StringReader reads, typed array copies, ThreadLocal initialization, AtomicReference comparison, StringBuilder replacement/character-buffer appends, and delegated SecureRandom SPI calls. Successful extractor callbacks are retained when a later extractor fails; an operation with no usable callbacks still fails explicitly. Unsupported APIs fail; they are not replaced with fabricated catalog results.

## Verification

Run `make verify` for the portable checks, or `make verify-ios` on macOS
with Xcode for the additional Swift tests and host type checks. The latter
covers both in-process and isolated host exports. Simulator playback,
installation and live-provider tests belong to consuming applications and
are not run here. Never commit live request traces or signed URLs.

### Hostile extension regression suite

`Tests/Sources/SecurityFixture.java` contains original malicious plugins. They attempt endless JavaScript, excessive QuickJS memory, unbounded sleep, huge arrays/buffers, retained heap growth, native string/arithmetic growth, decompression bombs, and host filesystem/environment/process access. `scripts/build-security-fixtures.sh` regenerates the small `.cs3` packages using the existing javac/D8 toolchain. These packages are test resources only. Swift tests simulate a malicious repository download with valid size/hash metadata and exercise production installation and activation; no package is uploaded to a public repository. Rust tests additionally exercise deadlines, in-flight cancellation, encoded-value nesting, archive expansion, and 1,024 deterministic malformed DEX header mutations.

```sh
cargo test --locked --workspace --lib
```

Every app activation, including plugin settings, checks the installed fingerprint against the package snapshot used for execution. The digest can be reused only for the same immutable snapshot. Guest execution has a 60-second wall-clock deadline in addition to instruction/depth budgets; QuickJS has a 32 MiB heap, 256 KiB stack, and an interrupt handler. Native sleep observes cancellation/deadlines. Guest arrays, strings, and byte buffers are capped at 8 MiB; arena accounting limits charged guest allocation to 256 MiB and live objects to 400,000 for normal provider calls. Native payloads are charged to the objects that retain them. Resizing replaces the previous charge, and collection credits the full amount. Bounded scratch allocations use the host memory check at allocation time. Evaluation stays at 128 MiB / 200,000 objects. In iOS app playback, one VM shares its heap across guest jobs and overlaps up to eight broker requests. Initial playback can return its first supported link. Explicit source discovery and retries collect alternatives. The fallback resolver without a concurrent host transport uses separate workers. Those workers each retain a 128 MiB / 400,000-object limit, bounding four concurrent workers to 512 MiB of charged guest allocation. If every useful worker fails and a worker hits its allocation guard, the adapter joins and drops all workers before retrying the original request serially once with 256 MiB, preserving its original deadline. A working sibling prevents that retry. These are guest allocation budgets, not measured total process RSS. Each QuickJS engine reserves its maximum heap and retains charges for its cached script source until it clears the cache or is collected. Native Rhino realms share the VM’s live-byte budget and keep a 12 MiB limit per realm. The Rhino allocator credits frees and reallocations as they happen. Native string and arithmetic helpers bound obvious growth operations. ZIP expansion is checked against actual bytes, and guest decompression is capped at 8 MiB. DEX tables, member counts, method code units, and encoded-value recursion are checked before allocation.

The host is responsible for transport policy, including DNS and redirect
checks, package verification, cancellation and process isolation. A package
hash detects changes but does not authenticate a publisher. In-process
execution shares the host's address space. The optional Apple helper is
a separate deployment choice, not a guarantee of sandbox safety.

## Bundled library bytecode

`Adapters/Cloudstream/SDK/libraries.json` pins input coordinates, SHA-256 fingerprints, and class selection. `scripts/build-sdk-libraries.py` verifies local Gradle-cache inputs before D8 conversion. `Adapters/Cloudstream/SDK/inventory.json` pins the library order and SHA-256 of every DEX. Run `python3.14 scripts/sdk_inventory.py` after intentional inventory updates to regenerate both Rust and Swift bindings. The app bundles Gson 2.11.0, Jackson 2.13.1, Kotlin stdlib 2.3.21, selected coroutine support 1.9.0, Kotlin IO 0.9.1, NiceHttp 0.4.18, kotlinx-datetime 0.8.0, Kotlin cryptography 0.6.0, and Rhino 1.8.1. Gson, Jackson, Kotlin, datetime, and cryptography use Apache-2.0. NiceHttp uses GPL-3.0. License copies live under `Adapters/Cloudstream/SDK/Licenses`. Rhino's notices ship in `Resources/Cloudstream/Rhino-LICENSE.txt`, with [source for 1.8.1](https://github.com/mozilla/rhino/tree/Rhino1_8_1_Release). Java ServiceLoader mappings derive from actual META-INF/services declarations and execute declared constructors.

The stdlib DEX includes upstream classes except those already supplied by the VM's native bindings. `excludeClasses` records the intersection of VM-owned classes and the pinned JAR, with `preserveUpstreamClasses` retaining classes that the previous bundle already supplied. The probe reads the VM class and native method tables directly at build time. To rebuild the support libraries, set `ANDROID_HOME` to an Android SDK with
Build Tools 36.0.0 (Kotlin support) and 37.0.0 (other libraries). Populate
the Gradle cache with the pinned artifacts.
`ANDROID_SDK_ROOT` is also accepted. Use `--cache` and `--d8` to override
discovery. A single `--d8` override replaces both pinned versions. These tools
are not needed for normal builds. Use `make sdk-check` for a read-only comparison
of all seven dependency DEX files and service mappings. The [Cloudstream SDK
conversion](Sources/README.md#verify-both-dex-conversions) is separate.

To intentionally regenerate the dependency files from the repository root:

```sh
mkdir -p build
cargo run --locked -p cloudstream-runtime --bin runtime-probe -- --stdlib-native-classes > build/stdlib-natives.txt
python3.14 scripts/build-sdk-libraries.py --native-kotlin-inventory build/stdlib-natives.txt
python3.14 scripts/sdk_inventory.py
make repository-check
```

Use the compatibility scan to identify dependencies missing across repositories. Prefer a pinned upstream library shared by the app when several repositories need it. Each extension supplies its own classes and private dependencies.

The Kotlin support DEX includes upstream Kotlin IO 0.9.1 and selected compiler support classes for coroutine probes, mutable captures, enum entries, and unsigned arrays. The runtime exposes software P-256 key generation, PKCS#8 private keys, X.509 public keys, and SHA256withECDSA via RustCrypto P-256. Requests for unavailable KeyStore providers return the corresponding Java exception so guest fallback paths can run.

Additional interpreter changes cover Java collections/reflection, Kotlin lazy state, UUID construction, guest Iterable traversal, and garbage-collection rooting. Repeated collection must not duplicate free arena slots, and cached class objects remain rooted. Runtime tests verify those regressions. Unsupported extractor, Android WebView, and security/cryptography APIs can still prevent other sources from resolving. These bounds are not a hostile-bytecode security certification.

## Source settings adapters

Source settings are independent of the SwiftUI editor. `Adapters/Cloudstream/src/source_settings` composes adapter discovery and guest invocation; it does not identify individual extensions. Its registered `MainAPI` adapter provides base-URL editing and enable/disable for any successfully initialized provider. Its optional singleton collection contract exposes internal sources and discovers backup capability separately. Extension-specific rejection is checked before saving. `SourceAdapterFactory` and `SourceSettingsAdapter` allow additional runtime contracts without adding extension-name branches to the editor.

`Tests/Sources/GenericSettingsFixture.java` is original test code. `scripts/build-settings-fixture.sh` regenerates `Tests/Fixtures/extension-settings-fixture.dex` with existing javac/D8 tools. Simulator tests execute against the bundled Cloudstream SDK. The fixture covers registered providers and a source registry with a settings snapshot keyed by stable IDs. The guest owns its URL validation and backup limit.

Provider descriptors include the guest MainAPI `supportedTypes` set. The Swift adapter maps the SDK video types to movie, series, and live capabilities rather than assigning every extension the same kinds. Generic fixtures include a live-only provider.

Provider/source identities derive from class and name, with an occurrence discriminator for identical registrations. The application injects durable SwiftData identity bindings; the runtime factory never reads platform persistence directly. Reordering distinct registered providers keeps their source keys and application bindings stable.

## Extension management and generic preferences

Language selection, package enable/disable, installation, deletion, view state, and rendering belong to the consuming application. The runtime returns adapter descriptions, preference definitions, and semantic control trees; the consuming application supplies its renderer.

`Plugin.openSettings` executes unchanged in the Cloudstream adapter. AndroidX preference definitions remain supported. Resource XML, views, fragments, AlertDialog buttons and choices, text validation, checkboxes, RecyclerView binding/reordering, SDK selection helpers, and Toast messages produce a bounded semantic tree. SwiftUI is one consumer; the Rust adapter has no SwiftUI or iOS dependencies. Controls invoke the extension's original listeners. No extension names, keys, or URLs are used to discover controls.

Each interaction recreates a fresh VM from the screen's initial preferences and replays its actions (maximum 128). Only new actions' preference writes are merged into current package storage, preserving intervening host edits. Targets must still be visible, enabled, and match their control type and label. Trees are bounded to 1024 visible nodes, 256 KiB of text, 512 children per group, depth 20, and 4096 retained objects. Shared or cyclic view parents are rejected. The helper does not retain a VM between interactions. The SDK application context makes `CloudStreamApp.getKey`/`setKey` use the same package-scoped persistence as `SharedPreferences`.

`custom-settings.cs3` is an original Android fixture covering XML inflation, nested dialogs, validation, reset, persistence, choices, disabled controls, and replay isolation. Rebuild it with `bash Runtime/scripts/build-custom-settings-fixture.sh`; run the adapter tests with `cargo test --manifest-path Runtime/Cargo.toml -p cloudstream-adapter`. The app's `PluginInterfaceRuntimeTests` exercises the isolated helper and Swift wire models. These checks cover the implemented Android surfaces; they are not a claim that the complete Android UI framework is emulated.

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

Repository compatibility probes now accept `CLOUDSTREAM_PROBE_PLUGIN_CLASS`,
`CLOUDSTREAM_PROBE_QUERY`, `CLOUDSTREAM_PROBE_DETAILS`, and
`CLOUDSTREAM_PROBE_STREAMS` so packages are exercised through the same runtime.
Set `CLOUDSTREAM_PROBE_DESCRIBE=1` for registration only. Optional HTTP captures
and resolved stream output are local diagnostics and can contain sensitive URLs;
keep them outside published reports. Repository compatibility remains an adapter concern and must be established separately for each tested package.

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

### Published-package compatibility scan

[Public extension compatibility](.github/workflows/public-compatibility.yml)
runs Mondays at 04:17 UTC or manually on `main`. It checks the Cs-Karma and
Phisher98 catalogs independently of pull requests. The [per-extension reports](Tools/Compatibility/README.md#public-ci)
group missing APIs, identify new and updated packages and flag regressions
against the last successful run.

Run `make scan REPO=https://example.org/repo.json` or
`make diagnose PACKAGE=Tests/Fixtures/concurrent-lookup.cs3` for a dashboard,
ranked gaps and replayable cases. See the [extension troubleshooting guide](Tools/Compatibility/README.md)
for integrity checks, regression comparisons and limits.

From the standalone Runtime root, build the probe and pass it a saved catalog snapshot.

```sh
cargo build --locked -p cloudstream-runtime --bin runtime-probe
python3.14 Tools/Compatibility/compatibility_scan.py \
  --snapshot /path/to/snapshot \
  --output /path/to/playback-scan.json
```

For opt-in HTTPS screening, run `python3.14 Tools/Compatibility/screen-headless.py --help`.
Neither tool requires an Apple checkout. Only the consumer's
`scripts/scan-extension-compatibility.py` binds a live device runner. Headless
links and media prefixes are not proof of native playback.

The snapshot contains `catalog-index.json` keyed by package URL, a
`download-index.json` with package URL, SHA-256 and file name, and the archive
files in `packages/`. The report records the probe hash and links observations
to exact package bytes.

The probe runs production discovery, home and search in fresh VMs. It stops
each phase at the first request for HTTP or browser content. A missing class,
method or field before that point identifies a linkage gap in the tested path.
Successful registration qualifies a package for live validation.
When a parallel run hits a deadline before any external request, the scanner
retries that package serially. A repeated deadline leaves the result inconclusive.

For a maintained-package audit, pass `--maintained-source owner/repository` for each
repository verified as non-archived. Add `--android-reference` with the exact-package
linkage results from a current Android prerelease and `--require-current-android` to
exclude packages marked down in the catalog or missing references on that baseline.
`--android-api-jar` groups inherited methods by their Android declaration via `javap`.

Offline readiness only qualifies a package for live testing. Pass `--live-matrix cases.json`
and `--device SIMULATOR_UDID` to run selected packages through native playback. The
matrix is a JSON array with `sha256`, `extension` (catalog internal name), and `query`
for each case. Optional `catalog` and `media` default to `search` and `both`. Native
results only join when the installed package hash matches the snapshot. The report
keeps the title, platform, timestamp, and media evidence. A failed sample describes
that title and route at the time of the check.

Use `--android-playback cases.json --device SIMULATOR_UDID` to replay samples that
played on Android and require iOS playback. Each Android case records `sha256`,
`extension`, `title`, `android_version`, `observed_at`, `playback_time_advanced`
(set to `true`), and `media` (`both`, `audio`, or `video`). Provide `episode` as
`{"season": 1, "number": 1}` or `null` for standalone media. Optional `query` and
`catalog` choose the iOS catalog route. The command writes the report and exits
nonzero if any case lacks matching iOS evidence from the same package and sample
at or after the Android observation. Use `--simulator-report` or `--iphone-report`
with `--android-playback` to evaluate collected reports without a simulator run.

Alternatively, pass `--simulator-report` for an explicitly saved
`scripts/test-repository-compatibility.py --report` output, `--iphone-report` for a
native report copied from a physical iPhone, or `--evidence` for prior observations.
The native test records displayed video frames, decoded audio PCM frames and
playback clock advancement separately. It checks both media types by default.
On iOS 27, HLS PCM comes from the active player's sample buffer output.
If the initial stream lacks the required evidence, the test tries up to two
alternatives and records which attempt produced the reported evidence.
Set `CLOUDSTREAM_COMPAT_MEDIA=audio` or `video` to require one media type.
Set `CLOUDSTREAM_COMPAT_CATALOG=home` to choose a title from the provider's
home page, which also exercises providers without search.
The report includes the media required for each live test and counts video,
audio and clock evidence separately across the scanned packages. Missing PCM
observations can also indicate a platform limitation, such as HLS on iOS 26.
