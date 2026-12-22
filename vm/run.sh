#!/usr/bin/env bash
# Runs the disk tests inside a virtual machine, on throwaway image files.
set -euo pipefail
cd "$(dirname "$0")/.."

kernel=$(find /usr/lib/modules -maxdepth 2 -name vmlinuz | sort -V | tail -n 1)
[ -n "$kernel" ] || { echo "no kernel in /usr/lib/modules" >&2; exit 1; }
[ -w /dev/kvm ] || { echo "/dev/kvm is not available" >&2; exit 1; }

test_bin=$(cargo test -p octopus-system --test vm --no-run --message-format=json |
    jq -r 'select(.executable != null and .target.name == "vm") | .executable')

# Short on purpose: the path is the serial number, limited to 20 characters.
dir=$(mktemp -d /tmp/oct.XXXX)
trap 'rm -r "$dir"' EXIT
truncate -s 64G "$dir/a.img"
truncate -s 40G "$dir/b.img"
truncate -s 8G "$dir/c.img"

# vng needs a terminal, so `script` provides one.
script --quiet --return --command "timeout ${VM_TIMEOUT:-300} vng --run $kernel --user root --memory 4G \
    --disk $dir/a.img --disk $dir/b.img --disk $dir/c.img \
    -- $test_bin --ignored --test-threads=1 $*" "$dir/log" </dev/null
# The guest's exit status can get lost on the way out; its last word cannot.
grep -q '^test result: ok\. [1-9]' "$dir/log"
