# Cloudstream Runtime

Cloudstream Runtime loads CS3 extensions without Android or a UI. This Rust runtime interprets DEX bytecode and exposes Rust, C and Swift interfaces.

Alternative title: Yet Another Rust Rewrite

Use it to search a provider's catalog, load episodes, resolve stream links or
render extension settings in your own UI. Your application supplies network
access, storage and browser services. It also owns playback.

**Pre-release** · [GPL-3.0-only](LICENSE) · [Technical reference](docs/REFERENCE.md) · [Changelog](CHANGELOG.md)

## Run without an app

Install Python 3.14, Make, [stable Rust](https://rustup.rs/), a C/C++ toolchain, Clang and libclang.
On macOS, run `xcode-select --install`. On Ubuntu, run
`sudo apt-get install build-essential clang libclang-dev pkg-config`.
On Windows, use an Ubuntu shell in WSL2 and follow the Linux steps. This
builds a Linux binary. See the [porting guide](docs/PORTING.md#choose-a-boundary)
for Windows GNU cross-link status.

```sh
git clone --depth 1 https://github.com/MandalorianY/cloudstream-runtime.git
cd cloudstream-runtime
make sdk-fetch fixtures-build
cargo run --locked -p cloudstream-runtime --example headless
```

Look for **Headless settings fixture passed**. After Cargo fetches dependencies,
the example runs offline. No app, account or signing key is needed.

For a full request cycle with mock HTTP, run the [reference host](Hosts/Reference/main.rs):

```sh
cargo run --locked -p cloudstream-runtime --example reference
```

It exercises discovery, search, details, streams, cancellation and settings.
It deliberately returns no playable links.

Prefer Docker? [Run CS3 diagnostics](Tools/Compatibility/README.md#use-docker-without-a-local-rust-or-python-install) without installing Rust or Python locally.

## How do I embed it?

| Host | Start here |
| --- | --- |
| Rust | [Minimal example](Bridge/examples/headless.rs) and [host contract](Contracts/v1/README.md) |
| C | [Headers](Bridge/include), [example consumer](Bridge/examples/contract.c) and [linker flags](scripts/test-c-host.py) |
| Swift | [Apple host](Hosts/Apple/README.md) with in-process execution or an isolated iOS helper |
| Other platforms | [Porting guide](docs/PORTING.md) and [capability matrix](Tests/Conformance/README.md) |

```sh
cargo build --locked --release -p cloudstream-runtime
```

On Linux and macOS, the default static library is `target/release/libcloudstream_runtime.a`.
Pin the library, headers, Swift exports and SDK to the same revision.

Pass verified package bytes, a [request](Adapters/Cloudstream/Contracts/v1/README.md)
and explicit service grants. Each invocation gets a fresh VM. Calls can run
concurrently and share immutable program data.

**In-process execution is not a sandbox.** The host controls network access,
storage and isolation. Review the [security policy](SECURITY.md) before running
third-party code.

### Bundled library bytecode

Run `make sdk-fetch` after cloning or changing SDK versions. It downloads only
missing or mismatched DEX files from a pinned repository revision and verifies
each SHA-256 before installation. Use `make sdk-verify` to check the bytes,
generated bindings and notices offline. CI caches by inventory hash. Docker
fetches at build time; running the Runtime does not fetch the SDK.

These files are fetched from a pinned commit, not rebuilt from source.
The [source and conversion records](Sources/README.md) explain what has and
has not been reproduced. License notices stay in Git.

The [first-party fixture sources](Tests/Sources) are built locally with
`make fixtures-build` (JDK 21, Android Build Tools 37.0.0, and Android API 36).
The generated packages are ignored by Git. `make fixtures-verify` checks the
local build receipt and SHA-256 hashes offline. GitHub Actions builds on a
cache miss and shares one fixture bundle across Linux and macOS. To build the
same bundle locally without installing an Android SDK, use Docker with Linux
containers (amd64 emulation is needed on arm64):

```sh
docker buildx build --target fixture-bundle -f Tools/Compatibility/Dockerfile \
  --output type=local,dest=Tests/Fixtures .
```

Integrators using their own packages don't need the test fixtures.

The native library does not embed SDK files. For `useBundledSDK: true`, install
the eight [DEX files](Resources/Cloudstream) once per process in
[inventory order](Adapters/Cloudstream/SDK/inventory.json). Keep the bytes alive
for the process lifetime. See [SDK setup and rebuilds](docs/REFERENCE.md#loading-the-cloudstream-sdk).

### Extension management and generic preferences

The runtime returns control descriptions and invokes extension listeners.
Your app renders settings and stores preferences. See [settings replay and limits](docs/REFERENCE.md#extension-management-and-generic-preferences).

## Published-package compatibility scan

```sh
make diagnose PACKAGE=Tests/Fixtures/concurrent-lookup.cs3
```

Replace the fixture with an unchanged local package to investigate missing APIs.
Registration and stream links do not prove playback. See the [diagnostic guide](Tools/Compatibility/README.md)
and [native evidence requirements](docs/REFERENCE.md#what-counts-as-playback-evidence).

## Verification

Make targets require Python 3.14.x. Set `PYTHON` if `python3.14` is not on your path.
Run `make sdk-fetch fixtures-build` once first; the gates do not download runtime
assets.

| Command | Scope |
| --- | --- |
| `make verify` | Portable Rust, Python and C checks |
| `make conformance` | Host capabilities and offline contracts |
| `make verify-ios` | Portable checks plus Apple hosts; requires full Xcode, Swift 6.3+ and iOS 26+ simulator SDK |

[Architecture](docs/ARCHITECTURE.md) · [Troubleshooting](docs/REFERENCE.md#troubleshooting) · [Contributing](CONTRIBUTING.md)

## License and provenance

Original runtime code is [GPL-3.0-only](LICENSE). Third-party components retain
their [own licenses](docs/REFERENCE.md#license-and-provenance).
The repository is public. **Release artifacts are on hold** pending the [distribution review](docs/RELEASING.md), including the bundled bytecode in Git history.
