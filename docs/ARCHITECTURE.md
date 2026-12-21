# Runtime architecture

The repository is the distribution unit. The six [capability groups](../Contracts/v1/capabilities.json)
are a vocabulary, not six frameworks. The portable core and adapters contain no Swift
sources or OS selection. C and Rust hosts explicitly supply guest device
traits independently of the build machine.

Apple source exports, including the Swift CS3 models, live in `Hosts/Apple`.
The vendor interpreter keeps native crypto, system randomness, timezone and graphics
bindings in `Vendor/dexvm/src/vm/platform`. These backends are compile-time
implementations, not a promise of identical algorithm or rendering support on
every OS. In particular Apple text rendering, JPEG and legacy cipher acceleration
are not portable replacements for unsupported guest features.

Its Cargo manifests, lockfile, vendored interpreter, SDK assets, test fixtures, Swift exports, generators, and licenses resolve without the consuming application checkout.

| Owner                             | Responsibilities                                                                                                                       | Dependencies                                                                                                  |
| --------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------- |
| `Core/`                           | Fresh VM creation, execution budgets, request admission and retry policy, denied capabilities, adapter interface and explicit dispatch | Vendored interpreter                                                                                          |
| `Adapters/Cloudstream/src/`       | CS3 inspection, registration, SDK native methods, settings, provider operations and canonical results/events                           | Core and interpreter                                                                                          |
| `Hosts/Apple/Execution/`             | Package snapshots, prioritized cancellable admission, execution contract, transport submissions and event dispatch                     | Generic contracts and injected broker                                                                         |
| `Hosts/Apple/Browser/`            | iOS WebKit page, navigation policy, interception and scoped session reservations                                                       | Injected URL policy and consumer dialog model; profile storage, proxy and presentation belong to the consumer |
| `Hosts/Apple/Execution/InProcess/`          | Bounded admission and injected async operation handler for consumers without a helper target                                           | Generic contracts and injected HTTP broker                                                                    |
| `Hosts/Apple/Cloudstream/Execution/` | Bindings for Rust archive inspection and execution shared by Apple hosts                                                               | Generic contracts and C headers                                                                               |
| [Host v1](../Contracts/v1/README.md) | Portable invocation, capability policy and ownership contract                                                                          | No Apple SDK or consumer dependency                                                                           |
| [Native host](../Bridge/src/host.rs) | Shared input limits, adapter dispatch and contract discovery                                                                           | Core capabilities and compiled adapters                                                                       |
| `Bridge/`                         | C pointer validation, callback conversion, panic containment and JSON buffer allocation                                                | Core and compiled adapters                                                                                    |
| `Hosts/Apple/Contracts/`          | Versioned requests, callback wire types, split HTTP replies, bounded packets and reply failures                                        | Foundation                                                                                                    |
| `Hosts/Apple/Execution/Isolated/`                | Isolated-only transport packets and memory policy                                                                                      | XPC and Darwin                                                                                                |
| `Hosts/Apple/Execution/Isolated/Client/`         | Admission, cancellation, helper discovery, confirmed process teardown, request lifetime and HTTP forwarding                            | Contracts and injected host configuration/broker                                                              |
| `Hosts/Apple/Execution/Isolated/Helper/`         | Helper lifecycle, watchdog and injected operation handler                                                                              | Contracts and ExtensionFoundation                                                                             |
| `Hosts/Apple/Cloudstream/Execution/Isolated/`    | Isolated helper network and memory policy                                                                                              | Shared adapter handler and XPC                                                                                |
| `Resources/Cloudstream/`          | Pinned SDK and support library bytecode, plus bundled license notices                                                                  | No application resource paths                                                                                 |
| `Adapters/Cloudstream/SDK/`       | SDK provenance, dependency manifest and license notices                                                                                | No application resource paths                                                                                 |
| `Tests/`, `scripts/`              | Original fixtures, generators, boundary checks and standalone verification/builds                                                      | Tools supplied by the host developer                                                                          |

