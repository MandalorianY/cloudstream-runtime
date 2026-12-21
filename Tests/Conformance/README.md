# Host conformance

After [test setup](../../CONTRIBUTING.md#build-and-test), run `make conformance`
at the runtime root. It checks generated contracts, maps
[each category](Scenarios/cases.json) to exact Rust test names, runs the offline
reference consumer, then builds and runs a native C consumer. A renamed, skipped
or failed test fails the gate. These are shared checks, not a platform certification.

Use `make conformance HOST_PROBE=/absolute/path/to/probe` to replace the Rust
category tests with a binding's observations. The probe runs at the runtime root
and receives one JSON object on stdin: [host inputs](Fixtures/host.json) plus
[network inputs](Fixtures/network.json) under `http`. Return one JSON object on
stdout; use stderr for diagnostics. No network access or live packages are needed.

- Inspect the package, hash its original bytes, register with the bundled SDK
  and return the provider count. Mock fixture.example/source/0/N (N = 0…7)
  with status 200+N and one byte N+1. Reject other destinations.
- For catalog, episodes, streams and DRM decode the adapter's normalized value.
  Report the search page, ordered episode array, subtitle array, and first link's
  type and UUID, respectively. DRM here means metadata, not license acquisition.
- Return one decision per redirect pair and browser-active/explicit-cookie pair.
  Decode each byte vector using the supplied charset. Apply the suggested identity
  to ordered header pairs. For cookie reads report whether the set cookie applies.
- Drive the browser queue in order; destroy discards pending callbacks. Return
  delivered events and remaining session count. Merge settings by changed key
  against current storage and read them back.
- For cancellation, count pending requests and deliveries after a late completion.
  For concurrency, use separate provider scopes; return each scope's response.

The runner compares observations to [host](Expected/host.json) and
[transport](Expected/network.json) expectations. Missing groups are unsupported
and fail the full gate. Test native playback and real browser behavior separately.

## Real binding comparison

The native smoke check also sends [one invocation batch](Scenarios/invocations.json)
through the Rust reference executable and, on macOS, the production Apple
`CloudstreamRuntimeExecution` binding linked to the built static library.
Both use the exact same fixture bytes, requests and offline transport rules.
The driver checks expected success/error codes and compares every returned JSON
field, preserving array order. The batch covers registration, catalog calls,
stream resolution, settings, cancellation, rejection and subsequent recovery.
It also checks that Details and Season Details satisfy their published required
fields; equal golden output across hosts is not sufficient.
These fixtures do not exercise a live WebView, protected playback or an
isolated helper. The 11 category checks and the binding batch are separate gates.

The binding check runs VM invocations and, separately, populated SDK captures
from `Fixtures/media.json`. The Rust reference calls the adapter directly.
Apple calls the C replay entry point and decodes the resulting Swift models.
Both compare to the fixture expectations. These cases test callback semantics
without network access; they do not prove video decoding or license acquisition.

## Platform capability reports

The runtime must remain usable in-process and through an isolated helper.
These are execution contracts, not player choices. The iOS host supplies both
modes; tvOS currently supplies only in-process execution. The offline gate
checks the exported sources for both paths, not device execution. Stream,
subtitle and DRM metadata stay in scope; player decoding belongs to the app.

Each profile lists its required capabilities. Removing an implementation fails
the declaration check. Use `REQUIRE_EVIDENCE=1` for a release check: missing
measurements for any required capability fail even without a baseline.
For each mode, run a fixture through the selected host and identify the
executing process. For `challenges`, record a controlled browser interaction
that completes and resumes the original request. Opening a WebView is not
success, nor does one passing fixture guarantee every website will work.

Run from the runtime root. Both targets regenerate `build/conformance/report.md`
and `report.json`; `platform-report` omits the separate C/Apple binding smoke test.

```sh
make platform-report
make platform-report REQUIRE_EVIDENCE=1 EVIDENCE=/path/to/native.json
make conformance SCAN=/path/to/compatibility-scan.json
make platform-report EVIDENCE=/path/to/native.json BASELINE=/path/to/previous-report.json
make platform-report PLATFORM=tvos HOST_PROBE=/path/to/probe
```

[Platform profiles](platforms.json) describe host configurations, not OS-wide
certifications. Add a profile by classifying every capability exactly once.
Use `implemented` for available code, `missing` for unwired features, `limited`
for platform restrictions and `not_applicable` for features outside the host's
purpose. Give each unavailable feature a reason. The offline reference
executable verifies DEX and in-process execution only. An offline browser
queue pass never establishes WebView availability.

Supply current measurements from trusted native tests with `EVIDENCE`.
For example, the input shape is:

```json
{
  "ios": {"webview": {"status": "passed", "evidence": "Simulator run ID and navigation assertion"}},
  "tvos": {"http": {"status": "failed", "evidence": "Device run ID and HTTP transport failure"}}
}
```

A host probe can instead add a top-level `capabilities` object containing its
own inner measurement map alongside the 11 required offline groups. Specify
`PLATFORM` for that probe. Do not duplicate measurements. Omitted observations
remain unverified. Only submit evidence from the named host, not from a shared
binding. A failed measurement fails the gate; intentional gaps do not.
A previous report as `BASELINE` also fails on lost verification, including
missing evidence. Use comparable runs. Portable CI compares declarations
against the base revision, runs offline checks and uploads both reports.
It cannot detect device-only regressions without native evidence.

`SCAN` accepts the JSON output of the existing compatibility scanner. The
report flags HTTP and browser content attempts by package fingerprint,
provider index and phase on hosts without the corresponding capability.
Session setup alone is not navigation. Risks are not proof that the entire
extension needs an interactive challenge or lacks a fallback.
