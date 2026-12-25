#!/bin/sh
# Builds dist/mocli-<version>-x86_64-linux.tar.gz from a release build.
set -eu
cd "$(dirname "$0")/.."

version=$(sed -n '/^\[package\]/,/^\[/s/^version *= *"\(.*\)"/\1/p' Cargo.toml)
[ -n "$version" ] || { echo "no version in Cargo.toml" >&2; exit 1; }
cargo build --release --locked

name=mocli-$version-$(uname -m)-linux
staging=dist/$name
rm -rf "dist/$name"
mkdir -p "$staging"
cp target/release/mocli assets/icon.png packaging/linux/install.sh \
    packaging/linux/io.github.bennett_sh.mocli.desktop README.md THIRD-PARTY-NOTICES.txt \
    "$staging/"
tar -C dist -czf "dist/$name.tar.gz" "$name"
echo "dist/$name.tar.gz"
