# Working on Cloudstream Runtime

This directory is a standalone Rust workspace. It executes extension bytecode
and returns structured data. It is not a player, an extension repository or
an Apple application. **Fix the runtime, not the published extension.**

## Start here

1. Run `git status --short`, `git diff` and `git diff --cached` in this checkout.
   This may be a separate Git repository inside a consumer. Preserve existing
   edits and staging. Check the consumer's status separately if touching it.
2. Identify the first failing boundary using the table below. Read
   [ARCHITECTURE.md](docs/ARCHITECTURE.md) before moving responsibilities and
   [CONTRIBUTING.md](CONTRIBUTING.md) before changing contracts or dependencies.
   For setup see [README.md](README.md#run-without-an-app).
3. Reproduce the smallest failure. Add a focused regression test that fails for
   the intended reason. Fix the shared behavior, then test a second caller or
   provider that exercises the same path. Do not refactor unrelated code.
4. Run the relevant gates below. Check the final diff, including new files.
   Do not stage, commit, push, tag or publish unless requested.

All commands and paths below are relative to the runtime root. Use stable
Rust, Cargo with `--locked`, Python 3.14.x and Make. Do not require an app
checkout, developer-specific paths, signing identity, live provider, network
credentials or Apple SDK for portable tests. When embedded, also follow the
consumer's instructions for changes outside the runtime.

## Design and check dependency direction

Sketch the data shape, state owner and smallest caller interface before adding
a boundary. Remove obsolete paths first. If two fixes fail the same check, test
their shared assumption before trying a third. For contested changes use the
[design and review workflow](Tests/Architecture/README.md).

Run `make architecture-check` before and after a Rust boundary change. Pair
new [rules](Bridge/tests/architecture.rs) with a forbidden edge in the
[control workspace](Bridge/tests/architecture/controls.rs). Fix the dependency,
not the selector. Use `make architecture-report` to investigate coupling and
complexity, and `make check` for the combined manifest, host and Rust gate.

## Find the owner

Trace requests from host to bridge to adapter to core to VM. Trace results
back in the opposite direction. Fix the first incorrect value, not every
downstream symptom.

| Symptom or change                                                | Start here                                                                                                              | Keep out                                              |
| ---------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------- |
| Missing Java, Kotlin, Android or library behavior; DEX execution | `Vendor/dexvm/src/vm/native/` for shims, `Vendor/dexvm/src/vm/` for interpreter semantics                               | CS3 provider rules, app policy                        |
| VM creation, budgets, cancellation, program reuse                | `Core/src/execution.rs`, `Core/src/program_cache.rs`                                                                          | SDK classes, OS selection, UI                         |
| Package inspection, registration, missing symbols                | `Adapters/Cloudstream/src/package.rs`, `provider_discovery/`, `dependency_preflight/`                                   | Provider-specific exceptions                          |
| Operation dispatch, catalogs, episodes, streams, settings        | `Adapters/Cloudstream/src/`: `operation.rs`, `operations.rs`, `canonical.rs`, `catalog/`, `playback/`, `settings/` | Player selection, view state                          |
| Rust/C disagreement, callbacks, pending work                     | `Bridge/src/host.rs`, `Bridge/src/ffi_execute/`, `Bridge/src/pending/`, `Bridge/include/`                                                   | Reinterpreting adapter payloads                       |
| Host transport, lifecycle, browser and Swift binding             | `Hosts/Apple/`: `Contracts/`, `Execution/`, `Browser/`, `Cloudstream/`                                             | App models, credentials, renderer ownership           |
| Subtitle alignment and timing                                    | `Libraries/Media/Subtitles/`                                                                                                      | Provider identity, native playback                    |
| Scan, replay or reporting                                        | `Tools/Compatibility/`, `Bridge/src/bin/runtime-probe/`, `Tests/Conformance/`                                       | Changing execution semantics just to improve a report |

A new ecosystem implements `ExtensionAdapter` and registers in
`Bridge/src/adapters.rs`. A new platform implements the [host contract](Contracts/v1/README.md)
and provides services through composition. Start with [PORTING.md](docs/PORTING.md)
and [the reference host](Hosts/Reference/main.rs). Do not fork the VM per host.

## Diagnose an extension

Use [the scanner guide](Tools/Compatibility/README.md) for inputs and report
formats. Pick one starting command. Use a fresh output directory for each run.

```sh
# Original offline fixture; substitute an exact local CS3 when diagnosing a report.
make diagnose PACKAGE=Tests/Fixtures/concurrent-lookup.cs3 OUT=build/before

# Alternatively, scan every entry in a public repository manifest.
make scan REPO=https://example.org/repo.json OUT=build/catalog JOBS=4

# After the fix, replay the original snapshot, then compare the same bytes.
make regression-check CASES=build/before/cases.json
make diagnose PACKAGE=Tests/Fixtures/concurrent-lookup.cs3 BASELINE=build/before/scan.json
```

- Treat published repositories and packages as read-only. Verify catalog size
  and hash when present. Record the SHA-256, version, provider and phase.
  A version number is not an identity. Keep live packages outside the checkout.
  Never patch, rebuild, repackage
  or substitute an extension to make a check pass.
- Open `index.html`, then inspect `scan.json` for the first direct failure.
  Use `priorities.json` and `api.md` to find shared targets. Static references,
  placeholder inputs and failures after stubbed I/O are leads, not proof.
  Inspect every registered provider, not just the first one.
- **Missing class, method or field:** confirm owner, descriptor, inheritance,
  overload and feature flags. Distinguish a missing SDK library from a VM
  semantic gap. Check upstream API behavior without copying implementation.
  Do not add a dependency without approval or fabricate success with a stub.
- **HTTP or browser boundary:** offline execution deliberately stops here.
  Use a controlled replay or the consuming app's normal flow. Do not bypass
  network policy, change permissions or add provider-specific URL workarounds.
- **Rust succeeds but a binding fails:** compare the same fixture and normalized
  response at each boundary. Preserve order, nullability and opaque identifiers.
  A resolved link is not decoded media. A WebView opening is not a completed
  challenge; verify that the original request resumes.
- Keep package bytes, snapshots, private URLs and raw logs out of commits.
  Generated cases reference a local snapshot. Add an original, minimal test
  under the owning component for required CI. Keep live catalog downloads in
  the separate scheduled/manual workflow, never in merge or release gates.

## Invariants to protect

### Isolation and concurrency

- Support multiple extensions, providers and overlapping requests. Never fix
  races by globally serializing work, sharing a mutable VM or adding sleeps.
  Inject host services. Keep VM state, guest identities, script realms, callbacks
  and cancellation scoped to their invocation. Share only verified immutable
  inputs within the documented cache scope.
- Preserve both execution modes. Shipping iOS and tvOS use the shared in-process
  host; iOS also supports an isolated helper. Host selection belongs to the
  consumer. Keep helper-only memory and termination policy out of other hosts.
- Hold admission until execution drains. Cancellation must not cancel unrelated
  requests. Keep normal cancellation distinct from emergency helper termination.
  A late callback or old process generation must not retire a replacement.
- For scheduler, transport or lifetime changes, test overlapping calls, reverse
  completion order, cancellation with a surviving sibling, late completion and
  subsequent reuse. Measure peak memory on the affected host when resource
  policy changes. Report measurements as unavailable if not taken.

### Trust and ownership

- Treat archives, DEX, guest JSON and callback data as untrusted. Validate sizes,
  offsets and counts before allocating or inflating. Preserve deadlines, heap
  accounting, checksums, quotas, cancellation and explicit failure statuses.
  Never relax a limit solely to get a fixture through.
- Capabilities start denied. The host grants transport, browser and storage.
  Preserve redirect checks, ordered headers, cookie scope and absent versus
  empty bodies. Do not log secrets, signed URLs, private paths or raw payloads.
  See [SECURITY.md](SECURITY.md) for private reporting.
- At the C boundary validate pointers and lengths before forming slices.
  Document unsafe assumptions. Copy borrowed inputs before the callback returns.
  Never block submission. Complete each non-null ticket exactly once, including
  after cancellation; never complete a null one-way ticket. Free owned result
  strings exactly once with `er_runtime_string_free`. Follow the
  [driver protocol](Contracts/v1/README.md#driving-a-suspended-invocation).
- Preview events are optional and invocation-scoped. The final result is
  authoritative. Keep stream, subtitle and DRM metadata portable. Rendering,
  license acquisition and playback verification belong to the consumer.

## Change contracts at the source

Pre-release first-party callers move together. Prefer one current API over
aliases, migration shims or fallback paths for older first-party builds.
Update all affected Rust and C callers, Swift exports, schemas, fixtures,
examples and docs in the same change. Remove superseded paths. Keep ABI,
transport and adapter schema versions distinct; version breaking contracts
explicitly. This policy never relaxes compatibility with published extensions.
Revisit it before committing to a stable public interface.

| Authoritative input                                         | What to update or run                                                                                                             |
| ----------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------- |
| [Native records](Contracts/v1/native.json)                  | `python3.14 scripts/generate-native.py`                                                                                           |
| [Transport limits](Contracts/v1/transport.rs)               | `python3.14 scripts/generate-transport.py`                                                                                        |
| [Capabilities](Contracts/v1/capabilities.json)              | Update host grants, wire handlers and capability tests together                                                                   |
| [CS3 contract](Adapters/Cloudstream/Contracts/v1/README.md) | Update adapter parsing, canonical output, Swift bindings and conformance vectors                                                  |
| [Apple exports](Hosts/Apple/README.md)                      | Edit canonical `Hosts/Apple/` sources; check `scripts/apple_exports.py` and the adapter's `host.json`                             |
| [SDK inventory](Adapters/Cloudstream/SDK/inventory.json)    | After an intentional reviewed SDK change, run `python3.14 scripts/sdk_inventory.py` and inspect generated Rust and Swift bindings |

Never edit staged exports, generated bindings, `target/` or `build/` as source.
Run both contract generators with `--check` to detect drift without rewriting.
Do not hand-edit `Cargo.lock`. Preserve vendored notices and upstream provenance.
For SDK work follow [the pinned build process](README.md#bundled-library-bytecode).
Verify JAR hashes, class selection, D8 versions, service mappings, license
inventory and [distribution records](distribution.json). Never refresh hashes
just to silence a mismatch.

## Verify the change

Start with the cheapest relevant check. For example:

```sh
cargo test --locked -p cloudstream-runtime --lib cancellation_retires_only_own_tickets
cargo test --locked -p cloudstream-adapter --lib overlapping_calls_share_only_matching_prepared_packages
python3.14 -m unittest discover -s Tests -p 'test_extension_audit.py'
```

Confirm filtered tests actually ran. Then apply the relevant gates:

| Change                                          | Required evidence                                                                                                                      |
| ----------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------- |
| Documentation, links, metadata                  | `make repository-check`; inspect examples and local paths                                                                              |
| Python tooling or runtime behavior              | `make test`; for portable code run `make verify` before handoff                                                                        |
| VM feature gates                                | Also `cargo check --locked -p dexvm --no-default-features --lib`                                                                       |
| ABI, callbacks, capabilities or normalized data | `make conformance`; compare Rust, C and applicable binding results                                                                     |
| Apple exports or host execution                 | `make verify-ios` on macOS with Xcode; it includes portable verification. Exercise lifecycle behavior on the affected host when needed |
| Android portability                             | `make check-android` with the NDK and Rust target; this is not Android app parity                                                      |
| SDK or bundled notices                          | `make sdk-check` with pinned inputs and Android Build Tools, plus `make repository-check`                                              |
| Dependencies, workflows or release              | `make security-check`; follow [READINESS.md](docs/READINESS.md) and [RELEASING.md](docs/RELEASING.md) on a clean standalone candidate            |

Treat upstream Cloudstream Android as a behavioral reference, not an architectural reference. Consult it when necessary to establish compatibility. Never copy its implementation, architecture, naming conventions or internal abstractions. Implement independently using idiomatic Rust and the runtime's existing architectural boundaries.


Use Rust tests alongside their owner, Python `unittest` under `Tests/` and
Swift Testing under `Tests/Apple/`. Keep portable fixtures offline and
deterministic. If a conformance test moves, update its exact name in
[the scenario map](Tests/Conformance/Scenarios/cases.json). Do not delete,
ignore or weaken checks to obtain a pass.

[Platform profiles](Tests/Conformance/platforms.json) declare support, not
measurements. Follow [the evidence format](Tests/Conformance/README.md).
Use `make platform-report REQUIRE_EVIDENCE=1 EVIDENCE=/path/to/native.json`
only with real host observations. Never relabel a regression as a limitation.

## Handoff

Run `git diff --check` and inspect `git status --short` in each affected
checkout. Summarize the cause, changed boundary, commands and observed results.
Separate passed, failed, unsupported and blocked checks. Name missing prerequisites
and untested hosts. For live checks include the package fingerprint, provider,
platform, sample and observed behavior, without sensitive data. Never claim
device playback, source equivalence or publication readiness from offline tests.
