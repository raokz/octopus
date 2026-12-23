#!/usr/bin/env bash
# Leaves in dist/ the three files of a release.
set -euo pipefail
cd "$(dirname "$0")/.."

target=x86_64-unknown-linux-musl
version=$(cargo metadata --format-version 1 --no-deps |
    jq --raw-output '.packages[] | select(.name == "octopus") | .version')
[ -n "$version" ] || { echo "no version in Cargo.toml" >&2; exit 1; }
grep --quiet '^VERSION=dev$' install.sh || { echo "install.sh has no VERSION=dev" >&2; exit 1; }

cargo build --release --locked --package octopus --target "$target"
program=${CARGO_TARGET_DIR:-target}/$target/release/octopus
# It has to work in a system with other libraries.
grep --quiet static <<<"$(file "$program")" || { echo "$program is not static" >&2; exit 1; }

rm -rf dist
mkdir dist
sed "s/^VERSION=dev$/VERSION=$version/" install.sh >dist/install.sh
install -m 755 "$program" dist/octopus
(cd dist && sha256sum install.sh octopus >SHA256SUMS)
echo "dist/ has version $version"
