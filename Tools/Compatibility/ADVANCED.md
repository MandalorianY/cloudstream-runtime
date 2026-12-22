# Advanced compatibility checks

Start with the [diagnostic quick start](README.md) to create a snapshot.
These commands are for explicit sample resolution, replay, and evidence, not
a second interface for routine scans.

## Inspect a saved snapshot

From the runtime root, build the probe and pass it a saved catalog snapshot.

```sh
cargo build --locked -p cloudstream-runtime --bin runtime-probe
python3.14 Tools/Compatibility/compatibility_scan.py \
  --snapshot /path/to/snapshot \
  --output /path/to/playback-scan.json
```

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
Scope checks consider all catalog listings before running one probe per eligible
package digest. The report keeps the listings and their scope exclusions under
`catalog_listings`; the primary row is an eligible listing.
`--android-api-jar` reads SDK classfiles directly, following superclass and
interface declarations without loading classes or invoking Java. With
`--local-references`, the highest installed SDK is selected unless explicitly
overridden. Check `android_api_jar_sha256` for the actual input in either mode.
This is declaration evidence, not proof the VM implements the API.

Live suggestions require a unique provider name. Home providers can supply
their own sample. For a search-only provider the planner uses a passed
`--android-playback` sample with the same package digest and exact provider
name, using its title when the query is absent. Otherwise check
`feature_requirements.live_sample_requests` for `query_required`,
`ambiguous_provider` or `no_catalog`. Supply a known query in a manual live
case rather than assuming an empty or guessed query is representative.

## Resolve explicit samples without an emulator

Build the standalone probe once, then use a pinned local snapshot. Commands
below are from the Runtime directory. The full SHA-256 keys in `queries.json`
are the selected packages. Each needs an exact provider name and either a known title or explicit `null` for the first usable
Home card. A title never falls back to Home; an explicit Home sample never
falls back to Search. One title or Home sample per provider per run.

```sh
cargo build --locked -p cloudstream-runtime --bin runtime-probe
printf '{"%s":{"Exact Provider Name":"Known Authorized Title"}}\n' "$SHA256" > queries.json
python3.14 Tools/Compatibility/screen-headless.py --resolve-only \
  --snapshot /path/to/snapshot --probe target/debug/runtime-probe \
  --queries queries.json --output resolution.json \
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

## Resolve and decode samples in Docker

Use the [Docker quick start](README.md#use-docker-without-a-local-rust-or-python-install)
to create `results/audit/snapshot`.

Put a `queries.json` in the same directory as the
CS3 using the format above. Set `SHA256` to that full digest and substitute
the exact authorized hostnames for your provider:

```sh
docker run --rm --read-only --cap-drop ALL \
  --security-opt no-new-privileges --tmpfs /tmp:rw,nosuid,nodev,size=128m \
  --user "$(id -u):$(id -g)" -v "$PWD/queries.json:/input/queries.json:ro" \
  -v "$PWD/results:/out" \
  cloudstream-runtime python3.14 Tools/Compatibility/screen-headless.py \
  --resolve-only --snapshot /out/audit/snapshot --probe /usr/local/bin/runtime-probe \
  --queries /input/queries.json --output /out/resolution.json \
  --allow-host catalog.example.org
```

For offline resolution, add `--network none`, mount your replay directory
read-only and replace `--allow-host ...` with `--replay-dir /input/replay`.
The online command reports sources, not decoded playback. To run the existing
bounded media-prefix check on the links the provider actually returns, replace
`--resolve-only` with `--audit /out/audit/scan.json --digest "$SHA256"` and keep the exact host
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

List only the approved packages in `queries.json`, keyed by their full
lowercase SHA-256 digests. Use a separate batch for each live host scope;
do not combine unrelated authorizations.

```sh
python3.14 Tools/Compatibility/screen-headless.py --resolve-only \
  --snapshot /path/to/snapshot --probe target/debug/runtime-probe \
  --queries queries.json \
  --replay-dir /path/to/fixtures --output batch.json
```

For the same local replay after an interruption, replace `--output batch.json`
with `--resume-from batch.json --output next-batch.json`. The output is
checkpointed atomically after the first result, then at most once per second
while results arrive, and flushed on exit. Reuse requires an intact completed
proof for every requested provider in the package, matching package bytes,
sample, fixture contents, probe, local tools and SDK inputs, and execution
configuration. The probe reports the digest of the fixture bytes it actually
read; a mismatch is never saved as reusable proof. Failed, partial, missing
and changed rows are retried. Reused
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
skip already verified samples, and put the package digests and targets in
`queries.json`. Use the optimized probe and
run the actual operation directly. No separate reachability request is needed.

```sh
cargo build --locked --release -p cloudstream-runtime --bin runtime-probe
python3.14 Tools/Compatibility/screen-headless.py --resolve-only \
  --snapshot /path/to/snapshot --probe target/release/runtime-probe \
  --queries queries.json \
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

