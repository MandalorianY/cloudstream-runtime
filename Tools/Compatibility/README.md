# Diagnosing a Cloudstream extension

Run these commands from the standalone runtime root after native
[build setup](../../CONTRIBUTING.md#build-and-test) and `make sdk-build`. Build
test fixtures only if you use the sample path below. Cargo builds the locked
probe. The scanner never edits a CS3. Use a public HTTPS repository manifest
(not a web page) or a local package. Use only inputs you intend to run:
the probe runs guest bytecode in a local subprocess, not a security sandbox.

```sh
make scan REPO=https://example.org/repo.json OUT=build/before JOBS=4
make diagnose PACKAGE=Tests/Fixtures/concurrent-lookup.cs3 OUT=build/single
make regression-check CASES=build/single/cases.json
```

To group inherited Android APIs with a pinned SDK, prefix the command with
`ANDROID_API_JAR=/path/to/android.jar`. The JAR is read only for declarations;
its digest is recorded in `scan.json`. Without it these Make commands remain SDK-independent.

For repeated scans, generate a declaration index for that exact jar (Python 3.14).
The scanner rejects an index from a different jar. Neither file runs in the guest.

```sh
export ANDROID_API_JAR="$ANDROID_HOME/platforms/android-36/android.jar"
export ANDROID_API_INDEX="$PWD/build/android-36.json"
mkdir -p build
(cd Tools/Compatibility && python3.14 -m scanner.android_framework "$ANDROID_API_JAR" "$ANDROID_API_INDEX")
make diagnose PACKAGE=Tests/Fixtures/custom-settings.cs3 OUT=build/framework-check
```

See each package's `dependency_preflight.platform_advisories` in `scan.json`.
`empty_class` means no declared methods or fields (inherited behavior may exist).
`noop_native` is a best-effort match against the VM's shared empty handler, after
host overrides. Other handlers are not proof of working behavior. These are
static references, not executed failures or missing symbols.

To compare framework behavior on a selected **test** device or emulator (API 26+),
install JDK 21, SDK platform 36, build-tools 36.0.0 and platform-tools, then run:

```sh
python3.14 Tools/Compatibility/android_parity.py --sdk "$ANDROID_HOME" --serial "$SERIAL"
```

The runner compiles only FrameworkProbe.java, runs the same DEX on dexvm and
Android ART, removes the temporary device file and prints both results with the
DEX digest and API level. A difference or incomplete execution exits nonzero.
This is not a Cloudstream app or playback verdict; use `--android-playback` for that.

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

[Build the image](../../README.md#run-without-an-app) first. On arm64, Docker
needs amd64 emulation to build the sample fixtures. Use a POSIX shell and a
trusted local `.cs3`. The scanner copies the probe to `/tmp`, so that mount
must allow execution.

```sh
PACKAGE_PATH=/absolute/path/to/extension.cs3
mkdir -p results
docker run --rm --network none --read-only --cap-drop ALL \
  --security-opt no-new-privileges --tmpfs /tmp:rw,nosuid,nodev,size=128m,exec \
  --user "$(id -u):$(id -g)" -v "$PACKAGE_PATH:/input/sample.cs3:ro" \
  -v "$PWD/results:/out" -e PACKAGE=/input/sample.cs3 -e OUT=/out/audit \
  cloudstream-runtime python3.14 Tools/Compatibility/extension_audit.py \
  diagnose --probe /usr/local/bin/runtime-probe
```

Open `results/audit/index.html` for results. Use a fresh output directory per run.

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
  See `api.md` for providers needing a query or an unambiguous identity.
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
