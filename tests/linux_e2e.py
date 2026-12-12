#!/usr/bin/env python3
"""End-to-end test of a Linux binary: install it, type on a virtual keyboard, uninstall it.

Usage: sudo tests/linux_e2e.py path/to/snaptap

For CI machines only: it installs to the real system and removes snaptap and its config.
"""
import fcntl
import glob
import json
import os
import struct
import subprocess
import sys
import time
import urllib.request

EV_SYN, EV_KEY = 0, 1
A, D, LEFT, RIGHT = 30, 32, 105, 106
UI_SET_EVBIT, UI_SET_KEYBIT, UI_DEV_SETUP, UI_DEV_CREATE = 0x40045564, 0x40045565, 0x405C5503, 0x5501
EVENT = struct.Struct("qqHHi")
INSTALLED = [
    "/usr/local/bin/snaptap",
    "/etc/systemd/system/snaptap.service",
    "/etc/systemd/user/snaptap-tray.service",
    "/usr/local/share/applications/snaptap.desktop",
    "/etc/snaptap",
]


def api(path, method="GET"):
    req = urllib.request.Request("http://127.0.0.1:7878" + path, method=method)
    with urllib.request.urlopen(req, timeout=5) as r:
        return json.load(r)


def wait(what, check):
    for _ in range(100):
        try:
            if result := check():
                return result
        except OSError:
            pass
        time.sleep(0.1)
    sys.exit(f"timed out: {what}")


def create_keyboard():
    fd = os.open("/dev/uinput", os.O_WRONLY)
    fcntl.ioctl(fd, UI_SET_EVBIT, EV_KEY)
    for key in (A, D, LEFT, RIGHT):
        fcntl.ioctl(fd, UI_SET_KEYBIT, key)
    fcntl.ioctl(fd, UI_DEV_SETUP, struct.pack("HHHH80sI", 3, 0x1111, 0x2222, 1, b"Test Keyboard", 0))
    fcntl.ioctl(fd, UI_DEV_CREATE)
    return fd


def node(name):
    for path in glob.glob("/sys/class/input/event*/device/name"):
        with open(path) as f:
            if f.read().strip() == name:
                return "/dev/input/" + path.split("/")[4]
    return None


def type_keys(keyboard, output, events):
    """Returns the key events that come out of snaptap, without repeats."""
    for code, value in events:
        os.write(keyboard, EVENT.pack(0, 0, EV_KEY, code, value) + EVENT.pack(0, 0, EV_SYN, 0, 0))
        time.sleep(0.05)
    time.sleep(0.3)
    got = []
    while True:
        try:
            data = os.read(output, EVENT.size)
        except BlockingIOError:
            return got
        _, _, kind, code, value = EVENT.unpack(data)
        if kind == EV_KEY and value != 2:
            got.append((code, value))


def expect(what, got, wanted):
    if got != wanted:
        sys.exit(f"{what}: got {got}, expected {wanted}")
    print("ok:", what)


def main():
    if len(sys.argv) != 2 or sys.argv[1] in ("-h", "--help"):
        sys.exit(__doc__)
    keyboard = create_keyboard()
    subprocess.run([sys.argv[1], "install"], check=True)
    wait("keyboard grabbed", lambda: any(d["id"] == "1111:2222" and d["grabbed"] for d in api("/api/state")["devices"]))
    path = wait("virtual keyboard", lambda: node("SnapTap Virtual Keyboard"))
    output = os.open(path, os.O_RDONLY | os.O_NONBLOCK)

    typed = [(A, 1), (D, 1), (D, 0), (A, 0)]
    expect("D releases A, then A returns", type_keys(keyboard, output, typed),
           [(A, 1), (A, 0), (D, 1), (D, 0), (A, 1), (A, 0)])
    api("/api/disable", "POST")
    wait("keyboard released", lambda: not api("/api/state")["devices"])
    expect("nothing comes through while off", type_keys(keyboard, output, typed), [])
    expect("autostart on", api("/api/state")["autostart"], True)

    api("/api/uninstall?config=delete", "POST")
    wait("uninstalled", lambda: not any(map(os.path.exists, INSTALLED)))
    print("ok: uninstalled")


main()
