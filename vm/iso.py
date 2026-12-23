#!/usr/bin/env python3
"""Uses the command in the official CachyOS ISO, as a person would.

    vm/iso.py <folder> <case>

The ISO is read from $OCTOPUS_ISO, or ~/.cache/octopus-iso/cachyos.iso, and is
plugged in as a USB stick, where nothing gets written. The command downloads
what release/build.sh left in dist/, except in the case `published`.

The person is a tmux of 80x24 connected to a console of the machine. The disks
are new each time and stay in <folder>, for vm/boot.py.
"""

import functools
import http.server
import os
import pathlib
import re
import select
import shutil
import socket
import subprocess
import sys
import threading
import time
import tty

import boot

DIST = pathlib.Path(__file__).resolve().parent.parent / "dist"
ISO = pathlib.Path(os.environ.get("OCTOPUS_ISO") or "~/.cache/octopus-iso/cachyos.iso").expanduser()
VENTOY = ISO.with_name("ventoy.img")  # made by vm/ventoy.sh
PUBLISHED = "https://github.com/raokz/octopus/releases/latest/download/install.sh"
STICK = "BOOTSTICK"  # the serial number, which the list of disks shows

# Keys of a US keyboard, which is what the live system has.
US = {
    "/": "slash", ":": "shift+semicolon", ".": "dot", "|": "shift+backslash", " ": "spc",
    "-": "minus", "\n": "ret", "=": "equal", "_": "shift+minus",
}  # fmt: skip

# Nothing here knows about Octopus, except the last line.
INSIDE = r"""
wait_for 160 plasmashell || echo "desktop=never started"
echo "copied=$(findmnt /run/archiso/bootmnt >/dev/null && echo no || echo yes)"
echo "cmdline=$(cat /proc/cmdline)"
echo DESKTOP
# it opens by itself, late, and takes the keyboard
wait_for 60 cachyos-hello || echo "hello=never started"
echo WELCOME
wait_for 60 konsole && echo KONSOLE
wait_for 600 octopus
echo "color=$(tr '\0' '\n' <"/proc/$(pgrep -xo octopus)/environ" | sed -n 's/^COLORTERM=//p')"
echo OPENED
"""


class Files(http.server.BaseHTTPRequestHandler):
    """dist/, with the addresses GitHub would give it."""

    def do_GET(self):
        version = (DIST / "install.sh").read_text().split("\nVERSION=")[1].split("\n")[0]
        files = {f"/v{version}/{name}": name for name in ["octopus", "SHA256SUMS"]}
        name = {"/install.sh": "install.sh", **files}.get(self.path)
        if not name:
            return self.send_error(404)
        body = (DIST / name).read_bytes()
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


class Live(boot.Machine):
    def __init__(self, folder, name, memory, published=False, stick=ISO):
        folder = os.path.abspath(folder)
        os.makedirs(folder, exist_ok=True)
        for disk, size in [("a", 40 << 30), ("b", 8 << 30)]:
            with open(f"{folder}/{disk}.img", "wb") as file:
                file.truncate(size)
        shutil.copy(boot.FIRMWARE.replace("CODE", "VARS"), f"{folder}/vars.fd")
        self.tmux_name = f"octopus-iso-{os.getpid()}"
        self.command = f"curl -fsSL {PUBLISHED} | bash"
        if not published:
            server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Files)
            threading.Thread(target=server.serve_forever, daemon=True).start()
            here = f"http://10.0.2.2:{server.server_port}"
            self.command = f"curl -fsSL {here}/install.sh | OCTOPUS_URL={here} bash"
        person = f"{folder}/boot-{name}/person"
        more = [
            "-drive", f"file={stick},format=raw,if=none,id=stick,snapshot=on",
            "-device", "qemu-xhci",
            "-device", f"usb-storage,drive=stick,removable=on,bootindex=0,serial={STICK}",
            "-device", "virtio-serial-pci",
            "-chardev", f"socket,id=person,path={person},server=on,wait=off",
            "-device", "virtconsole,chardev=person",
        ]  # fmt: skip
        super().__init__(folder, name, "ab", INSIDE, memory=memory, more=more, keep=True)

    def desktop(self, before=()):
        """`before` are the keys for a menu that comes first."""
        self.wait("BdsDxe: starting", 60, "firmware")
        time.sleep(3)
        for key in before:
            self.screen()
            self.press(key)
            time.sleep(3)
        self.screen()
        self.press("ret")  # the menu of the ISO
        self.wait("DESKTOP", 170)

    def tmux(self, *args):
        done = subprocess.run(
            ["tmux", "-u", "-L", self.tmux_name, *args], capture_output=True, text=True
        )
        return done.stdout

    def shown(self):
        return self.tmux("capture-pane", "-p")

    def see(self, wanted, seconds, bad=None):
        end = time.time() + seconds
        while not re.search(wanted, self.shown()):
            if time.time() > end or (bad and re.search(bad, self.shown())):
                raise SystemExit(f"never saw {wanted!r}:\n{self.shown()}")
            time.sleep(0.2)

    def write(self, text):
        self.tmux("send-keys", "-l", text)
        time.sleep(0.4)

    def keys(self, *keys):
        """The names of tmux; anything else is typed."""
        for key in keys:
            self.tmux("send-keys", key) if key in NAMED else self.write(key)
            time.sleep(0.3)

    def log_in(self):
        self.tmux("kill-server")
        bridge = f"python3 {os.path.abspath(__file__)} --bridge {self.dir}/person"
        self.tmux("new-session", "-d", "-x", "80", "-y", "24", bridge)
        time.sleep(1)
        self.keys("Enter")
        self.see("login:", 20)
        self.keys("liveuser", "Enter")
        self.see(r"liveuser@", 20)
        self.keys("export TERM=xterm-256color; stty rows 24 cols 80; clear", "Enter")

    def to_the_disks(self):
        self.keys(self.command, "Enter")
        self.see("1/7", 60)
        self.keys("Enter")
        self.see("Hay internet", 30)
        self.keys("Enter")
        self.see("3/7", 5)
        time.sleep(1)
        disks = self.shown()
        print(disks)
        if STICK in disks or "No sé desde qué" in disks:
            raise SystemExit("the stick is in the list")

    def close(self):
        self.tmux("kill-server")
        super().close()


