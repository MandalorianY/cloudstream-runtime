# Diagnosing a Cloudstream extension

Run these commands from the standalone runtime root. Cargo builds the locked
probe. The scanner never edits a CS3. Use a public HTTPS repository manifest
(not a web page) or a local package. Use only inputs you intend to run:
the probe runs guest bytecode in a local subprocess, not a security sandbox.

```sh
make scan REPO=https://example.org/repo.json OUT=build/before JOBS=4
make diagnose PACKAGE=Tests/Fixtures/concurrent-lookup.cs3 OUT=build/single
make regression-check CASES=build/single/cases.json
```

Omit `OUT` to create a fresh directory under `build/compatibility/`. An explicit
directory must not exist. Keep snapshots private: catalog URLs can contain
sensitive parameters. Do not commit downloaded packages or raw reports.
Only the repository fetch goes online for extension data. The guest runs
offline; Cargo may fetch missing build dependencies.

The downloader accepts up to 16 lists and 4,096 entries, uses 1–8 workers,
checks public HTTPS destinations at each redirect and limits packages to
64 MiB each and 1 GiB total on disk. A supplied file size or SHA-256 must
match before probing. A local digest alone does not establish authenticity.
A download failure is recorded in `snapshot/download-index.json` and fails the
command; successfully verified packages are still scanned. Duplicate bytes
are probed once. No successful download means no dashboard.

## Resolve explicit samples without an emulator

Build the standalone probe once, then use a pinned local snapshot. Commands
below are from the Runtime directory. Each selected digest needs an exact
provider name and either a known title or explicit `null` for the first usable
Home card. A title never falls back to Home; an explicit Home sample never
falls back to Search. One title or Home sample per provider per run.

```sh
cargo build --locked -p cloudstream-runtime --bin runtime-probe
printf '{"%s":{"Exact Provider Name":"Known Authorized Title"}}\n' "$SHA256" > queries.json
python3.14 Tools/Compatibility/screen-headless.py --resolve-only \
  --snapshot /path/to/snapshot --probe target/debug/runtime-probe \
  --digest "$SHA256" --queries queries.json --output resolution.json \
  --allow-host catalog.example.org
```

For a Home-only provider, use `{"full-sha256":{"Exact Provider Name":null}}`.
For a completely offline run, replace all `--allow-host` flags with
`--replay-dir /path/to/fixtures`; the probe requires `<sha256>.json` for every
selected package, with no network fallback. The host allowlist is repeatable and
matches exact public HTTPS hostnames, including redirects. Use only inputs and
origins authorized for discovery and source resolution. The guest may request
these hosts in its normal resolver logic; a resolver run makes no additional
media-prefix requests. The probe isn't an OS sandbox for untrusted packages.

The JSON records package version and hash, the selected provider/title or
Home card, season and episode when available, the failing stage or
`resolution.status=resolved`, and the number of normalized sources returned by
the Runtime. It does not expose media URLs, headers or credentials. Series use
the first valid episode with season 1 episode 1 preferred; check the reported
episode before making a comparison. For an exact episode, replace the title
string in `--queries` with the same case used by the playback screen:
`{"targetTitle":"Series","targetEpisode":{"season":1,"number":1}}`.
`variant` may be `Subbed` or `Dubbed`. A target needs one playable payload
with the supplied episode number and season (an omitted season means 1).
Display-only numbers and ambiguous variants do not count. `episode_not_found`
means the returned Details did not identify a unique matching episode; the
probe never substitutes another episode or treats this as a Runtime error.
Unknown packages or missing inputs fail
before dispatch. Unknown/ambiguous provider names stop that package after
discovery. Exit 0 means every requested sample resolved sources, exit 1 means
one or more did not, and exit 2 means invalid input. Keep fixtures and reports
private; they can still contain provider names and titles.

`media_prefix=not_sampled` and `decoded=not_tested` are intentional in this mode.
The separate opt-in HTTPS screen can recognise a bounded media prefix, not
decode it. To test real video frames and PCM on an **owned local sample**:

```sh
python3.14 Tools/Compatibility/verify-local-media.py /path/to/owned.mp4
```

That check accepts self-contained MP4/MOV, Matroska/WebM and WAV with an
installed FFmpeg supporting the `fd:` protocol. It does not access providers
or decode remote HLS, and it does not prove native iOS playback. Native
rendering, audio behavior, subtitles, settings and browser flows still need
their respective host checks.

## Use Docker without a local Rust or Python install

Build from the standalone Runtime root. The final image contains the release
probe, verified SDK inputs, Python and FFmpeg, not the Rust compiler. No
extension catalog or third-party packages are added to the image.

```sh
docker build -t cloudstream-runtime -f Tools/Compatibility/Dockerfile .
docker run --rm --network none cloudstream-runtime
```

Mount only the input directory you need. Start with a trusted `.cs3` named
`sample.cs3` in your current directory and a fresh output directory.
The scanner runs a temporary copy of the bundled probe, so only this step
needs an executable `/tmp` mount:

