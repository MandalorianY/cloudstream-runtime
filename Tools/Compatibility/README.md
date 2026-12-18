# Diagnosing a Cloudstream extension

Run these commands from the standalone runtime root after [SDK and fixture
setup](../../README.md#run-without-an-app). Cargo builds the locked probe. The scanner never edits a CS3. Use a public HTTPS repository manifest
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

## Use Docker without a local Rust or Python install

Build from the standalone Runtime root. The final image contains the release
probe, verified SDK inputs, Python and FFmpeg, not the Rust compiler. No
extension catalog or third-party packages are added to the image.

```sh
docker build -t cloudstream-runtime -f Tools/Compatibility/Dockerfile .
docker run --rm --network none cloudstream-runtime
```

Diagnose a downloaded fixture with no network. For the sample below, run
`make fixtures-build` once in the checkout (see the [fixture toolchain](../../README.md#bundled-library-bytecode)); to use
Docker without local Python, substitute your own local CS3 path instead. Run
the container command in a POSIX shell (on Windows, use a WSL2 terminal with Docker
integration). The scanner copies the bundled probe to `/tmp`, so that mount
must allow execution:

```sh
test -f Tests/Fixtures/concurrent-lookup.cs3
mkdir -p results
docker run --rm --network none --read-only --cap-drop ALL \
  --security-opt no-new-privileges --tmpfs /tmp:rw,nosuid,nodev,size=128m,exec \
  --user "$(id -u):$(id -g)" -v "$PWD/Tests/Fixtures/concurrent-lookup.cs3:/input/sample.cs3:ro" \
  -v "$PWD/results:/out" -e PACKAGE=/input/sample.cs3 -e OUT=/out/audit \
  cloudstream-runtime python3.14 Tools/Compatibility/extension_audit.py \
  diagnose --probe /usr/local/bin/runtime-probe
```

To diagnose your own trusted `.cs3`, replace the bind mount source with its
absolute path and use a fresh output directory.

Open `results/audit/index.html` for the package's providers and observed
operations. `results/audit/snapshot/download-index.json` contains its full
SHA-256.

For [sample resolution, replay, or local media checks](ADVANCED.md), use the
advanced guide. Do not mount credentials or a Docker socket.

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
   use a controlled [replay or live check](ADVANCED.md)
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
