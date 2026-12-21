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
import statistics
import struct
import subprocess
import sys
import termios
import time
import tty


BURST = b"0123456789abcdef" * 2
TYPING = b"abcdefghi"


def fixture():
    executable = Path(sys.argv[0])
    tty.setraw(0)
    os.write(1, b"\x1b[?1049h\x1b[2J")
    if executable.name == "claude":
        # Claude Code waits for the capabilities reply before emitting native turn status.
        os.write(1, b"\x1b]7501;?\x07")
        reply = bytearray()
        while not reply.endswith(b"\x07"):
            if len(reply) > 512 or not select.select([0], [], [], 8)[0]:
                raise RuntimeError(f"Missing OSC 7501 response: {reply!r}")
            reply.extend(os.read(0, 512))
        if not reply.startswith(b"\x1b]7501;?:states=") or b"question" not in reply:
            raise RuntimeError(f"Invalid OSC 7501 response: {reply!r}")
        os.write(1, b"\x1b]7501;state=working:app=claude-code\x07"
                    b"\x1b]7501;state=blocked:app=claude-code:kind=question:msg=V2hpY2ggY29sb3I/\x07")
    previous = None
    received = bytearray()
    tick = 0
    while True:
        size = os.get_terminal_size()
        if size != previous:
            value = f"{size.columns}x{size.lines}"
            with executable.with_suffix(".sizes.log").open("a") as log:
                print(f"{time.monotonic():.3f} {value}", file=log)
            executable.with_suffix(".tmp").write_text(value)
            executable.with_suffix(".tmp").replace(executable.with_suffix(".size"))
            os.write(1, f"\x1b[H{executable.name}-{value}    ".encode())
            previous = size
        streaming = received.startswith(BURST) and len(received) < len(BURST) + len(TYPING)
        if streaming:
            tick += 1
            os.write(1, f"\x1b[5;1Hstream-{tick}".encode())
        if select.select([0], [], [], 0.02 if streaming else 0.1)[0]:
            data = os.read(0, 1024)
            arrival = time.monotonic_ns()
            if not data:
                return
            with executable.with_suffix(".input").open("ab") as log:
                log.write(data)
            received.extend(data)
            if executable.name == "claude" and received == b"y":
                os.write(1, b"\x1b]7501;state=working:app=claude-code\x07"
                            b"\x1b]7501;state=done:app=claude-code\x07")
            if received == BURST:
                os.write(1, b"\x1b[3;1Hburst-received")
            elif streaming:
                marker = f"key-{len(received) - len(BURST)}"
                executable.with_suffix(".arrival").write_text(str(arrival))
                os.write(1, f"\x1b[4;1H{marker}".encode())


def verify_local_attach(binary, environment, process, output, shell_ready, wait_for):
    from test_terminal_image_isolation import type_command

    def sessions():
        listing = subprocess.run([binary, "attach", "--list"], env=environment, timeout=12,
                                 check=True, text=True, capture_output=True).stdout
        (output / "attach-list.txt").write_text(listing)
        return {agent: (number, status) for number, _, agent, status, *_ in
                (line.split("\t") for line in listing.splitlines() if line.count("\t") == 5)}

    def size_of(name):
        return (output / f"{name}.size").read_text()

    def stable_sizes(*names):
        # Warp schedules two more resizes after entering the alternate screen.
        previous = None
        since = time.monotonic()

        def sample():
            nonlocal previous, since
            sizes = {name: size_of(name) for name in names}
            now = time.monotonic()
            if sizes != previous:
                previous, since = sizes, now
            return sizes if now - since >= 2 else None

        return wait_for(sample, process, f"stable desktop sizes for {names}")

    if sessions():
        raise RuntimeError("Ordinary terminal programs appeared as CLI agents")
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
        if name == "codex":
            stable_sizes(name)  # Let the first tab finish layout before hiding it.

    wait_for(lambda: sessions().keys() == {"Codex", "Claude Code"}, process, "both CLI panes")
    wait_for(lambda: sessions()["Claude Code"][1] == "等待回答", process, "native Claude question")
    original = stable_sizes("codex", "claude")
    baseline = f"{time.monotonic():.3f} desktop sizes: {original}"
    (output / "attach-baseline.txt").write_text(baseline + "\n")
    print(baseline, flush=True)
    number = sessions()["Codex"][0]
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

    def check_desktop_size(name):
        actual = size_of(name)
        if actual != original[name]:
            raise RuntimeError(f"{name} desktop size: expected {original[name]}, got {actual}")

    def wait_for_restoration(name):
        try:
            wait_for(lambda: size_of(name) == original[name], process, f"{name} size restoration")
        except RuntimeError as error:
            raise RuntimeError(f"{error}: expected {original[name]}, got {size_of(name)}") from error

    try:
        expect(b"codex-42x17")
        check_desktop_size("claude")
        start = time.monotonic()
        os.write(fd, BURST)
        expect(b"burst-received")
        print(f"Attach 32-key echo: {(time.monotonic() - start) * 1000:.1f} ms", flush=True)
        delivered, echoed = [], []
        for index, key in enumerate(TYPING, 1):
            expect(b"stream-")
            time.sleep(0.013 * (index % 4))
            start = time.monotonic_ns()
            os.write(fd, bytes([key]))
            expect(f"key-{index}".encode())
            echoed.append((time.monotonic_ns() - start) / 1e6)
            delivered.append((int((output / "codex.arrival").read_text()) - start) / 1e6)
        print(f"Attach while streaming: median delivery {statistics.median(delivered):.1f} ms, "
              f"median echo {statistics.median(echoed):.1f} ms", flush=True)
        check_desktop_size("claude")
        tail = "x中文".encode()
        os.write(fd, tail + b"\x02ny")
        expect(b"claude-42x17")
        wait_for_restoration("codex")
        wait_for(lambda: (output / "claude.input").exists() and b"y" in (output / "claude.input").read_bytes(),
                 process, "Claude input")
        if ((output / "codex.input").read_bytes() != BURST + TYPING + tail
                or (output / "claude.input").read_bytes() != b"y"):
            raise RuntimeError("Input dropped, duplicated or sent to the wrong pane during switch")
        check_desktop_size("codex")
        os.write(fd, b"\x02d")
        wait_for_restoration("claude")
        _, status = wait_for(lambda: exited(pid), process, "clean client exit")
        pid = None
        if status != 0:
            raise RuntimeError(f"Attach client exited with wait status {status}")
    finally:
        os.close(fd)
        if pid is not None:
            os.kill(pid, signal.SIGKILL)
            os.waitpid(pid, 0)
    wait_for(lambda: sessions()["Claude Code"][1] == "完成", process, "native Claude completion")
    print("PASS: native Claude question and completion via OSC 7501 without a plugin")
    print("PASS: two local CLI tabs, live frames, input, switching and size restoration")


def exited(pid):
    result = os.waitpid(pid, os.WNOHANG)
    return result if result[0] else None


if __name__ == "__main__":
    if os.environ.get("GITHUB_ACTIONS") != "true" or Path(sys.argv[0]).name not in {"codex", "claude"}:
        raise RuntimeError("Run this fixture only through the GitHub Actions release check")
    fixture()
