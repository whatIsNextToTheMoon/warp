#!/usr/bin/env python3
"""Exercise the production Linux binary on a disposable GitHub Actions runner."""

import ipaddress
import os
from pathlib import Path
import re
import shlex
import signal
import subprocess
import sys
import time

from test_local_attach import verify_local_attach
from test_terminal_image_isolation import verify_terminal_images


def wait_for(predicate, process, description, timeout=45):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if process.poll() is not None:
            raise RuntimeError(f"Warp exited before {description}: {process.returncode}")
        result = predicate()
        if result:
            return result
        time.sleep(0.2)
    raise RuntimeError(f"Timed out waiting for {description}")


def find_window():
    result = subprocess.run(
        ["xdotool", "search", "--onlyvisible", "--class", "[Ww]arp"],
        capture_output=True, text=True, check=False,
    )
    return result.stdout.splitlines()[-1] if result.returncode == 0 else None


def unexpected_network(trace):
    violations = []
    for line in trace.splitlines():
        if "AF_INET" not in line:
            continue
        # DNS via a loopback resolver is still an outbound service lookup.
        if re.search(r"(?:sin6?_port)=htons\(53\)", line):
            violations.append(line)
            continue
        addresses = re.findall(r'(?:inet_addr\(|inet_pton\(AF_INET6, )"([^"]+)"', line)
        if any(not ipaddress.ip_address(address).is_loopback for address in addresses):
            violations.append(line)
    return violations


def main():
    if os.environ.get("GITHUB_ACTIONS") != "true":
        raise RuntimeError("Run this release smoke check only on a disposable GitHub Actions runner")
    binary = Path(sys.argv[1]).resolve(strict=True)
    output = Path(os.environ["WARP_LOCAL_SMOKE_DIR"])
    output.mkdir(parents=True, exist_ok=True)
    environment = os.environ.copy()
    for name, subdir in (
        ("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"),
        ("XDG_CACHE_HOME", "cache"), ("XDG_STATE_HOME", "state"),
        ("XDG_RUNTIME_DIR", "runtime"), ("ZDOTDIR", "zsh"),
    ):
        directory = output / subdir
        directory.mkdir(mode=0o700, exist_ok=True)
        environment[name] = str(directory)
    environment.update(WARP_SHELL_PATH="/usr/bin/zsh", SHELL="/usr/bin/zsh", WINIT_UNIX_BACKEND="x11")
    settings = output / "config" / "warp-oss" / "settings.toml"
    settings.parent.mkdir(mode=0o700, exist_ok=True)
    settings.write_text("[agents.third_party]\nallow_local_cli_attach = true\n")
    shell_ready = output / "shell-ready"
    command_result = output / "command-result"
    (output / "zsh" / ".zshrc").write_text(
        "printf '%s\\n' $$ >> " + shlex.quote(str(shell_ready)) + "\n"
    )
    trace = output / "network.trace"
    with (output / "startup.log").open("w") as log:
        process = subprocess.Popen(
            ["strace", "-f", "-qq", "-s", "256", "-e", "trace=connect,sendto,sendmsg,sendmmsg",
             "-o", str(trace), str(binary)],
            stdout=log, stderr=subprocess.STDOUT, env=environment, start_new_session=True,
        )
        try:
            window = wait_for(find_window, process, "the terminal window")
            wait_for(shell_ready.exists, process, "the interactive shell")
            # The shell rc runs before Warp finishes installing its prompt hooks.
            time.sleep(3)
            subprocess.run(["xdotool", "windowfocus", "--sync", window], check=True)
            command = "printf local-only-ok > " + shlex.quote(str(command_result))
            subprocess.run(["xdotool", "type", "--clearmodifiers", "--delay", "5", command], check=True)
            subprocess.run(["xdotool", "key", "Return"], check=True)
            wait_for(command_result.exists, process, "the terminal command result")
            if command_result.read_text() != "local-only-ok":
                raise RuntimeError("Terminal command produced unexpected output")
            verify_terminal_images(process, output, shell_ready, wait_for)
            verify_local_attach(binary, environment, process, output, shell_ready, wait_for)
            # Cover the startup background task window, including delayed pollers.
            deadline = time.monotonic() + 35
            while time.monotonic() < deadline:
                if process.poll() is not None:
                    raise RuntimeError(f"Warp exited during the startup observation: {process.returncode}")
                time.sleep(0.2)
        finally:
            if process.poll() is None:
                os.killpg(process.pid, signal.SIGTERM)
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    os.killpg(process.pid, signal.SIGKILL)
                    process.wait()
    violations = unexpected_network(trace.read_text())
    if violations:
        raise RuntimeError("Unexpected network activity:\n" + "\n".join(violations))
    print("PASS: production terminal executed a command; no external connections or DNS lookups observed")


if __name__ == "__main__":
    main()
