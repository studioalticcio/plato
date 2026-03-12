#!/usr/bin/env bash
# Shared environment setup for Android NDK cross-compilation.
# Source this file from each library's build-android.sh.
#
# Requires:
#   ANDROID_NDK_HOME — path to Android NDK (r26+)
#
# Sets:
#   CC, CXX, AR, AS, STRIP, RANLIB, LD, NM
#   ANDROID_TRIPLE, ANDROID_API, ANDROID_TOOLCHAIN
#   CFLAGS, CXXFLAGS, LDFLAGS (base values — scripts can append)

set -euo pipefail

if [ -z "${ANDROID_NDK_HOME:-}" ]; then
    echo "Error: ANDROID_NDK_HOME not set."
    echo "Install Android NDK (r26+) and export ANDROID_NDK_HOME=/path/to/ndk"
    exit 1
fi

export ANDROID_API="${ANDROID_API:-30}"
export ANDROID_TRIPLE="aarch64-linux-android"
export ANDROID_ABI="arm64-v8a"

# Detect host platform for prebuilt toolchain path
case "$(uname -s)" in
    Linux)  HOST_TAG="linux-x86_64" ;;
    Darwin) HOST_TAG="darwin-x86_64" ;;
    *)      echo "Unsupported host OS"; exit 1 ;;
esac

export ANDROID_TOOLCHAIN="${ANDROID_NDK_HOME}/toolchains/llvm/prebuilt/${HOST_TAG}"

# Clang uses a versioned target triple for the compiler
export CC="${ANDROID_TOOLCHAIN}/bin/${ANDROID_TRIPLE}${ANDROID_API}-clang"
export CXX="${ANDROID_TOOLCHAIN}/bin/${ANDROID_TRIPLE}${ANDROID_API}-clang++"

# LLVM tools (not triple-prefixed)
export AR="${ANDROID_TOOLCHAIN}/bin/llvm-ar"
export AS="${CC}"
export LD="${ANDROID_TOOLCHAIN}/bin/ld"
export NM="${ANDROID_TOOLCHAIN}/bin/llvm-nm"
export STRIP="${ANDROID_TOOLCHAIN}/bin/llvm-strip"
export RANLIB="${ANDROID_TOOLCHAIN}/bin/llvm-ranlib"

# Base flags
# -fPIC is required for shared libraries on Android
# No CPU-specific flags needed — clang defaults are fine for ARM64
export CFLAGS="-O2 -fPIC"
export CXXFLAGS="-O2 -fPIC"
export LDFLAGS=""

# pkg-config should not find host libraries
export PKG_CONFIG_LIBDIR=""
export PKG_CONFIG_PATH=""

echo "Android NDK toolchain: ${ANDROID_TOOLCHAIN}"
echo "Target: ${ANDROID_TRIPLE} (API ${ANDROID_API})"
echo "CC: ${CC}"
