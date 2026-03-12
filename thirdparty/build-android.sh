#!/usr/bin/env bash
# Build all thirdparty libraries for Android (aarch64-linux-android).
#
# Usage:
#   ./build-android.sh              # Build all libraries
#   ./build-android.sh zlib mupdf   # Build specific libraries
#
# Prerequisites:
#   - ANDROID_NDK_HOME set to NDK r26+
#   - CMake, meson, ninja on PATH
#   - Source tarballs already downloaded (run download.sh first)

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"

declare -a packages=(zlib bzip2 libpng libjpeg openjpeg jbig2dec freetype2 harfbuzz gumbo djvulibre mupdf)

for name in "${@:-${packages[@]}}" ; do
    cd "$SCRIPT_DIR/$name"
    echo "========================================"
    echo "Building ${name} for Android"
    echo "========================================"
    if [ -e android.patch ] && ! patch -R -p1 --dry-run < android.patch &>/dev/null ; then
        patch -p 1 < android.patch
    fi
    ./build-android.sh
    cd "$SCRIPT_DIR"
done

echo ""
echo "=== All thirdparty libraries built for Android ==="
echo ""
echo "Libraries are in their respective source directories."
echo "Run 'cargo ndk' to build Plato against them."
