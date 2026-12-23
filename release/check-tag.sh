#!/usr/bin/env bash
# Says whether this commit can be published with that tag.
#
#   release/check-tag.sh <tag>
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(release/version.sh)
if [ "$1" != "v$version" ]; then
    echo "the tag is '$1' and the version is $version" >&2
    exit 1
fi
if ! git merge-base --is-ancestor HEAD origin/main; then
    echo "this commit is not in main" >&2
    exit 1
fi
