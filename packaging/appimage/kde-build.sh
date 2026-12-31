#!/bin/sh
set -eu
version=$1
name=$2
shift 2
archive=$name-$version.tar.xz
work=$(mktemp -d)
cd "$work"
curl -sfLO --retry 3 "https://download.kde.org/stable/frameworks/${version%.*}/$archive"
grep -F "  $archive" /build/frameworks.sha256 | sha256sum -c -
tar -xf "$archive"
cmake -S "$name-$version" -B build -G Ninja \
    -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_INSTALL_PREFIX=/opt/kde \
    -DCMAKE_PREFIX_PATH="/opt/kde;$QT_FOLDER" \
    -DKDE_INSTALL_LIBDIR=lib \
    -DKDE_INSTALL_QMLDIR=qml \
    -DBUILD_TESTING=OFF \
    "$@"
cmake --build build --parallel "${JOBS:-10}"
cmake --install build > /dev/null
mkdir -p "/opt/kde/licenses/$name"
find "$name-$version" -maxdepth 1 \( -name LICENSES -o -name 'COPYING*' \) \
    -exec cp -r -t "/opt/kde/licenses/$name" {} +
rm -rf "$work"
