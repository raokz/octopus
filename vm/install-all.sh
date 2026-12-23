#!/usr/bin/env bash
# Installs, breaks and boots, with three virtual machines at a time.
#
#   vm/install-all.sh [folder to keep]
set -uo pipefail
cd "$(dirname "$0")/.." || exit
cache=${XDG_CACHE_HOME:-$HOME/.cache}/octopus-vm
mkdir -p "$cache"
if [ $# -gt 0 ]; then
    run=$1
    mkdir -p "$run"
else
    run=$(mktemp -d "$cache/run.XXXX")
fi
cargo test -p octopus-system --test install --no-run || exit 1

one() {
    local kind=$1 folder=$run/$2 name=$3 start=$SECONDS result=FAILED
    mkdir -p "$folder"
    if [ "$kind" = install ]; then
        VM_LINES=40 vm/install.sh "$folder" "$name"
    else
        python3 vm/boot.py "$folder" "$name"
    fi >"$folder/$name.out" 2>&1 && result=ok
    echo "$result  $kind  $name  $((SECONDS - start)) s"
    [ "$result" = ok ] || { cut -c1-600 "$folder/$name.out"; return 1; }
}
export -f one
export run
together() { printf '%s\n' "$@" | xargs -P 3 -I{} bash -c 'one {}' || bad=1; }

bad=0
together \
    'install pc this_pc' \
    'install old over_an_old_system' \
    'install two on_two_empty_disks' \
    'install killed killed_at_every_step' \
    'install cut a_cut_network_can_be_retried' \
    'install missing a_missing_package_touches_nothing' \
    'install full a_full_disk_says_so' \
    'install closed a_closed_terminal_leaves_whole_tables'
together 'boot pc normal' 'boot pc lts' 'boot pc no_home' 'boot pc windows' 'boot two automatic' \
    'boot old normal'
together 'install pc renew_boot'
together 'boot pc renewed'

[ $bad = 0 ] || { echo "something failed; everything is in $run"; exit 1; }
echo "all of them passed in $SECONDS s"
[ $# -gt 0 ] || rm -r "$run"
