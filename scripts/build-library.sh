#!/bin/bash
set -euo pipefail
runtime_root="$(cd "$(dirname "$0")/.." && pwd)"
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$runtime_root/target}"
runtime_output="${RUNTIME_BUILD_OUTPUT_DIR:-$runtime_root/build}"
runtime_platform="${PLATFORM_NAME:-iphonesimulator}"
case "$runtime_platform" in
    iphoneos | iphonesimulator | appletvos | appletvsimulator) ;;
    *)
        printf '%s\n' "Unsupported runtime platform: $runtime_platform" >&2
        exit 1
        ;;
esac
runtime_archs="${ARCHS:-arm64}"
if [[ "${ONLY_ACTIVE_ARCH:-NO}" == YES ]]; then
    case "${NATIVE_ARCH_ACTUAL:-$(uname -m)}" in
        arm64*) runtime_archs=arm64 ;;
        x86_64) runtime_archs=x86_64 ;;
    esac
fi
# Enhanced Security helpers use arm64e on devices even when the host uses arm64.
if [[ "$runtime_platform" == iphoneos && "${ENABLE_ENHANCED_SECURITY:-YES}" != NO && " $runtime_archs " != *" arm64e "* ]]; then
    runtime_archs="$runtime_archs arm64e"
fi
export SDKROOT="$(xcrun --sdk "$runtime_platform" --show-sdk-path)"
export IPHONEOS_DEPLOYMENT_TARGET=26.0
export TVOS_DEPLOYMENT_TARGET=26.0
if ! command -v cargo >/dev/null; then
    printf '%s\n' 'Install Rust and the Apple iOS target described in Runtime/README.md.' >&2
    exit 1
fi
mkdir -p "$runtime_output/$runtime_platform"
runtime_libraries=()
media_libraries=()
packages=(-p cloudstream-runtime)
if [[ "${RUNTIME_SUBTITLES:-0}" == 1 ]]; then
    packages+=(--features cloudstream-runtime/subtitles -p subtitle-sync)
fi
for runtime_arch in $runtime_archs; do
    case "$runtime_platform-$runtime_arch" in
        iphoneos-arm64) runtime_target=aarch64-apple-ios ;;
        appletvos-arm64) runtime_target=aarch64-apple-tvos ;;
        appletvsimulator-arm64) runtime_target=aarch64-apple-tvos-sim ;;
        appletvsimulator-x86_64) runtime_target=x86_64-apple-tvos ;;
        iphoneos-arm64e) runtime_target=arm64e-apple-ios ;;
        iphonesimulator-arm64) runtime_target=aarch64-apple-ios-sim ;;
        iphonesimulator-x86_64) runtime_target=x86_64-apple-ios ;;
        *)
            printf '%s\n' "Unsupported runtime architecture: $runtime_arch" >&2
            exit 1
            ;;
    esac
    if [[ "$runtime_target" == arm64e-apple-ios || "$runtime_target" == x86_64-apple-tvos ]]; then
        runtime_arm64e_toolchain="$(cat "$runtime_root/arm64e-toolchain.txt")"
        if ! rustup run "$runtime_arm64e_toolchain" rustc --version >/dev/null 2>&1; then
            printf '%s\n' "Install the arm64e toolchain: rustup toolchain install $runtime_arm64e_toolchain --profile minimal --component rust-src" >&2
            exit 1
        fi
        # Tier 3 has no prebuilt std. Build it for the actual pointer-authenticated ABI.
        cargo "+$runtime_arm64e_toolchain" build -Z build-std=std,panic_abort --locked --release --lib --target "$runtime_target" --manifest-path "$runtime_root/Cargo.toml" "${packages[@]}"
    else
        cargo build --locked --release --lib --target "$runtime_target" --manifest-path "$runtime_root/Cargo.toml" "${packages[@]}"
    fi
    if [[ "${RUNTIME_SUBTITLES:-0}" == 1 ]]; then
        media_libraries+=("$CARGO_TARGET_DIR/$runtime_target/release/libsubtitle_sync.a")
    fi
    runtime_libraries+=("$CARGO_TARGET_DIR/$runtime_target/release/libcloudstream_runtime.a")
done
install_archive() {
    local output="$runtime_output/$runtime_platform/$1"
    shift
    if [[ $# == 1 ]]; then
        cp "$1" "$output"
    else
        xcrun lipo -create "$@" -output "$output"
    fi
}
install_archive libcloudstream_runtime.a "${runtime_libraries[@]}"
if [[ "${RUNTIME_SUBTITLES:-0}" == 1 ]]; then
    install_archive libsubtitle_sync.a "${media_libraries[@]}"
fi