NAMED = {"Enter", "Tab", "Up", "Down", "Left", "Right", "End", "Home", "Escape"}


def whole(folder, name, before=(), **how):
    vm = Live(folder, name, "8G", **how)
    try:
        vm.desktop(before)
        vm.log_in()
        vm.to_the_disks()
        boot.expect(vm.answers(), copied="yes")
        vm.keys("Tab", "t", "Enter", "n", "4G", "Tab", "FAT32", "Tab", "/boot", "Enter")
        vm.keys("End", "n", "resto", "Tab", "BTRFS", "Tab", "/", "Enter")
        vm.keys("Tab", "Down", "Tab", "t", "Enter", "n", "resto", "Tab", "EXT4", "Tab", "/home")
        vm.keys("Enter")
        print(vm.shown())
        vm.keys("Right")
        vm.see("4/7", 5)
        vm.keys("Enter")
        vm.see("5/7", 5)
        time.sleep(2)
        vm.keys(boot.USER, "Tab", boot.PASSWORD, "Tab", boot.PASSWORD, "Enter")
        vm.see("6/7", 10)
        time.sleep(1)
        print(vm.shown())
        vm.keys(re.search(r"escribí: (.*?) *$", vm.shown(), re.M)[1], "Enter")
        vm.see("7/7", 120)
        start = time.time()
        vm.see("Listo", 900, bad="einten|problemas")
        print(f"installed in {time.time() - start:.0f} s\n{vm.shown()}")
        vm.keys("q")
        vm.see(r"Para volver a entrar: sudo /tmp/octopus\.\w{6}/octopus", 20)
        vm.keys('echo "mounted: $(findmnt --noheadings /mnt | wc -l)"', "Enter")
        vm.see(r"mounted: \d", 10)
        print(vm.shown())
        vm.see("mounted: 0", 1)
        vm.keys("sync", "Enter")
        time.sleep(2)
    finally:
        vm.close()
    boot.normal(folder)


def install(folder):
    whole(folder, "install")


def published(folder):
    whole(folder, "published", published=True)


def small(folder):
    """Without memory for a copy, the stick stays mounted."""
    vm = Live(folder, "small", "5G")
    try:
        vm.desktop()
        vm.log_in()
        vm.to_the_disks()
        boot.expect(vm.answers(), copied="no")
    finally:
        vm.close()


def konsole(folder):
    """In a window of the desktop, with the keyboard of the machine."""
    vm = Live(folder, "konsole", "6G")
    try:
        vm.desktop()
        vm.wait("WELCOME", 40)
        time.sleep(6)
        vm.press("ctrl+alt+t")
        vm.wait("KONSOLE", 30)
        time.sleep(4)
        for letter in vm.command + "\n":
            plain = f"shift+{letter.lower()}" if letter.isupper() else letter
            vm.press(US.get(letter, plain))
        vm.screen("typed")
        vm.wait("OPENED", 60)
        time.sleep(3)
        print(vm.screen("konsole"))
        boot.expect(vm.answers(), color="truecolor")
    finally:
        vm.close()


def ventoy(folder):
    """The ISO is a file in a stick with Ventoy: first its list, then how."""
    whole(folder, "ventoy", ("ret", "ret"), stick=ventoy_stick())


def ventoy_grub2(folder):
    """Another way it has to open it. Only until the disks."""
    vm = Live(folder, "ventoy_grub2", "8G", stick=ventoy_stick())
    try:
        vm.desktop(("ret", "down", "ret"))
        vm.log_in()
        vm.to_the_disks()
        boot.expect(vm.answers(), cmdline=lambda text: "/vtoy/" in text)
    finally:
        vm.close()


def ventoy_stick():
    if not VENTOY.exists():
        sys.exit(f"there is no {VENTOY}: vm/ventoy.sh makes it")
    return VENTOY


def bridge(path):
    """Connects this terminal to a socket."""
    link = socket.socket(socket.AF_UNIX)
    link.connect(path)
    tty.setraw(0)
    while True:
        for source in select.select([0, link], [], [])[0]:
            data = os.read(0, 65536) if source == 0 else link.recv(65536)
            if not data:
                return
            link.sendall(data) if source == 0 else os.write(1, data)


CASES = {f.__name__: f for f in (install, small, konsole, ventoy, ventoy_grub2, published)}

if __name__ == "__main__":
    print = functools.partial(print, flush=True)
    if len(sys.argv) == 3 and sys.argv[1] == "--bridge":
        sys.exit(bridge(sys.argv[2]))
    if len(sys.argv) != 3 or sys.argv[2] not in CASES:
        sys.exit(f"{__doc__}\nCases: {', '.join(CASES)}")
    if not ISO.exists():
        sys.exit(f"there is no {ISO}")
    CASES[sys.argv[2]](sys.argv[1])
    print("ok")
