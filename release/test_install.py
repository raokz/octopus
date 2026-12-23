#!/usr/bin/env python3
"""Runs install.sh as a person would, against a pretend GitHub.

    release/test_install.py [part of a name]
"""

import hashlib
import http.server
import os
import pathlib
import pty
import re
import select
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import traceback
from concurrent.futures import ThreadPoolExecutor

HERE = pathlib.Path(__file__).resolve().parent.parent
PROGRAM = b"""#!/bin/bash
[ -t 0 ] && [ -t 1 ] && tty=yes || tty=no
echo "$0|$tty|$*" >>"$NOTES/octopus"
exit "$(cat "$NOTES/code" 2>/dev/null || echo 0)"
"""
SUDO = """#!/bin/bash
echo "$*" >>"$NOTES/sudo"
exec "$@"
"""
MKTEMP = """#!/bin/bash
folder=$(PATH=/usr/bin:/bin mktemp "$@") && echo "$folder" >>"$NOTES/folders" && echo "$folder"
"""


class World:
    """A folder with pretend programs, a pretend live system and a server."""

    def __init__(self, serve=True):
        self.dir = pathlib.Path(tempfile.mkdtemp(prefix="octopus-test."))
        self.files = {}
        self.requests = []
        self.publish("0.1.0")
        self.script = (HERE / "install.sh").read_text().replace(
            "\nVERSION=dev\n", "\nVERSION=0.1.0\n"
        )
        self.program("sudo", SUDO)
        self.program("mktemp", MKTEMP)
        self.root = self.dir / "root"
        (self.root / "run/archiso").mkdir(parents=True)
        (self.root / "sys/firmware/efi").mkdir(parents=True)
        self.server = http.server.ThreadingHTTPServer(
            ("127.0.0.1", 0), self.handler(), bind_and_activate=False
        )
        self.server.server_bind()
        self.url = f"http://127.0.0.1:{self.server.server_port}"
        if serve:
            self.serve()

    def serve(self):
        self.server.server_activate()
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def handler(self):
        world = self

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                world.requests.append(self.path)
                body = world.files.get(self.path)
                self.send_response(200 if body is not None else 404)
                self.send_header("Content-Length", str(len(body or b"")))
                self.end_headers()
                self.wfile.write(body or b"")

            def log_message(self, *_):
                pass

        return Handler

    def publish(self, version, program=PROGRAM):
        total = hashlib.sha256(program).hexdigest()
        other = hashlib.sha256(b"").hexdigest()
        sums = f"{other}  install.sh\n{total}  octopus\n"
        self.files[f"/v{version}/octopus"] = program
        self.files[f"/v{version}/SHA256SUMS"] = sums.encode()

    def program(self, name, text):
        path = self.dir / "bin" / name
        path.parent.mkdir(exist_ok=True)
        path.write_text(text)
        path.chmod(0o755)

    def notes(self, name):
        path = self.dir / name
        return path.read_text().splitlines() if path.exists() else []

    def env(self, **more):
        return {
            **os.environ,
            "PATH": f"{self.dir}/bin:{os.environ['PATH']}",
            "NOTES": str(self.dir),
            "OCTOPUS_URL": self.url,
            "OCTOPUS_ROOT": str(self.root),
            **more,
        }

    def run(self, *args, script=None, timeout=90, **env):
        """Pastes the command in a terminal. Gives the exit status and the text."""
        (self.dir / "install.sh").write_text(self.script if script is None else script)
        line = 'cat "$NOTES/install.sh" | bash -s -- "$@"'
        ours, theirs = pty.openpty()
        child = subprocess.Popen(
            ["setsid", "--ctty", "--wait", "bash", "-c", line, "bash", *args],
            stdin=theirs, stdout=theirs, stderr=theirs, env=self.env(**env),
        )
        os.close(theirs)
        text, end = b"", time.monotonic() + timeout
        while time.monotonic() < end:
            if select.select([ours], [], [], 0.2)[0]:
                try:
                    text += os.read(ours, 65536)
                except OSError:  # nobody has it open any more
                    break
        else:
            child.kill()
            raise AssertionError(f"it does not end: {text.decode()}")
        os.close(ours)
        return child.wait(), text.decode().replace("\r\n", "\n")

    def cut(self, script):
        """Like `run`, but many at the same time."""
        ours, theirs = pty.openpty()
        child = subprocess.run(
            ["setsid", "--ctty", "--wait", "bash", "-c", 'printf %s "$SCRIPT" | bash'],
            stdin=theirs, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
            env=self.env(SCRIPT=script), timeout=60,
        )
        os.close(theirs)
        os.close(ours)
        return child.returncode

    def left(self):
        """The folders it made that are still there."""
        return [folder for folder in self.notes("folders") if os.path.exists(folder)]

    def close(self):
        self.server.server_close()
        for folder in self.left():
            shutil.rmtree(folder)
        shutil.rmtree(self.dir)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()


