#!/bin/bash

set -euo pipefail

# Build Plato for Boox Note Air 3 BW (Android/ARM64)
#
# Prerequisites:
#   1. Android NDK (r26+) — set ANDROID_NDK_HOME
#   2. Rust target: rustup target add aarch64-linux-android
#   3. cargo-ndk: cargo install cargo-ndk
#
# Usage:
#   ./build-boox.sh          # Build debug
#   ./build-boox.sh release  # Build release

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
BUILD_TYPE="${1:-debug}"

# Verify prerequisites
if [ -z "${ANDROID_NDK_HOME:-}" ]; then
    echo "Error: ANDROID_NDK_HOME not set."
    echo "Install Android NDK and set: export ANDROID_NDK_HOME=/path/to/ndk"
    exit 1
fi

if ! command -v cargo-ndk &>/dev/null; then
    echo "Error: cargo-ndk not found."
    echo "Install with: cargo install cargo-ndk"
    exit 1
fi

if ! rustup target list --installed | grep -q aarch64-linux-android; then
    echo "Adding Rust Android target..."
    rustup target add aarch64-linux-android
fi

echo "=== Building Plato for Boox (aarch64-linux-android) ==="

CARGO_ARGS="-p plato-boox --target aarch64-linux-android"

if [ "$BUILD_TYPE" = "release" ]; then
    CARGO_ARGS="$CARGO_ARGS --release"
    echo "Mode: release"
else
    echo "Mode: debug"
fi

# Build the Rust shared library
# cargo-ndk handles NDK toolchain setup and linker configuration
cd "$SCRIPT_DIR"
cargo ndk --platform 30 --target arm64-v8a build $CARGO_ARGS

echo ""
echo "=== Build complete ==="

if [ "$BUILD_TYPE" = "release" ]; then
    LIB_PATH="target/aarch64-linux-android/release/libplato_boox.so"
else
    LIB_PATH="target/aarch64-linux-android/debug/libplato_boox.so"
fi

if [ -f "$LIB_PATH" ]; then
    echo "Library: $LIB_PATH"
    echo "Size: $(du -h "$LIB_PATH" | cut -f1)"
    echo ""
    echo "Next steps:"
    echo "  1. Copy $LIB_PATH to android/app/src/main/jniLibs/arm64-v8a/"
    echo "  2. Build APK: cd android && ./gradlew assembleDebug"
    echo "  3. Install: adb install android/app/build/outputs/apk/debug/app-debug.apk"
else
    echo "Warning: Expected library not found at $LIB_PATH"
fi