See [PORTING.md](PORTING.md) for binding, host, conformance and media responsibilities.

## Execution path

```mermaid
flowchart LR
    Consumer[Consumer services and models] --> Binding[Language binding or worker]
    Binding --> ABI[C ABI]
    ABI --> Invoke[Native invocation]
    Rust[Rust consumer] --> Invoke
    Invoke --> Adapter[Selected adapter]
    Adapter --> Core[Execution core]
    Core --> VM[Interpreter]
    Adapter -. scoped callbacks .-> Services[Host capabilities]
```

The generic API knows nothing about providers, UI, platform bundles or helper
processes. Rust and C use the same invocation validator and adapter dispatch.
The bridge validates pointer lengths before constructing slices. A new platform
implements the [host contract](../Contracts/v1/README.md); a new ecosystem
implements `ExtensionAdapter` and registers its dispatch and contract in
`Bridge/src/adapters.rs`. Neither requires changes to the interpreter for
platform policy. [Cloudstream v1](../Adapters/Cloudstream/Contracts/v1/README.md)
owns its wire vocabulary. Swift models are one binding, not the specification.

### Invocation ownership

- Core binds host callbacks and execution limits to a fresh VM, maps VM faults,
  and owns the thread-affine resumable driver. The bridge binds native results,
  C buffers and callbacks; it does not allocate coroutine stacks or handle yields.
- Catalog and stream execution borrow a guest with read-only provider handles
  and GC roots. Source adapters instead borrow the VM, immutable provider order
  and mutable enablement. Neither receives the full runtime or replay state.
- The Cloudstream adapter opens an invocation session before dispatch. It checks
  provider identity before applying transient source overrides. Discovery and
  settings use the same registration reader; only activation combines their results.
- Playback decides between a single guest lookup and independent source workers.
  A race consumes the coordinator session before launching workers. Workers and
  the serial fallback inherit the original absolute deadline. Settings removes
  transient overrides before returning preference changes to the host.

## Apple exports

See the [Apple integration guide](../Hosts/Apple/README.md). The following describes
the first consumer, not prerequisites for running the runtime.

`scripts/apple_exports.py` selects `apple-in-process`, `ios-isolated-client` and
`ios-isolated-helper` from the generic sources and the selected adapter manifest.
Consumers own the build destinations. Put each resource record outside target
folders. The exporter only retires entries from a previous record whose bytes
still match. Reserve generated mode for dedicated staging directories.

`Adapters/Cloudstream/Contracts` owns the CS3 wire schema. The consumer maps it to
its own models. The adapter supplies a synthetic guest identity per VM and receives
a storage root from composition. A nil root disables the private file path. The
isolated helper resolves its own sandbox root; no consumer path crosses XPC.

## Apple hosts

Both shipping apps use `InProcessRuntimeClient` with an injected
`CloudstreamRuntimeExecution` handler. The optional iOS helper uses that same handler
through its XPC broker. The generic in-process host knows no SDK operations,
native ABI symbols, app models, or rendering framework. At first use the apps size the
shared native pool from active processors (leave one free, minimum one worker)
and physical RAM (two workers below 5 GiB, three at 5–6 GiB, four above).
The lower limit wins. Each worker supports two 8 MiB stacks. Both the app's
host admission and shared cancellable submission gate use this slot count.
The isolated helper retains two workers and four stacks, with separate client
admission. Both modes preserve host request priority.
Excess work waits asynchronously rather than relying on a lane dequeuing work during
a burst. A running invocation holds both permits until its VM returns, including
when cancellation stops its broker. Archive inspection does not use a VM slot.
This host shares its consumer's process. It relies on interpreter execution
budgets and bounded callbacks to stop a guest.

## Adapter operations and previews

Swift consumers encode `CS3Request` with `CS3Operation`; `CS3DetailScope`
maps metadata and season requests to the existing page field. Rust validates
the operation with `Operation::parse` before dispatch. The generic host
does not interpret these fields. Compatibility probes and manual settings
use the native host invocation result, including structured failures; direct
VM tools and symbolic preflight remain separate.

