#!/usr/bin/env python3
"""Check terminal-local Kitty image IDs against the production GUI on CI."""

import base64
import os
from pathlib import Path
import shlex
import subprocess
import sys
import time


def type_command(command):
    subprocess.run(["xdotool", "type", "--clearmodifiers", "--delay", "5", command], check=True)
    subprocess.run(["xdotool", "key", "--clearmodifiers", "Return"], check=True)


def fixture(color, output):
    pixel = {"red": b"\xff\x00\x00", "blue": b"\x00\x00\xff"}[color]
    payload = base64.b64encode(pixel).decode()
    image = "\x1b[6;6H\x1b_Ga=T,f=24,s=1,v=1,c=12,r=6,i=42,p=1,C=1,q=2;" + payload + "\x1b\\"
    sys.stdout.write("\x1b[?1049h\x1b[2J" + image)
    sys.stdout.flush()
    (output / (color + "-ready")).write_text("ready")
    last_request = ""
    frame = 0
    while True:
        request = output / (color + "-refresh")
        if request.exists():
            token = request.read_text()
            if token != last_request:
                sys.stdout.write(image)
                sys.stdout.flush()
                (output / (color + "-refreshed")).write_text(token)
                last_request = token
        # Repaint without re-uploading the image, so a hidden tab's overwrite is observable.
        sys.stdout.write("\x1b[1;1H" + color + " frame " + str(frame))
        sys.stdout.flush()
        frame += 1
        time.sleep(0.1)


def verify_terminal_images(process, output, shell_ready, wait_for):
    from PIL import ImageGrab

    def color_visible(expected, name):
        screenshot = ImageGrab.grab(xdisplay=os.environ["DISPLAY"]).convert("RGB")
        screenshot.save(output / (name + ".png"))
        counts = {"red": 0, "blue": 0}
        for count, (red, green, blue) in screenshot.getcolors(screenshot.width * screenshot.height):
            if red > 220 and green < 30 and blue < 30:
                counts["red"] += count
            if blue > 220 and red < 30 and green < 30:
                counts["blue"] += count
        unexpected = "red" if expected == "blue" else "blue"
        (output / (name + ".txt")).write_text(repr(counts))
        return counts[expected] > 1000 and counts[unexpected] < 100

    def assert_stable_color(expected, name):
        for frame in range(3):
            if process.poll() is not None:
                raise RuntimeError("Warp exited during terminal image isolation check")
            if not color_visible(expected, name + "-" + str(frame)):
                raise RuntimeError("Terminal image changed after another tab updated: " + name)
            time.sleep(0.2)

    command = "/usr/bin/python3 " + shlex.quote(str(Path(__file__).resolve())) + " --fixture "
    output_arg = " " + shlex.quote(str(output))
    # The result file can appear before Warp accepts keystrokes for the next prompt.
    # Submit both commands together so the fixture's leading keystrokes cannot be lost.
    command_result = output / "command-result"
    probe = "printf local-only-ok > " + shlex.quote(str(command_result))
    type_command(probe + " && " + command + "red" + output_arg)
    wait_for(lambda: color_visible("red", "first-tab"), process, "the first tab's red image")
    if command_result.read_text() != "local-only-ok":
        raise RuntimeError("Terminal command produced unexpected output")

    shell_count = len(set(shell_ready.read_text().splitlines()))
    subprocess.run(["xdotool", "key", "--clearmodifiers", "ctrl+shift+t"], check=True)
    wait_for(lambda: len(set(shell_ready.read_text().splitlines())) > shell_count,
             process, "the second tab's shell")
    time.sleep(3)
    type_command(command + "blue" + output_arg)
    wait_for(lambda: color_visible("blue", "second-tab"), process, "the second tab's blue image")

    (output / "red-refresh").write_text("1")
    wait_for((output / "red-refreshed").exists, process, "the hidden tab's image update")
    time.sleep(0.5)
    assert_stable_color("blue", "blue-after-hidden-red-update")

    subprocess.run(["xdotool", "key", "--clearmodifiers", "ctrl+Page_Up"], check=True)
    wait_for(lambda: color_visible("red", "first-tab-restored"), process, "the restored first tab")
    (output / "blue-refresh").write_text("1")
    wait_for((output / "blue-refreshed").exists, process, "the hidden blue tab's image update")
    time.sleep(0.5)
    assert_stable_color("red", "red-after-hidden-blue-update")
    print("PASS: two terminal tabs kept independent Kitty image 42 pixels across hidden-tab updates")


if __name__ == "__main__":
    if os.environ.get("GITHUB_ACTIONS") != "true" or sys.argv[1] != "--fixture":
        raise RuntimeError("Run this fixture only through the release smoke check on GitHub Actions")
    fixture(sys.argv[2], Path(sys.argv[3]))