## Public CI

The [scheduled workflow](../../.github/workflows/public-compatibility.yml)
reads its matrix from the [reviewed catalog list](catalog/public.py), including
FStream, Cs-Karma, Phisher98, GermanProviders, doGiorsHadEnough, recloudstream
and Streamcraftlabs. Each job requires a SHA-256 from the catalog for every download,
checks supplied sizes, and probes each distinct digest once. Matching a
publisher's digest checks consistency, not trustworthiness.

Only the download stage needs access to the catalogs. The probe runs without
network access in a disposable, unprivileged container with read-only inputs.
The job summary shows each extension's version, verdict, provider count and
phase results. Missing APIs are grouped by affected extension. Only direct
offline linkage failures count as observed. The separate direct-candidate list
includes unresolved package instructions even if a placeholder or external I/O
prevents execution. These are review targets, not confirmed runtime failures. Ready means ready for live
testing, not verified playback.

### Reviewing static references

Even on a first scan or a reset, the public job fails for an unknown exact
descriptor, receiver or feature path. See `unreviewed` in the report. Local
`scan.json` includes the same lists in each package's `api_review.groups`
and a distinct top-level `unreviewed` list. The host runner’s
`--strict-preflight` gate also rejects unreviewed instructions with no mapped feature. A missing or incomplete probe is
not evidence of coverage. The offline verdict and raw candidate counts are
independent of this review.

Inspect the preflight instruction sites and verify behavior in the right VM
mode first. Implement and test portable methods, then remove resolved entries
from [the inventory](reporting/reviewed.tsv). For an outstanding reference
record its exact signature and set of observed features (`-` for no mapped
feature) under a [specific action](reporting/review.py). No wildcards,
provider exceptions or automatic snapshot refresh. A reviewed reference
still counts as a gap and can still fail per-extension comparison or actual
execution. An empty review queue does not mean every method works.

### Reading changes

- The first successful scan establishes a baseline. Each later run reads the
  same catalog's report from the last successful workflow on `main`. Failed
  runs publish diagnostics without replacing that baseline.
- The catalog's `internalName` identifies an extension. A new ID is **new**.
  Changed version or SHA-256 is **updated**, even for a same-version rebuild.
  Removed IDs are listed separately. Catalog changes alone do not fail CI.
- Direct candidates are compared by extension, including on same-version
  rebuilds. A new symbol fails the gate even without a feature attribution.
  An existing dependency newly reached from another feature also fails it;
  for example, moving a settings-only reference into playback needs review.
  Existing candidates on unchanged paths and removals do not fail it. A new catalog or a baseline
  without static fields starts tracking candidates on its first successful scan.
  Missing or incomplete preflight results fail the scan.
- A lost ready verdict, provider removal, rename or reorder, lost phase output
  or transport boundary, or new direct linkage failure fails the job. Changed
  packages are compared too: a regression can be upstream, not necessarily
  in the runtime. Recheck identical bytes locally before assigning cause.
- Download, integrity, probe and incomplete coverage failures also fail CI.
  A confirmed linkage failure on a first scan or newly listed package fails
  the job even without previous evidence. Static candidates alone on that
  first scan do not. This workflow is separate from required offline checks.

Download `compatibility-<catalog>` for `report.md` and `report.json`. The latter
includes full package digests, provider fingerprints and per-provider states.
No CS3, raw reports, URLs or guest messages are uploaded. Artifacts request
90 days of retention. If a previous run exists but its report is missing,
the job fails closed. After review, a manual run with `reset_baseline` starts
a fresh comparison history for both catalogs. For local diagnostics, pass the
matching manifest URL to `make scan` in an isolated environment.

## Native playback evidence

The following options belong to the **consuming iOS app** and its
`scripts/scan-extension-compatibility.py` runner, not the standalone probe. Pass `--live-matrix cases.json`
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

To import native evidence into the standalone scanner, use `--simulator-report`
for a saved simulator report from the consuming app, `--iphone-report` for a
physical iPhone report, or `--evidence` for prior observations.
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