def same(got, wanted):
    assert got == wanted, f"\n  got    {got!r}\n  wanted {wanted!r}"


def has(text, part):
    assert part in text, f"{part!r} is not in:\n{text}"


def nothing_ran(world):
    same((world.requests, world.notes("sudo"), world.notes("octopus")), ([], [], []))


def test_opens_with_the_keyboard_connected():
    with World() as world:
        code, text = world.run()
        same(code, 0)
        [note] = world.notes("octopus")
        path, tty, args = note.split("|")
        same((tty, args), ("yes", ""))
        assert re.fullmatch(r"/tmp/octopus\.\w{6}/octopus", path), path
        same(world.notes("sudo"), [] if os.geteuid() == 0 else [path])


def test_passes_the_arguments_and_the_exit_code():
    with World() as world:
        (world.dir / "code").write_text("7")
        code, _ = world.run("--dry-run", "two words")
        same(code, 7)
        has(world.notes("octopus")[0], "|yes|--dry-run two words")


def test_a_cut_script_runs_nothing():
    with World() as world:
        lines = world.script.splitlines(keepends=True)
        whole = len(world.script.rstrip("\n"))
        cuts = {len("".join(lines[:n])) for n in range(len(lines))}
        # the last lines, letter by letter
        cuts |= set(range(whole - 60, whole))
        assert len(cuts) > 80
        with ThreadPoolExecutor(8) as pool:
            tries = [pool.submit(world.cut, world.script[:cut]) for cut in sorted(cuts)]
            for one in tries:
                one.result()
        nothing_ran(world)


def test_a_damaged_download_is_not_run():
    for name, body in [("octopus", PROGRAM[:-9]), ("SHA256SUMS", b"<html>log in</html>")]:
        with World() as world:
            world.files[f"/v0.1.0/{name}"] = body
            code, text = world.run()
            same(code, 1)
            has(text, "La descarga llegó dañada. Probá de nuevo.")
            same((world.notes("sudo"), world.notes("octopus")), ([], []))
            same((len(world.notes("folders")), world.left()), (1, []))


def refuses(message, prepare, **env):
    with World() as world:
        prepare(world)
        code, text = world.run(**env)
        same(code, 1)
        has(text, message)
        nothing_ran(world)


def test_refuses_an_installed_system():
    refuses(
        "Esto no parece la ISO de CachyOS. Octopus se usa desde ahí, para no tocar un sistema "
        "instalado. Para ver un ejemplo, agregá al final del comando: -s -- --demo",
        lambda world: (world.root / "run/archiso").rmdir(),
    )


def test_refuses_bios():
    refuses(
        "La PC arrancó en modo BIOS. Elegí la entrada UEFI del pendrive.",
        lambda world: (world.root / "sys/firmware/efi").rmdir(),
    )


def test_refuses_other_processors():
    refuses(
        "Octopus es solo para PC de 64 bits (x86-64).",
        lambda world: world.program("uname", "#!/bin/sh\necho aarch64\n"),
    )


def test_refuses_the_script_of_the_source():
    def prepare(world):
        world.script = world.script.replace("\nVERSION=0.1.0\n", "\nVERSION=dev\n")

    refuses("releases/latest/download/install.sh", prepare)


def test_refuses_without_a_terminal():
    with World() as world:
        done = subprocess.run(
            ["setsid", "--wait", "bash"], input=world.script, env=world.env(),
            capture_output=True, text=True, timeout=30,
        )
        same(done.returncode, 1)
        has(done.stderr, "Hace falta una terminal.")
        nothing_ran(world)


def test_demo_works_anywhere_and_without_sudo():
    with World() as world:
        shutil.rmtree(world.root)
        code, _ = world.run("--demo")
        same((code, world.notes("sudo")), (0, []))
        has(world.notes("octopus")[0], "|yes|--demo")


