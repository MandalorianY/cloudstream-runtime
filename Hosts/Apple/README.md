# Apple host integration

Run these commands from the runtime repository root. See the [host interface](../../Contracts/v1/README.md) for shared responsibilities.

### In-process Swift host

Export only the client profile for macOS, iOS or tvOS. Exporting needs no
Xcode project, bundle identifier, helper target or signing identity.

```sh
python3 scripts/prepare-ios-host.py --in-process-only \
  --client-output /path/to/Consumer/Generated/RuntimeHost \
  --adapter-manifest Hosts/Apple/Cloudstream/host.json
```

Add the generated Swift files to your host target. Link the runtime archive
and add `Bridge/include` to the Swift import path for the two Clang modules.
On macOS, build the host archive with
`cargo build --locked --release --lib -p cloudstream-runtime`. The
[porting guide](../../docs/PORTING.md) explains how to obtain the native link flags.
For iOS or tvOS, use the cross-compiled archive from `make build-ios`.
Pass an HTTP broker and a package storage root to `CloudstreamRuntimeExecution`.

### iOS and tvOS archives

Install the Rust targets for the SDKs you intend to use. The cross-build
requires Xcode with those SDKs available.

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
# Intel/universal simulator builds also require:
rustup target add x86_64-apple-ios
make build-ios
```

For tvOS, use `PLATFORM_NAME=appletvsimulator` with the `aarch64-apple-tvos-sim`
Rust target, or `PLATFORM_NAME=appletvos` with `aarch64-apple-tvos`.

The default output is `build/iphonesimulator/libcloudstream_runtime.a`. Set `PLATFORM_NAME=iphoneos` for devices, `ARCHS` for architecture selection, `RUNTIME_BUILD_OUTPUT_DIR` for the output directory, and `CARGO_TARGET_DIR` for shared build caches. Cargo uses this workspace's `Cargo.lock` with `--locked`.

By default, iPhone device builds also produce a genuine `arm64e` slice for the Enhanced Security helper. Install the pinned compiler and sources with `rustup toolchain install "$(cat arm64e-toolchain.txt)" --profile minimal --component rust-src`. This Tier 3 target uses `-Z build-std=std,panic_abort`; simulator builds use stable Rust.

### Optional isolated iOS helper

Export the iOS client and helper sources together with explicit host configuration:

```sh
python3 scripts/prepare-ios-host.py \
  --client-output /path/to/Consumer/Generated/RuntimeHost \
  --helper-output /path/to/ConsumerHelper/Generated \
  --host-bundle-id org.example.consumer \
  --extension-point extensionExecution \
  --adapter-manifest Hosts/Apple/Cloudstream/host.json
```

To include both execution modes in one iOS source export, pass
`--in-process-condition` with the Swift compilation condition for in-process mode.
Run `make fixtures-fetch` before exporting the shared test fixtures. Use
`stage_apple_tests` for a test target linked with the native library and
supply the consumer module name and helper test configuration.
The optional desktop HTTP probe lives in `Tools/Compatibility/headless_http.py`.

For optional iOS isolation, the consumer defines and embeds its signed helper target, defines the matching extension point, links the archive in the helper, and adds `Bridge/include` to its import path. The runtime does not edit Xcode projects or install dependencies. The current application integrates these exports through its existing synchronized folders and build pre-actions.

### SDK resources

The native library does not embed SDK bytes. Add the
eight `Resources/Cloudstream/*.dex` files as bundle resources, not compiled
sources. The Swift handler looks them up by name, so bundle resource order is
not significant. The iOS helper reads the containing app's resources.
The Swift handler maps the immutable files once per process and retains
the NSData owners. The adapter checks count, order and SHA-256 before
publishing the slices, then shares the existing parsed SDK cache. Missing or
altered files fail closed; there is no embedded fallback in Apple builds.
Explicitly supplied libraries are still invocation-local. Standalone Rust and
C hosts using the bundled SDK also install the same inventory as host resources;
the native archive does not embed those files.