```sh
mkdir -p results
docker run --rm --network none --read-only --cap-drop ALL \
  --security-opt no-new-privileges --tmpfs /tmp:rw,nosuid,nodev,size=128m,exec \
  --user "$(id -u):$(id -g)" -v "$PWD/sample.cs3:/input/sample.cs3:ro" \
  -v "$PWD/results:/out" -e PACKAGE=/input/sample.cs3 -e OUT=/out/audit \
  cloudstream-runtime python3.14 Tools/Compatibility/extension_audit.py \
  diagnose --probe /usr/local/bin/runtime-probe
```

Open `results/audit/index.html` for the package's providers and observed
operations. `results/audit/snapshot/download-index.json` contains its full
SHA-256. For resolution, put a `queries.json` in the same directory as the
CS3 using the format above. Set `SHA256` to that full digest and substitute
the exact authorized hostnames for your provider:

```sh
docker run --rm --read-only --cap-drop ALL \
  --security-opt no-new-privileges --tmpfs /tmp:rw,nosuid,nodev,size=128m \
  --user "$(id -u):$(id -g)" -v "$PWD/queries.json:/input/queries.json:ro" \
  -v "$PWD/results:/out" \
  cloudstream-runtime python3.14 Tools/Compatibility/screen-headless.py \
  --resolve-only --snapshot /out/audit/snapshot --probe /usr/local/bin/runtime-probe \
  --digest "$SHA256" --queries /input/queries.json --output /out/resolution.json \
  --allow-host catalog.example.org
```

For offline resolution, add `--network none`, mount your replay directory
read-only and replace `--allow-host ...` with `--replay-dir /input/replay`.
The online command reports sources, not decoded playback. To run the existing
bounded media-prefix check on the links the provider actually returns, replace
`--resolve-only` with `--audit /out/audit/scan.json` and keep the exact host
allowlist, including the authorized media hosts. This is a reachability check
on resolved media, not a decode test.

To check a self-contained sample you own or are authorized to test, mount it
separately:

```sh
docker run --rm --network none --read-only --cap-drop ALL \
  --security-opt no-new-privileges \
  -v "$PWD/sample.mp4:/input/sample.mp4:ro" \
  cloudstream-runtime python3.14 Tools/Compatibility/verify-local-media.py \
  /input/sample.mp4
```

This checks for decoded frames, audio and advancing timestamps. It does not
automatically fetch the resolved stream, open a player, or provide WebView,
login, DRM or native iOS playback. Do not mount credentials or a Docker socket.

### Batch and resume local fixtures

Put the approved full lowercase SHA-256 digests in `sample-shas.txt`, one
per line, and provide exactly those packages in `queries.json`. Use a separate
batch for each live host scope; do not combine unrelated authorizations.

```sh
python3.14 Tools/Compatibility/screen-headless.py --resolve-only \
  --snapshot /path/to/snapshot --probe target/debug/runtime-probe \
  --digest-file sample-shas.txt --queries queries.json --jobs 3 \
  --replay-dir /path/to/fixtures --output batch.json
```

For the same local replay after an interruption, replace `--output batch.json`
with `--resume-from batch.json --output next-batch.json`. The output is
checkpointed atomically after the first result, then at most once per second
while results arrive, and flushed on exit. Reuse requires an intact completed
proof for every requested provider in the package, matching package bytes,
sample, fixture contents, probe, local tools and SDK inputs, and execution
configuration. Failed, partial, missing and changed rows are retried. Reused
rows retain their original `observed_at` and show
`evidence=reused_replay`, not a new observation. Use only a trusted local
report. Online results are never reused; a fresh HTTPS run is needed to check
current availability.

Start at three workers. The batch summary counts work run and reused and
separates direct linkage diagnostics from generic issues that need review and
source, transport, browser, or sample problems. A URL resolving or a host
returning HTTP 200 is not a native playback result.

### Run live compatibility batches

Select the exact published packages and providers with a representative sample,
skip already verified samples, and put the package digests in
`sample-shas.txt` and targets in `queries.json`. Use the optimized probe and
run the actual operation directly. No separate reachability request is needed.

```sh
cargo build --locked --release -p cloudstream-runtime --bin runtime-probe
python3.14 Tools/Compatibility/screen-headless.py --resolve-only \
  --snapshot /path/to/snapshot --probe target/release/runtime-probe \
  --digest-file sample-shas.txt --queries queries.json --jobs 3 \
  --allow-host catalog.example.org --output live-resolution.json
```

The probe runs discovery, Home or search, details, and source resolution without
repeating the separate offline dependency preflight. The normal host follows
redirects and permits follow-up requests inside the approved
host scope. An out-of-scope redirect or an exhausted package budget is not a
Runtime failure. For an Android comparison, use the same package and provider, and call
Android’s normal Home operation with all shelves, not one selected shelf.
Capture the responses from that operation and replay the response bodies and
statuses into the same operation on the Runtime, without network fallback.
An unmatched fixture request makes the affected operation inconclusive. An
HTTP 200 alone, or a redirect that left the approved scope, does not establish
Android success. Verify native Apple playback separately when it is the
behavior under test.

