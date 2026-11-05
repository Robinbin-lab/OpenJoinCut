#!/usr/bin/env bash
# Rebuild the two dependencies whose current bottles target a newer macOS.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SOURCES="${1:-$ROOT/release/dependency-sources}"
# A stable, nonpersonal build prefix also keeps diagnostics out of release binaries.
BUILD="${OJC_DEPS_BUILD:-/tmp/openjoincut-deps-build}"
PREFIX="$BUILD/install"
mkdir -p "$BUILD" "$PREFIX" "$ROOT/release/overrides"
export PATH="/opt/homebrew/bin:$PATH"
export MACOSX_DEPLOYMENT_TARGET=27.0
export CFLAGS="-O2 -mmacosx-version-min=27.0 -ffile-prefix-map=$BUILD=/source/dependencies"
export CXXFLAGS="$CFLAGS"
export PKG_CONFIG_PATH="/opt/homebrew/lib/pkgconfig:/opt/homebrew/opt/libarchive/lib/pkgconfig"
tar -xf "$SOURCES/libarchive/0-libarchive-3.8.11.tar.xz" -C "$BUILD"
cd "$BUILD/libarchive-3.8.11"
./configure --prefix="$PREFIX" --disable-static --without-lzo2 --without-nettle --without-xml2 --without-openssl --with-expat
make -j4
make install
tar -xf "$SOURCES/svt-av1/0-SVT-AV1-v4.3.0.tar.bz2" -C "$BUILD"
cmake -S "$BUILD/SVT-AV1-v4.3.0" -B "$BUILD/svt-build" \
  -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX="$PREFIX" \
  -DCMAKE_OSX_DEPLOYMENT_TARGET=27.0 -DBUILD_SHARED_LIBS=ON -DBUILD_APPS=OFF -DBUILD_TESTING=OFF
cmake --build "$BUILD/svt-build" -j4
cmake --install "$BUILD/svt-build"
cp -L "$PREFIX/lib/libarchive.13.dylib" "$PREFIX/lib/libSvtAv1Enc.4.3.0.dylib" "$ROOT/release/overrides/"
