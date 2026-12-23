#!/usr/bin/env python3
"""Boots what vm/install.sh left and checks it from inside.

    vm/boot.py <folder> <boot>

The disks are not changed. The questions get in as a systemd unit, through the
firmware (SMBIOS type 11), so the system under test is exactly the installed
one; the answers come back through the second serial port.
"""

import base64
import json
import os
import shutil
import socket
import subprocess
import sys
import time

FIRMWARE = "/usr/share/edk2/x64/OVMF_CODE.4m.fd"
USER, PASSWORD = "ana", "Ñu:1'2 x"

# Keys of a Latin American keyboard, by the name QEMU gives them.
KEYS = {
    "Ñ": "shift+semicolon", ":": "shift+dot", "'": "minus", " ": "spc",
    "\n": "ret", ">": "shift+less", "/": "shift+7",
}  # fmt: skip

COMMON = r"""
exec >/dev/ttyS1 2>&1
echo
wait_for() { for _ in $(seq "$1"); do pgrep -x "$2" >/dev/null && return; sleep .5; done; false; }
"""
SESSION = r"""
wait_for 120 mango || echo "mango=never started"
sleep 5
ana() { systemctl --user --machine=ana@ "$@"; }
echo "user=$(ps -o user= -C mango | sort -u)"
echo "target=$(ana is-active mango-session.target)"
echo "failed=$(systemctl --failed --plain --no-legend | cut -d' ' -f1 | xargs) $(ana --failed --plain --no-legend | cut -d' ' -f1 | xargs)"
echo "kernel=$(uname -r)"
# it starts when something asks for it
runuser -u ana -- env XDG_RUNTIME_DIR="/run/user/$(id -u ana)" wpctl status >/dev/null 2>&1
echo "sound=$(ana is-active pipewire wireplumber | xargs)"
# the address of the network comes through port 68 (546 with IPv6)
echo "ports=$(ss -Hltun | awk '{print $1, $5}' | grep -v ':68$\|:546$' | xargs)"
for _ in 1 2 3; do
    timeout 30 pacman -Sy >/dev/null 2>/tmp/sync && lists=yes && break
    rm -f /var/lib/pacman/db.lck
done
echo "updates=$([ "$lists" ] && pacman -Sup --print-format %n >/dev/null && echo resolved || head -n 1 /tmp/sync)"
"""
TYPED = r"""
wait_for 120 tuigreet && sleep 2 && echo GREETER
""" + SESSION + r"""
echo READY
wait_for 30 kitty && echo "terminal=opened"
echo END
"""
AUTOMATIC = SESSION + r"""
pgrep -x tuigreet >/dev/null && echo "greeter=too early"
pkill -x mango
wait_for 30 tuigreet && echo "greeter=asks"
echo END
"""
EMERGENCY = r"""
echo "seconds=$(cut -d. -f1 /proc/uptime)"
sleep 3; echo EMERGENCY
"""


class Machine:
    """With `keep`, what is written to the disks and to the firmware stays."""

    def __init__(
        self, folder, name, disks, script, target="graphical", memory="6G", more=(), keep=False
    ):
        self.folder = os.path.abspath(folder)
        self.dir = f"{self.folder}/boot-{name}"
        shutil.rmtree(self.dir, ignore_errors=True)
        os.makedirs(self.dir)
        firmware = f"{self.folder}/vars.fd"
        if not keep:
            firmware = shutil.copy(firmware, f"{self.dir}/vars.fd")
        self.shots = 0
        self.started = time.time()
        unit = (
            "[Unit]\nDefaultDependencies=no\n[Service]\nType=exec\n"
            f'ExecStart=/bin/bash -c "echo {encode(COMMON + script)} | base64 -d | bash"\n'
        )
        wants = "[Unit]\nWants=octopus-check.service\n"
        credentials = {
            "systemd.extra-unit.octopus-check.service": unit,
            f"systemd.unit-dropin.{target}.target": wants,
        }
        args = ["qemu-system-x86_64", "-enable-kvm", "-machine", "q35", "-cpu", "host"]
        args += ["-m", memory, "-smp", "6", "-display", "none", "-device", "virtio-vga"]
        flash = "if=pflash,format=raw,unit"
        args += ["-drive", f"{flash}=0,readonly=on,file={FIRMWARE}"]
        args += ["-drive", f"{flash}=1,file={firmware}"]
        for disk in disks:
            path = f"{self.folder}/{disk}.img"
            snapshot = "off" if keep else "on"
            args += ["-drive", f"file={path},format=raw,if=virtio,snapshot={snapshot}"]
        args += ["-nic", "user,model=virtio-net-pci"]
        args += ["-serial", f"file:{self.dir}/firmware.txt"]
        args += ["-serial", f"file:{self.dir}/answers.txt"]
        args += ["-qmp", f"unix:{self.dir}/qmp,server=on,wait=off"]
        args += more
        for number, (credential, text) in enumerate(credentials.items()):
            path = f"{self.dir}/credential{number}"
            with open(path, "w") as file:
                file.write(f"io.systemd.credential.binary:{credential}={encode(text)}")
            args += ["-smbios", f"type=11,path={path}"]
        # what gets written goes to a temporary file, which is large
        self.process = subprocess.Popen(args, env={**os.environ, "TMPDIR": self.dir})
        self.monitor = self.connect()

    def connect(self):
        for _ in range(100):
            link = socket.socket(socket.AF_UNIX)
            try:
                link.connect(f"{self.dir}/qmp")
            except OSError:
                link.close()
                time.sleep(0.1)
                continue
            file = link.makefile("rw")
            file.readline()
            self.monitor = file
            self.ask("qmp_capabilities")
            return file
        raise SystemExit("the virtual machine did not start")

    def ask(self, command, **arguments):
        self.monitor.write(json.dumps({"execute": command, "arguments": arguments}) + "\n")
        self.monitor.flush()
        while True:
            answer = json.loads(self.monitor.readline())
            if "error" in answer:
                raise SystemExit(f"{command}: {answer['error']}")
            if "return" in answer:
                return

    def press(self, keys):
        names = [{"type": "qcode", "data": key} for key in keys.split("+")]
        self.ask("send-key", keys=names)
        time.sleep(0.1)

    def type(self, text):
        for letter in text:
            plain = f"shift+{letter.lower()}" if letter.isupper() else letter
            self.press(KEYS.get(letter, plain))

    def screen(self, name=None):
        self.shots += 1
        path = f"{self.dir}/{name or self.shots}.png"
        self.ask("screendump", filename=path, format="png")
        return path

    def read(self, name):
        with open(f"{self.dir}/{name}.txt", errors="replace") as file:
            return file.read().replace("\r", "")

    def wait(self, word, seconds, name="answers"):
        end = time.time() + seconds
        while word not in self.read(name):
            if time.time() > end or self.process.poll() is not None:
                self.screen("lost")
                raise SystemExit(f"never got to {word!r}:\n{self.read(name)[-2000:]}")
            time.sleep(0.3)

    def answers(self):
        lines = (line.split("=", 1) for line in self.read("answers").splitlines())
        return {pair[0]: pair[1].strip() for pair in lines if len(pair) == 2}

    def close(self):
        self.process.terminate()
        self.process.wait()


