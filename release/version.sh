#!/usr/bin/env bash
# The version in Cargo.toml.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo metadata --format-version 1 --no-deps |
    jq --exit-status --raw-output '.packages[] | select(.name == "octopus") | .version'
