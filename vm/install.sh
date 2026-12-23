#!/usr/bin/env bash
# Runs one installation test inside a virtual machine with UEFI.
#
#   vm/install.sh <folder> <test> [size of the first disk] [size of the second]
#
# With VM_THEN, that program runs in the machine afterwards.
#
# The disks and the memory of the firmware stay in <folder>, for vm/boot.py.
# Packages are kept in ~/.cache/octopus-vm: only the first time downloads them.
set -euo pipefail
cd "$(dirname "$0")/.."
dir=$1 test=$2 first=${3:-40G} second=${4:-8G}

kernel=$(find /usr/lib/modules -maxdepth 2 -name vmlinuz | sort -V | tail -n 1)
[ -n "$kernel" ] || { echo "no kernel in /usr/lib/modules" >&2; exit 1; }
[ -w /dev/kvm ] || { echo "/dev/kvm is not available" >&2; exit 1; }
firmware=/usr/share/edk2/x64
cache=${XDG_CACHE_HOME:-$HOME/.cache}/octopus-vm
mkdir -p "$cache/packages" "$dir"
dir=$(realpath "$dir")

# Stands in for the boot program of Windows.
shell=$cache/Shell.efi
[ -e "$shell" ] || cp /usr/share/edk2-shell/x64/Shell.efi "$shell" ||
    { echo "install the package edk2-shell" >&2; exit 1; }

test_bin=$(cargo test -p octopus-system --test install --no-run --message-format=json 2>/dev/null |
    jq -r 'select(.executable != null and .target.name == "install") | .executable')
[ -e "$dir/a.img" ] || truncate -s "$first" "$dir/a.img"
[ -e "$dir/b.img" ] || truncate -s "$second" "$dir/b.img"
[ -e "$dir/vars.fd" ] || cp "$firmware/OVMF_VARS.4m.fd" "$dir/vars.fd"

# One file, so that nothing after a && could run outside of the machine.
cat >"$dir/run.sh" <<END
#!/bin/bash
export OCTOPUS_CACHE=$cache OCTOPUS_SHELL=$shell
$test_bin --ignored --exact $test --nocapture ${VM_THEN:+&& $VM_THEN}
END
chmod +x "$dir/run.sh"

flash=if=pflash,format=raw
log=$dir/$test.log
# vng needs a terminal, so `script` provides one.
script --quiet --return --command "timeout ${VM_TIMEOUT:-900} vng --run $kernel --user root \
    --disable-microvm --network user --memory ${VM_MEMORY:-6G} --cpus 6 --rwdir $cache \
    --disk $dir/a.img --disk $dir/b.img \
    --qemu-opts='-drive $flash,unit=0,readonly=on,file=$firmware/OVMF_CODE.4m.fd -drive $flash,unit=1,file=$dir/vars.fd' \
    -- $dir/run.sh" \
    "$log" </dev/null >/dev/null || true
tr -d '\r' <"$log" | grep -av '^\s*$' | tail -n "${VM_LINES:-60}"
# The guest's exit status can get lost on the way out; its last word cannot.
grep -aq '^test result: ok\. 1 passed' "$log"