The adapter normalizes paging, ratings, episode variants, stream metadata and subtitle ownership before the host boundary. The adapter indexes advertised DRM alternatives per stream invocation for both direct and scheduled HTTP. Hosts retain rendering, credential scoping and delivery selection. See [normalized media](PORTING.md#consuming-normalized-media).

Home, details and link previews use the optional invocation-scoped
`HostCapabilities.events` sink. A Rust host can receive these updates without
granting browser access. C hosts receive one-way `runtimeEvent` submissions
with a null ticket. Swift routes these separately from HTTP requests.
The returned response is authoritative whether or not a sink is installed.

## Host lifecycle events

The iOS client waits for process interruption events through per-waiter exit
subscriptions. Cancellation removes only that waiter. A new process lifetime
requires confirmed exit. When XPC reports a broken session first, the host
gives the exit notification time to arrive before opening a shutdown session.
Registration discovery observes the system
`AppExtensionPoint.Monitor` with a single deadline. Only
`Hosts/Apple/Execution/Isolated/Client/RuntimeHelperDiscovery.swift` may import Observation for this
system API; runtime exports continue to reject rendering and app-persistence
frameworks. No UI state or renderer is owned by the runtime.

## Consumer ownership

In the current application, `Cloudstream/Data/Adapters/Cloudstream` maps adapter responses to Domain models. `Cloudstream/Data/Network/Services/RuntimeNetworkExchange.swift` supplies the HTTP broker. Package management, persistence, business protocols, view state, and rendering remain application-owned; `AppContainer` composes them.

The client receives `RuntimeHostConfiguration` with an extension point and helper bundle identifier, plus a `RuntimeHTTPBroker`. It never resolves the consumer's bundle or creates its networking service. The helper receives a `RuntimeHostExecuting` implementation. Its transport accepts any operation identifier without interpreting provider operations. The adapter's `host.json` selects its Swift files and execution factory; the export generator supplies consumer-specific extension binding metadata.

Process creation is supplied through `RuntimeHelperLaunching`, with a system implementation by default. Admission includes pending launch and confirmed teardown, even after cancellation. Operation handlers return bytes; the generic helper constructs transport replies, records its own process ID, and enforces response limits. HTTP broker responses are bounded before XPC forwarding.

Both hosts admit queued playback ahead of browsing and background work, with
FIFO order within a priority. The iOS client admits two independent sessions in
one helper identity; the helper also enforces two execution slots. Cancellation
reaches only that session's interpreter and HTTP broker. The final session retires
the process, and new lifetimes wait for confirmed exit. Exit tokens associate
leases with their process generation so late cleanup cannot retire a replacement.
A guest that fails to drain within two seconds escalates to process termination;
that emergency recovery also fails sibling sessions.

Swift exports compile into the consumer's existing app/helper targets. They are not separate Swift modules in this integration. Independent type checking and source dependency gates enforce their boundaries without adding a Swift package. Generated destinations are ignored; edits belong in the canonical files here.

## Execution contracts

`ExtensionAdapter` identifies and executes an ecosystem contract. `Core::invoke` receives an explicit registry from the caller and rejects unknown or duplicate identifiers. Core tests invoke an unrelated fixture adapter and execute original DEX bytecode without the Cloudstream SDK. New SDK contracts belong under `Adapters/`, and their implementations are composed into the bridge/host rather than added to core execution policy.

The `ExtensionRuntime` module exposes a [single resumable C driver](../Contracts/v1/README.md#driving-a-suspended-invocation)
with manual, bounded executor and synchronous entry points. The host selects the adapter separately from guest
JSON and frees owned results with `er_runtime_string_free`. The bridge composes
the Cloudstream adapter. The `CloudstreamRuntime` module adds package inspection
and primitive evaluation. New adapters must be compiled into the composition root.

`Bridge/src/adapters.rs` owns that composition. The generic boundary forwards operation payloads unchanged; adapters own request parsing and validation. The interpreter accepts native registrations only per context, so loading one host contract cannot change another invocation's natives.

Transport version 1 carries bounded byte packages, libraries, operation data and responses. Unknown transport versions fail before helper startup. Operation identifiers are capped at 128 UTF-8 bytes. The generic boundary permits 16 libraries, each at most 32 MiB and at most 64 MiB combined. For `useBundledSDK`, the Apple host maps verified SDK files from its bundle and installs them once per process; the native library does not embed those files. Packages are capped at 64 MiB, operation JSON at 1 MiB, and helper responses at 16 MiB. Unsupported adapter schemas and operations fail explicitly.

Each invocation owns its VM on its worker thread and receives an explicit
cancellation callback through the generic execution contract and C ABI. Host callbacks may be shared, but contexts are not shared between threads. Capabilities start denied; persistence remains host-owned. The Apple Cloudstream adapter derives a package-private `getFilesDir()` directory from the host's installation identity. It authorizes that directory through the trusted C entry point, with an 8 MiB data quota and at most 256 entries. The standalone probe uses a disposable directory. App cancellation, confirmed process teardown, the helper watchdog, interpreter deadlines, and bounded HTTP forwarding remain intact. These are resource controls, not a claim of a complete hostile-bytecode audit.

Package preparation indexes ZIP resources and inflates bytecode one entry at a
time. Resource reads establish allocation headroom before inflating the selected
entry and verify its ZIP checksum. Small Android resource tables are parsed on
demand and reused only within the VM. Overlapping invocations on the same host
share immutable prepared bytecode and archive indexes for each verified package.
A host owns its program cache. Only the immutable bundled SDK is shared across
independent hosts. Retention
is limited to 8 MiB of retained archive and owned DEX payloads, excluding the
shared SDK. This cache charge is independent of the allocation checks and is the
same for borrowed bytes or a matching snapshot. Pressure-limited workers do not
retain programs after use. A bounded
weak index reuses a live verified snapshot only for identical bytes. Releasing
the last owner permits eviction; a changed buffer cannot reuse a digest. The guest
scheduler prefers work needed by active calls and reduces new HTTP overlap when
the helper reports low allocation headroom, without recording an allocation
failure merely for reducing concurrency.

Cloudstream provider operations run under the invocation deadline, cancellation,
and memory checks. The DEX host can run sealed Rhino script scopes through the
bundled QuickJS engine when the guest uses the supported script-host API. The
realm belongs to its invocation. A capped native allocator checks actual growth
against process headroom. Guest callbacks keep their existing Java and Kotlin
implementations.

## Verify and integrate

From the standalone checkout run `make verify` (Rust) or `make verify-ios` (Rust and iOS exports). These commands copy only this directory to a temporary checkout, run export/boundary regression tests, check minimal interpreter features, and test the core independently before the complete workspace (including vendor tests). The iOS check exports both the Cloudstream integration and an unrelated echo handler, then type-checks client/helper sources without any Cloudstream host definitions for the latter. No consumer sources participate. See [README](../README.md) for host export/build commands.

The current application's root scripts stage canonical sources/assets and select build outputs. The runtime-owned scripts accept explicit paths and host metadata. A consumer can use a Git subtree, submodule or vendored checkout without changing runtime source.

The root [GNU GPL version 3 only](../LICENSE) covers original code. Vendored interpreter and bundled SDK notices retain their respective licenses and provenance under their owning directories.

## Optional subtitle synchronization

[Libraries/Media/Subtitles](../Libraries/Media/Subtitles/) owns subtitle parsing and clock correction.
It depends on neither Core nor the extension adapter. The native bridge can link
it with the `subtitles` feature, or a player can link it alone. Audio extraction,
speech recognition, reference selection, manual offsets and rendering stay with
the player. The [Swift binding](../Hosts/Apple/Media/) only adapts value types and
cancellation; the extension host does not need access to the player.
