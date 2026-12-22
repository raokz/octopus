#!/usr/bin/env bash
# Every installation test, three virtual machines at a time.
#
#   vm/install-all.sh [folder]
set -uo pipefail
cd "$(dirname "$0")/.."
run=${1:-$(mktemp -d "${XDG_CACHE_HOME:-$HOME/.cache}/octopus-vm/run.XXXX")}
mkdir -p "$run"
cargo test -p octopus-system --test install --no-run || exit 1

one() {
    local test=$1 folder=$run/$2 start=$SECONDS result=FAILED
    mkdir -p "$folder"
    VM_LINES=40 vm/install.sh "$folder" "$test" "${@:3}" >"$folder/$test.out" 2>&1 && result=ok
    echo "$result  $test  $((SECONDS - start)) s"
    [ "$result" = ok ] || { cut -c1-600 "$folder/$test.out"; return 1; }
}
export -f one
export run

printf '%s\n' \
    'this_pc pc' \
    'on_two_empty_disks two' \
    'killed_at_every_step killed' \
    'a_cut_network_can_be_retried cut' \
    'a_closed_terminal_leaves_whole_tables closed' \
    'a_full_disk_says_so full' \
    'a_missing_package_touches_nothing missing' |
    xargs -P 3 -I{} bash -c 'one {}'
bad=$?
[ $bad = 0 ] && echo "all of them passed; the disks are in $run"
exit $bad
