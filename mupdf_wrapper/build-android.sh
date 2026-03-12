#!/usr/bin/env bash
source "$(dirname "$0")/../thirdparty/android-env.sh"

BUILD_DIR=../target/mupdf_wrapper/Android
mkdir -p $BUILD_DIR
$CC $CFLAGS -I../thirdparty/mupdf/include -c mupdf_wrapper.c -o ${BUILD_DIR}/mupdf_wrapper.o
$AR -rcs ${BUILD_DIR}/libmupdf_wrapper.a ${BUILD_DIR}/mupdf_wrapper.o
echo "Built: ${BUILD_DIR}/libmupdf_wrapper.a"
