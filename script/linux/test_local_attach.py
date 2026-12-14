#!/usr/bin/python3
"""GitHub Actions: exercise the release attach client and two disposable local CLI panes."""

import fcntl
import os
from pathlib import Path
import pty
import select
import shlex
import shutil
import signal
import struct
import subprocess
import sys
import termios
import time
import tty


def fixture():
    executable = Path(sys.argv[0])
    tty.setraw(0)
    os.write(1, b"\x1b[?1049h\x1b[2J")
    previous = None
    while True:
        size = os.get_terminal_size()
        if size != previous:
            value = f"{size.columns}x{size.lines}"
            executable.with_suffix(".tmp").write_text(value)
            executable.with_suffix(".tmp").replace(executable.with_suffix(".size"))
            os.write(1, f"\x1b[H{executable.name}-{value}    ".encode())
            previous = size
        if select.select([0], [], [], 0.1)[0]:
            with executable.with_suffix(".input").open("ab") as log:
                log.write(os.read(0, 1024))


def verify_local_attach(binary, environment, process, output, shell_ready, wait_for):
    from test_terminal_image_isolation import type_command

    def sessions():
        listing = subprocess.run([binary, "attach", "--list"], env=environment, timeout=12,
                                 check=True, text=True, capture_output=True).stdout
        (output / "attach-list.txt").write_text(listing)
        return {agent: number for number, _, agent, *_ in
                (line.split("\t") for line in listing.splitlines() if line.count("\t") == 5)}

    if sessions():
        raise RuntimeError("Ordinary terminal programs appeared as CLI agents")
    original = {}
    for name in ("codex", "claude"):
        command = output / name
        shutil.copyfile(__file__, command)
        command.chmod(0o700)
        count = len(set(shell_ready.read_text().splitlines()))
        subprocess.run(["xdotool", "key", "--clearmodifiers", "ctrl+shift+t"], check=True)
        wait_for(lambda: len(set(shell_ready.read_text().splitlines())) > count,
                 process, f"{name} shell")
        time.sleep(3)
        type_command(shlex.quote(str(command)))
        size = command.with_suffix(".size")
        wait_for(size.exists, process, f"{name} fixture")
        original[name] = size.read_text()

    wait_for(lambda: sessions().keys() == {"Codex", "Claude Code"}, process, "both CLI panes")
    number = sessions()["Codex"]
    pid, fd = pty.fork()
    if pid == 0:
        fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", 18, 42, 0, 0))
        os.execve(binary, [str(binary), "attach", number], dict(environment, TERM="xterm-256color"))

    def expect(text):
        data = bytearray()
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline and process.poll() is None:
            if select.select([fd], [], [], 0.2)[0]:
                chunk = os.read(fd, 65536)
                with (output / "attach-frames.log").open("ab") as log:
                    log.write(chunk)
                data.extend(chunk)
                if text in data:
                    return
        raise RuntimeError(f"Missing attach frame: {text!r}")

    def restored(name):
        return (output / (name + ".size")).read_text() == original[name]

    try:
        expect(b"codex-42x17")
        if not restored("claude"):
            raise RuntimeError("Resizing Codex affected the other tab")
        os.write(fd, b"x")
        wait_for(lambda: (output / "codex.input").exists() and b"x" in (output / "codex.input").read_bytes(),
                 process, "Codex input")
        os.write(fd, b"\x02n")
        expect(b"claude-42x17")
        wait_for(lambda: restored("codex"), process, "Codex size restoration")
        os.write(fd, b"y")
        wait_for(lambda: (output / "claude.input").exists() and b"y" in (output / "claude.input").read_bytes(),
                 process, "Claude input")
        if b"y" in (output / "codex.input").read_bytes():
            raise RuntimeError("Input went to the previous pane")
        os.write(fd, b"\x02d")
        wait_for(lambda: restored("claude"), process, "Claude size restoration")
        _, status = wait_for(lambda: exited(pid), process, "clean client exit")
        pid = None
        if status != 0:
            raise RuntimeError(f"Attach client exited with wait status {status}")
    finally:
        os.close(fd)
        if pid is not None:
            os.kill(pid, signal.SIGKILL)
            os.waitpid(pid, 0)
    print("PASS: two local CLI tabs, live frames, input, switching and size restoration")


def exited(pid):
    result = os.waitpid(pid, os.WNOHANG)
    return result if result[0] else None


if __name__ == "__main__":
    if os.environ.get("GITHUB_ACTIONS") != "true" or Path(sys.argv[0]).name not in {"codex", "claude"}:
        raise RuntimeError("Run this fixture only through the GitHub Actions release check")
    fixture()
