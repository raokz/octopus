#!/usr/bin/env bash
# Makes the image of a USB stick with Ventoy and the CachyOS ISO in it. Needs
# root, for a loop device of its own.
#
#   vm/ventoy.sh <folder with ventoy-1.1.19-linux.tar.gz and cachyos.iso>
#
# Leaves ventoy.img there, for `vm/iso.py <folder> ventoy`.
set -euo pipefail
cd "$1"
version=1.1.19
archive=ventoy-$version-linux.tar.gz
sum=7eaa775fc5ecaef75ee81b5f0e98c976560db8e1d4032190ea8d70144da1e4a9
owner=$(stat --format %u:%g cachyos.iso)
image=$PWD/ventoy.img
work=$(mktemp -d)
loop=
finish() {
    mountpoint --quiet "$work/stick" && umount "$work/stick"
    [ -z "$loop" ] || losetup --detach "$loop"
    rm -r "$work"
}
trap finish EXIT

sha256sum --check --quiet <<<"$sum  $archive"
tar --extract --gzip --file "$archive" --directory "$work"
rm -f "$image"
truncate --size 8G "$image"
loop=$(losetup --find --show --partscan "$image")
# Ventoy erases what it is given: it has to be that file and nothing else.
behind=$(losetup --noheadings --output BACK-FILE "$loop")
if [[ $loop != /dev/loop* || $behind != "$image" ]]; then
    echo "$loop is not $image" >&2
    exit 1
fi
(cd "$work/ventoy-$version" && printf 'y\ny\n' | bash ./Ventoy2Disk.sh -i "$loop")
udevadm settle || true
[ -b "${loop}p1" ] || partprobe "$loop"
lsblk --output NAME,SIZE,FSTYPE,LABEL "$loop"
mkdir "$work/stick"
mount "${loop}p1" "$work/stick"
cp cachyos.iso "$work/stick/"
umount "$work/stick"
chown "$owner" "$image"
