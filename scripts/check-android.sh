#!/usr/bin/env bash
# Compile the portable library, not an Android application or JNI layer.
set -eu
cd "$(dirname "$0")/.."
ndk=${ANDROID_NDK_HOME:?Set ANDROID_NDK_HOME to an installed Android NDK}
case "$(uname -s)" in
    Darwin) tag=darwin-x86_64 ;;
    Linux) tag=linux-x86_64 ;;
    *)
        echo "Use a Linux or macOS NDK host" >&2
        exit 2
        ;;
esac
bin="$ndk/toolchains/llvm/prebuilt/$tag/bin"
export CC_aarch64_linux_android="$bin/aarch64-linux-android26-clang"
export AR_aarch64_linux_android="$bin/llvm-ar"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$CC_aarch64_linux_android"
export BINDGEN_EXTRA_CLANG_ARGS_aarch64_linux_android="--target=aarch64-linux-android26 --sysroot=$bin/../sysroot"
# Use the same explicit output root for Cargo and the consumer linker.
target_dir=${CARGO_TARGET_DIR:-${CARGO_BUILD_TARGET_DIR:-target}}
cargo build --locked --target-dir "$target_dir" --target aarch64-linux-android -p cloudstream-runtime --lib
# Embed in a shared library as a JNI/C host would. A static archive alone can
# hide missing symbols, and a standalone executable is not the consumer shape.
work=$(mktemp -d)
trap 'rm -f "$work/libcontract.so"; rmdir "$work"' EXIT
"$CC_aarch64_linux_android" -shared -Wl,--no-undefined -IBridge/include Bridge/examples/contract.c \
    "$target_dir/aarch64-linux-android/debug/libcloudstream_runtime.a" \
    -ldl -lm -llog -o "$work/libcontract.so"
echo 'Android arm64 C contract linked into a shared library (not executed)'
