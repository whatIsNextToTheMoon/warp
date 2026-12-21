#!/usr/bin/env python3
"""Exercise the production Linux binary on a disposable GitHub Actions runner."""

from contextlib import suppress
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


class MonitorExited(RuntimeError):
    pass


def wait_for(predicate, process, description, timeout=45):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if process.poll() is not None:
            raise MonitorExited(f"strace or Warp exited before {description}: {process.returncode}")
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


def check_network(trace):
    violations = unexpected_network(trace.read_text())
    if violations:
        raise RuntimeError("Unexpected network activity:\n" + "\n".join(violations))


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
            verify_terminal_images(process, output, shell_ready, wait_for)
            verify_local_attach(binary, environment, process, output, shell_ready, wait_for)
            # Cover the startup background task window, including delayed pollers.
            deadline = time.monotonic() + 35
            while time.monotonic() < deadline:
                if process.poll() is not None:
                    raise MonitorExited(f"strace or Warp exited during observation: {process.returncode}")
                time.sleep(0.2)
        except MonitorExited as error:
            # An interrupted trace cannot pass the check, even if the partial trace is clean.
            if process.returncode == 1 and re.search(
                r"^strace: ptrace\(PTRACE_LISTEN,pid:\d+,sig:0\): Input/output error$",
                Path(log.name).read_text(errors="replace"), re.MULTILINE,
            ):
                # strace may have detached without terminating its tracees.
                with suppress(ProcessLookupError):
                    os.killpg(process.pid, signal.SIGTERM)
                check_network(trace)
                print(f"{error} (strace PTRACE_LISTEN failed)", file=sys.stderr)
                sys.exit(os.EX_TEMPFAIL)
            raise
        finally:
            if process.poll() is None:
                os.killpg(process.pid, signal.SIGTERM)
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    os.killpg(process.pid, signal.SIGKILL)
                    process.wait()
    check_network(trace)
    print("PASS: production terminal executed a command; no external connections or DNS lookups observed")


if __name__ == "__main__":
    main()
