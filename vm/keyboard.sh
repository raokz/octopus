#!/usr/bin/env bash
# Installs with the real program, typing in it as a person would.
#
#   vm/keyboard.sh <folder>
#
# It downloads every package, as in a real installation.
set -euo pipefail
cd "$(dirname "$0")/.."

if [ "${1:-}" != --inside ]; then
    cargo build --release -p octopus
    VM_THEN="$PWD/vm/keyboard.sh --inside" VM_LINES=${VM_LINES:-45} \
        vm/install.sh "$1" only_the_disks_of_this_pc
    grep -aq '^KEYBOARD-OK' "$1/only_the_disks_of_this_pc.log"
    exit
fi

# Inside the machine. /mnt hides the DNS settings of WSL, and the keys of
# CachyOS are something its live system already has.
systemd-detect-virt --quiet --vm && [ -b /dev/vda ] || { echo "only for a virtual machine" >&2; exit 1; }
export LANG=C.UTF-8
mkdir -p /run/etc/{new,work}
cp --dereference /etc/resolv.conf /run/resolv.conf
mount -t overlay -o lowerdir=/etc,upperdir=/run/etc/new,workdir=/run/etc/work overlay /etc
rm -f /etc/resolv.conf && cp /run/resolv.conf /etc/resolv.conf
mkdir -p /etc/pacman.d/gnupg
mount --bind /tmp/gnupg /etc/pacman.d/gnupg

tmux() { command tmux -u -L octopus "$@"; }
screen() { tmux capture-pane -p; }
see() {
    for _ in $(seq $(($2 * 4))); do
        grep -q "$1" <<<"$(screen)" && return
        sleep .25
    done
    echo "never saw: $1"
    screen
    exit 1
}
type_in() { tmux send-keys -l "$1" && sleep .3; }
press() { tmux send-keys "$@" && sleep .3; }

octopus=$PWD/target/release/octopus
open_it() {
    tmux new-session -d -x 80 -y 24 "$octopus; echo \"exit \$?\"; sleep 30"
    see '1/7' 30
}
to_the_disks() {
    press Enter
    see 'Hay internet' 30
    press Enter
    see '3/7' 5
}
from_the_disks() {
    see 'Falta: nada\|se conserva: si tiene' 5
    screen
    press Right
    see '4/7' 5
    press Enter
    see '5/7' 5
    sleep 2
    type_in ana && press Tab && type_in "Ñu:1'2 x" && press Tab && type_in "Ñu:1'2 x" && press Enter
    see 'ya está la carpeta' 5
    press Enter
    see '6/7' 5
    screen
    type_in "$(screen | sed -n 's/.*escribí: \(.*[^ ]\) *$/\1/p')" && press Enter
    see '7/7' 90
    see '►  Sistema base' 60
}

echo "== next to Windows, and the window is closed while it installs"
open_it
to_the_disks
press Tab End n && type_in 4G && press Tab && type_in FAT32 && press Tab && type_in /boot && press Enter
press End n && type_in resto && press Tab && type_in BTRFS && press Tab && type_in / && press Enter
press Tab Down Tab e Tab && type_in /home && press Enter
from_the_disks
sleep 5
tmux kill-server
script --quiet --command "$octopus" /run/second </dev/null >/dev/null || true
grep -a 'ya está abierto' /run/second
for _ in $(seq 600); do pgrep -x octopus >/dev/null || break; sleep .5; done
if pgrep -x octopus || findmnt /mnt; then echo "it did not close"; exit 1; fi
tail -n 90 /run/octopus/install.log | cut -c1-200
grep -q '"step":"Configure","finished":false' /run/octopus/progress.json

echo "== once more, over what was left"
mkdir -p /run/home && mount /dev/vdb1 /run/home
mv /run/home/ana/.config /run/home/ana/old-config
ln -s /mnt/another/config /run/home/ana/.config
umount /run/home
open_it
see 'sin terminar' 5
screen
press Enter
to_the_disks
press Tab End e && type_in BTRFS && press Tab && type_in / && press Enter
press Up e Tab && type_in /boot && press Enter
press Tab Down Tab e Tab && type_in /home && press Enter
from_the_disks
screen
see 'Listo' 900
screen
press q
see 'exit 0' 20
if findmnt /mnt >/dev/null; then exit 1; fi
ls /run/octopus
echo KEYBOARD-OK
