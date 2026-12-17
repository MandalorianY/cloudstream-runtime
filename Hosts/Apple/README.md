# Apple host integration

Run these commands from the runtime repository root. See the [host interface](../../Contracts/v1/README.md) for shared responsibilities.

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
# Intel/universal simulator builds also require:
rustup target add x86_64-apple-ios
make build-ios
```

The default output is `build/iphonesimulator/libcloudstream_runtime.a`. Set `PLATFORM_NAME=iphoneos` for devices, `ARCHS` for architecture selection, `RUNTIME_BUILD_OUTPUT_DIR` for the output directory, and `CARGO_TARGET_DIR` for shared build caches. Cargo uses this workspace's `Cargo.lock` with `--locked`.

Device builds produce a genuine `arm64e` slice for the Enhanced Security helper. Install the pinned compiler and sources with `rustup toolchain install "$(cat arm64e-toolchain.txt)" --profile minimal --component rust-src`. This Tier 3 target uses `-Z build-std=std,panic_abort`; simulator builds use stable Rust.

Export Swift sources for a consumer using explicit host configuration:

```sh
python3 scripts/prepare-ios-host.py \
  --client-output /path/to/Consumer/Generated/RuntimeHost \
  --helper-output /path/to/ConsumerHelper/Generated \
  --host-bundle-id org.example.consumer \
  --extension-point extensionExecution \
  --adapter-manifest Hosts/Apple/Cloudstream/host.json
```

For an in-process consumer, select the `apple-in-process` profile in
`scripts/apple_exports.py`, or supply `--in-process-condition` to the iOS exporter.
Pass an HTTP broker and a package storage root to `CloudstreamRuntimeExecution`.
Use `sdk_resources()` to verify the SDK before copying resources. Use
`stage_apple_tests` for a test target linked with the native library and supply the consumer module name and helper test configuration.
The optional desktop HTTP probe lives in `Tools/Compatibility/headless_http.py`.

For optional iOS isolation, the consumer defines and embeds its signed helper target, defines the matching extension point, links the archive in the helper, and adds `Bridge/include` to its import path. The runtime does not edit Xcode projects or install dependencies. The current application integrates these exports through its existing synchronized folders and build pre-actions.

### SDK resources

All production builds require host-provided SDK resources. Package the eight
verified DEX resources from `sdk_resources()` at the root of the app bundle,
not in the executable. The iOS helper reads the containing app's resources.
The Swift handler maps the immutable files once per process and retains
the NSData owners. The adapter checks count, order and SHA-256 before
publishing the slices, then shares the existing parsed SDK cache. Missing or
altered files fail closed; there is no embedded fallback in Apple builds.
Explicitly supplied libraries are still invocation-local. Standalone Cargo
hosts without this feature still use the embedded inventory.