def test_script_and_program_are_the_same_version():
    with World() as world:
        world.run()
        same(sorted(world.requests), ["/v0.1.0/SHA256SUMS", "/v0.1.0/octopus"])
        # without the variable of the tests, it is GitHub, and nothing but https
        world.program("curl", '#!/bin/sh\necho "$*" >>"$NOTES/curl"\nexit 1\n')
        world.run(OCTOPUS_URL="")
        [asked] = world.notes("curl")
        base = "https://github.com/raokz/octopus/releases/download"
        assert asked.endswith(f" {base}/v0.1.0/SHA256SUMS"), asked
        has(asked, "--proto =https ")


def test_an_older_version_can_be_asked_for():
    for asked in ["0.0.9", "v0.0.9"]:
        with World() as world:
            world.publish("0.0.9")
            code, _ = world.run(OCTOPUS_VERSION=asked)
            same(code, 0)
            same(sorted(world.requests), ["/v0.0.9/SHA256SUMS", "/v0.0.9/octopus"])


def test_waits_for_the_network():
    with World(serve=False) as world:
        threading.Timer(3, world.serve).start()
        code, _ = world.run()
        same((code, len(world.notes("octopus"))), (0, 1))


def test_offline_is_explained():
    with World(serve=False) as world:
        code, text = world.run()
        same(code, 1)
        has(text, "No se pudo bajar Octopus. ¿Hay internet?")
        has(text, f"{world.url}/v0.1.0/")
        same(world.notes("octopus"), [])
        assert len(text.splitlines()) < 6, text
        same(world.left(), [])


def test_tells_how_to_come_back():
    with World() as world:
        for code in ["0", "3"]:
            (world.dir / "code").write_text(code)
            _, text = world.run()
            before = len(world.requests)
            [again] = re.findall(r"^Para volver a entrar: (?:sudo )?(\S+)$", text, re.M)
            same(subprocess.run([again], env=world.env(), stdin=subprocess.DEVNULL).returncode, int(code))
            same(len(world.requests), before)
            shutil.rmtree(pathlib.Path(again).parent)


def test_does_not_say_it_when_it_did_not_open():
    with World() as world:
        for code in ["1", "2"]:
            (world.dir / "code").write_text(code)
            got, text = world.run()
            same(got, int(code))
            assert "volver a entrar" not in text, text
            same(world.left(), [])


def test_only_a_tag_of_main_with_its_version_is_published():
    with World() as world:
        here = world.dir / "copy"
        (here / "release").mkdir(parents=True)

        def git(*args):
            who = ["-c", "user.name=t", "-c", "user.email=t@example.invalid"]
            subprocess.run(["git", *who, *args], cwd=here, check=True, capture_output=True)

        def check(tag):
            script = here / "release/check-tag.sh"
            done = subprocess.run([script, tag], cwd="/", capture_output=True, text=True)
            return done.returncode, done.stderr.strip()

        for name in ["check-tag.sh", "version.sh"]:
            shutil.copy(HERE / "release" / name, here / "release")
        (here / "src").mkdir()
        (here / "src/main.rs").write_text("fn main() {}")
        (here / "Cargo.toml").write_text(
            '[package]\nname = "octopus"\nversion = "0.1.0"\nedition = "2024"\n'
        )
        git("init", "--initial-branch", "main")
        git("add", ".")
        git("commit", "--message", "one")
        git("update-ref", "refs/remotes/origin/main", "HEAD")
        git("commit", "--allow-empty", "--message", "two")
        same(check("v0.1.0"), (1, "this commit is not in main"))
        git("checkout", "--detach", "origin/main")
        same(check("v0.1.0"), (0, ""))
        for tag in ["v0.1.1", "0.1.0", "v0.1.0-rc1", ""]:
            same(check(tag), (1, f"the tag is '{tag}' and the version is 0.1.0"))


def main():
    wanted = sys.argv[1] if len(sys.argv) > 1 else ""
    tests = {n: f for n, f in globals().items() if n.startswith("test_") and wanted in n}
    start = time.monotonic()
    failed = 0
    with ThreadPoolExecutor(8) as pool:
        for name, running in {n: pool.submit(f) for n, f in tests.items()}.items():
            error = running.exception()
            print(f"{'FAILED' if error else 'ok'}  {name}")
            if error:
                failed += 1
                traceback.print_exception(error)
    print(f"{len(tests) - failed} passed, {failed} failed in {time.monotonic() - start:.0f} s")
    sys.exit(bool(failed or not tests))


if __name__ == "__main__":
    main()
