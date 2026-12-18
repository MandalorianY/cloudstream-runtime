# Cloudstream Runtime

Cloudstream Runtime loads CS3 extensions without Android or a UI. This Rust runtime interprets DEX bytecode and exposes Rust, C and Swift interfaces.

It's a building block for [Cloudstream](https://github.com/recloudstream/cloudstream) hosts, including Android, iOS, tvOS and desktop apps.
Open a PR or issue if you want to add a new host platform.

Alternative title: Yet Another Cloudstream Rust Rewrite

Your app supplies network, storage and browser services and owns playback.

**Pre-release** · [GPL-3.0-only](LICENSE) · [Technical reference](docs/REFERENCE.md) · [Changelog](CHANGELOG.md)

## Run without an app

Try the demo from the repository root with Docker:

```sh
docker build -t cloudstream-runtime -f Tools/Compatibility/Dockerfile .
docker run --rm --network none cloudstream-runtime
```

The demo exercises discovery, search, details, streams, cancellation and
settings with mock data. It does not play media. To try your own `.cs3`,
see [CS3 diagnostics in Docker](Tools/Compatibility/README.md#use-docker-without-a-local-rust-or-python-install).
For native builds and tests, see the [contributor setup](CONTRIBUTING.md#build-and-test).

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

Run `make sdk-build` to build eight verified SDK DEX files using pinned JARs
from [upstream Cloudstream](https://github.com/recloudstream/cloudstream) and its dependencies.
The native library does not embed them. For `useBundledSDK: true`, load them
once per process in [inventory order](Adapters/Cloudstream/SDK/inventory.json)
and keep the bytes alive. See [SDK setup](docs/REFERENCE.md#loading-the-cloudstream-sdk)
and [provenance](Sources/README.md).

## Extension compatibility

Use the [diagnostic guide](Tools/Compatibility/README.md) to check a local
package or scan a public catalog. Registration and stream links do not prove
playback. See the [native evidence requirements](docs/REFERENCE.md#what-counts-as-playback-evidence).

[Architecture](docs/ARCHITECTURE.md) · [Troubleshooting](docs/REFERENCE.md#troubleshooting) · [Contributing](CONTRIBUTING.md)

## License and provenance

Original runtime code is [GPL-3.0-only](LICENSE). Third-party components retain
their [own licenses](docs/REFERENCE.md#license-and-provenance).
The repository is public. **Release artifacts are on hold** pending the [distribution review](docs/RELEASING.md), including the bundled bytecode in Git history.
