#!/bin/sh
set -eu
cd "$(dirname "$0")/../.."
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n1)
output=${1-target/appimage}
mkdir -p "$output"
podman build \
    --file packaging/appimage/Containerfile \
    --ignorefile packaging/appimage/Containerfile.containerignore \
    --build-arg "VERSION=$version" \
    --jobs 3 \
    --layers \
    --output "type=local,dest=$output" \
    .
echo "$output/linux-legion-toolkit-$version-x86_64.AppImage"