The separate media-prefix screen keeps its two-source budget. With an explicit
allowlist, it prefers an eligible second source on a different host and
reports original source positions. It only checks prefixes on links the guest
actually emitted; it neither makes the guest try an unreported fallback nor
proves native playback. `--resolve-only` skips these prefix requests entirely.

## Read the results

- `index.html`: local dashboard by package, provider and feature. Platform
  columns identify possible limitations from the [host profiles](../../Tests/Conformance/platforms.json);
  they are not results from an Apple device.
- `scan.json`: probe fingerprint, package hashes, provider observations and
  dependency preflight. Pass it to `make conformance SCAN=build/single/scan.json`.
- `priorities.json` and `api.md`: rank API targets by distinct packages with
  direct observations, then candidate count. Static references and placeholder
  probes are leads, not proof that implementing a method will fix playback.
- `live.json`: suggested cases for a consuming app, not measured playback.
- `cases.json`: generated data-only regression tests keyed by package digest,
  provider index and phase. Keep the adjacent `snapshot/`. No guest code or
  network responses are copied into the cases. Repair checks require the
  original bytes; these are not standalone replacement extensions.

## Fix and verify

1. Reproduce the first confirmed failure before external I/O. Inspect the
   symbol, stage and declaring owner. If a probe stopped at HTTP or a browser,
   use a controlled [replay or live check](../../README.md#published-package-compatibility-scan)
   instead of inventing a missing API. A placeholder failure is inconclusive.
2. Follow the [architecture boundaries](../../docs/ARCHITECTURE.md). VM/API behavior
   belongs in `Vendor/dexvm/src/vm/native`; Cloudstream registration, settings
   and normalization in `Adapters/Cloudstream/src`; portable execution policy in
   `Core`; wire marshaling in `Bridge`; platform grants and presentation in
   `Hosts`. Verify dependency ownership before adding a library. Never branch
   on an extension name or change a published package.
3. Add a minimal original unit test for the responsible component, then
   implement the shared behavior. Run `make test` and `make conformance`.
4. Replay the saved cases and compare an independent scan:

```sh
make regression-check CASES=build/before/cases.json
make scan REPO=https://example.org/repo.json BASELINE=build/before/scan.json OUT=build/after
```

The first scan records existing compatibility problems rather than failing
on every unresolved API. Probe crashes and incomplete downloads fail the run.
Baseline comparison checks lost providers, lost outputs, missed transport
boundaries and new observed linkage gaps. Missing or changed package bytes
fail as _not comparable_, not as a confirmed runtime regression. Repair mode
also requires registration and resolution of existing direct linkage failures.
Inspect `regressions.json`. Confirm live behavior separately with the same
published bytes, including concurrent use and playback where supported.

## Public CI

The [scheduled workflow](../../.github/workflows/public-compatibility.yml)
uses the [Cs-Karma](https://raw.githubusercontent.com/Kraptor123/Cs-Karma/master/repo.json)
and [Phisher98](https://raw.githubusercontent.com/phisher98/cloudstream-extensions-phisher/builds/repo.json)
manifests. Each job requires a SHA-256 from the catalog for every download,
checks supplied sizes, and probes each distinct digest once. Matching a
publisher's digest checks consistency, not trustworthiness.

Only the download stage needs access to the catalogs. The probe runs without
network access in a disposable, unprivileged container with read-only inputs.
The job summary shows each extension's version, verdict, provider count and
phase results. Missing APIs are grouped by affected extension. Only direct
offline linkage failures count; static candidates, placeholders and failures
after simulated I/O are not proof of missing APIs. Ready means ready for live
testing, not verified playback.

### Reading changes

- The first successful scan establishes a baseline. Each later run reads the
  same catalog's report from the last successful workflow on `main`. Failed
  runs publish diagnostics without replacing that baseline.
- The catalog's `internalName` identifies an extension. A new ID is **new**.
  Changed version or SHA-256 is **updated**, even for a same-version rebuild.
  Removed IDs are listed separately. Catalog changes alone do not fail CI.
- A lost ready verdict, provider removal, rename or reorder, lost phase output
  or transport boundary, or new direct linkage failure fails the job. Changed
  packages are compared too: a regression can be upstream, not necessarily
  in the runtime. Recheck identical bytes locally before assigning cause.
- Download, integrity, probe and incomplete coverage failures also fail CI.
  Existing compatibility gaps alone do not. This workflow is separate from
  required offline checks.

Download `compatibility-<catalog>` for `report.md` and `report.json`. The latter
includes full package digests, provider fingerprints and per-provider states.
No CS3, raw reports, URLs or guest messages are uploaded. Artifacts request
90 days of retention. If a previous run exists but its report is missing,
the job fails closed. After review, a manual run with `reset_baseline` starts
a fresh comparison history for both catalogs. For local diagnostics, pass the
matching manifest URL to `make scan` in an isolated environment.