def encode(text):
    return base64.b64encode(text.encode()).decode()


def expect(answers, **wanted):
    wrong = {
        key: answers.get(key, "nothing")
        for key, value in wanted.items()
        if not (value(answers.get(key, "")) if callable(value) else answers.get(key) == value)
    }
    if wrong:
        raise SystemExit(f"wrong: {wrong}\nall: {answers}")


def healthy(answers, lts=False, **more):
    expect(
        answers,
        user=USER,
        target="active",
        failed="",
        sound="active active",
        ports="",
        updates="resolved",
        kernel=lambda name: "cachyos" in name and ("lts" in name) == lts,
        **more,
    )


def log_in(vm):
    vm.wait("GREETER", 90)
    vm.screen("greeter")
    vm.type(f"{USER}\n")
    time.sleep(1.5)
    vm.type(f"{PASSWORD}\n")
    vm.wait("READY", 120)
    vm.press("meta_l+ret")
    vm.wait("END", 40)
    time.sleep(2)
    vm.screen("desktop")


def menu(vm, downs):
    """It waits five seconds, and any key stops it."""
    vm.wait("BdsDxe: starting", 60, "firmware")
    time.sleep(1.5)
    vm.screen("menu")
    for _ in range(downs):
        vm.press("down")
    vm.screen("chosen")
    vm.press("ret")


def normal(folder, name="normal"):
    vm = Machine(folder, name, "ab", TYPED)
    try:
        log_in(vm)
        healthy(vm.answers(), terminal="opened")
    finally:
        vm.close()


def renewed(folder):
    normal(folder, "renewed")


def lts(folder):
    vm = Machine(folder, "lts", "ab", TYPED)
    try:
        menu(vm, 1)
        log_in(vm)
        healthy(vm.answers(), lts=True, terminal="opened")
    finally:
        vm.close()


def windows(folder):
    """A UEFI shell stands in for the boot program of Windows."""
    vm = Machine(folder, "windows", "ab", TYPED)
    try:
        menu(vm, 2)
        vm.wait("UEFI Interactive Shell", 30, "firmware")
    finally:
        vm.close()


def no_home(folder):
    vm = Machine(folder, "no_home", "a", EMERGENCY, "emergency")
    try:
        vm.wait("EMERGENCY", 90)
        vm.screen("emergency")
        vm.type(f"{PASSWORD}\n")
        time.sleep(3)
        vm.type("echo inside>/dev/ttyS1\n")
        vm.wait("inside", 15)
        vm.screen("inside")
        expect(vm.answers(), seconds=lambda text: int(text) < 30)
    finally:
        vm.close()


def automatic(folder):
    vm = Machine(folder, "automatic", "a", AUTOMATIC)
    try:
        vm.wait("END", 150)
        vm.screen("greeter")
        healthy(vm.answers(), greeter="asks")
    finally:
        vm.close()


BOOTS = {f.__name__: f for f in (normal, lts, windows, renewed, no_home, automatic)}

if __name__ == "__main__":
    if len(sys.argv) != 3 or sys.argv[2] not in BOOTS:
        sys.exit(f"{__doc__}\nBoots: {', '.join(BOOTS)}")
    BOOTS[sys.argv[2]](sys.argv[1])
    print("ok")
