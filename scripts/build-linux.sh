#!/bin/sh
# Construit les paquets Linux dans un conteneur : `scripts/build-linux.sh [amd64|arm64]` (amd64 par défaut,
# l'architecture de la plupart des PC). Les paquets arrivent dans target/linux. La publication le lance sur l'Ubuntu de
# WSL du PC (Podman). Sur le Mac (Docker), amd64 passe par l'émulation : des dizaines de minutes la première fois.
set -eu
cd "$(dirname "$0")/.."
arch=${1:-amd64}
image=kiln-linux-build-$arch
mkdir -p target/linux
# Sous Linux, Podman s'il est là (dans WSL, `docker` peut n'être que le programme de Windows).
engine=docker
if [ "$(uname)" = Linux ] && command -v podman >/dev/null; then engine=podman; fi
"$engine" build --platform "linux/$arch" -t "$image" packaging/linux
"$engine" run --rm --platform "linux/$arch" \
  -v "$PWD":/src:ro -v "$PWD/target/linux":/out \
  -v "kiln-linux-target-$arch":/target -v "kiln-linux-cargo-$arch":/usr/local/cargo/registry \
  -e CARGO_TARGET_DIR=/target -w /src "$image" sh scripts/package-linux.sh /out
