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
        screen | grep -q "$1" && return
        sleep .25
    done
    echo "never saw: $1"
    screen
    exit 1
}
type_in() { tmux send-keys -l "$1" && sleep .3; }
press() { tmux send-keys "$@" && sleep .3; }

tmux new-session -d -x 80 -y 24 "$PWD/target/release/octopus; echo \"exit \$?\"; sleep 30"
see '1/7' 30
press Enter
see 'Hay internet' 30
press Enter
see '3/7' 5
press Tab End n && type_in 4G && press Tab && type_in FAT32 && press Tab && type_in /boot && press Enter
press End n && type_in resto && press Tab && type_in BTRFS && press Tab && type_in / && press Enter
press Tab Down Tab e Tab && type_in /home && press Enter
see 'Falta: nada' 5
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
type_in INSTALAR && press Enter
see '7/7' 90
sleep 20
screen
see 'Listo' 900
screen
press q
see 'exit 0' 20
! findmnt /mnt >/dev/null
ls /run/octopus
echo KEYBOARD-OK
