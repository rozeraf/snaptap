#!/usr/bin/env python3
"""End-to-end test of snaptap.exe: run it, install it, switch autostart, uninstall it.

Usage: python tests/windows_e2e.py path/to/snaptap.exe

For CI machines only: it needs admin rights, installs to the real system and removes snaptap
and its config. Key presses are not tested: snaptap leaves synthetic ones alone.
"""
import json
import os
import subprocess
import sys
import time
import urllib.request

DATA = os.path.expandvars(r"%ProgramData%\snaptap")
INSTALLED = os.path.expandvars(r"%ProgramFiles%\snaptap\snaptap.exe")


def api(path, method="GET"):
    with open(os.path.join(DATA, "token")) as f:
        headers = {"X-Token": f.read()}
    req = urllib.request.Request("http://127.0.0.1:7878" + path, method=method, headers=headers)
    with urllib.request.urlopen(req, timeout=30) as r:
        return json.load(r)


def wait(what, check):
    for _ in range(300):
        try:
            if check():
                print("ok:", what)
                return
        except OSError:
            pass
        time.sleep(0.1)
    sys.exit(f"timed out: {what}")


def expect(what, got, wanted):
    if got != wanted:
        sys.exit(f"{what}: got {got}, expected {wanted}")
    print("ok:", what)


def main():
    if len(sys.argv) != 2 or sys.argv[1] in ("-h", "--help"):
        sys.exit(__doc__)
    exe = os.path.abspath(sys.argv[1])

    daemon = subprocess.Popen([exe, "run"])
    wait("runs", lambda: api("/api/state")["enabled"])
    expect("switches off", api("/api/disable", "POST")["enabled"], False)
    expect("switches on", api("/api/enable", "POST")["enabled"], True)
    # Still there, so the keyboard hook could be installed.
    time.sleep(1)
    expect("keeps running", daemon.poll(), None)
    api("/api/kill", "POST")
    expect("stops", daemon.wait(timeout=10), 0)

    # With --user it doesn't open a browser.
    user = os.path.expandvars(r"%USERDOMAIN%\%USERNAME%")
    subprocess.run([exe, "install", "--no-autostart", "--user", user], check=True, timeout=120)
    wait("installed, without autostart", lambda: api("/api/state")["autostart"] is False)
    expect("autostart on", api("/api/autostart/on", "POST")["autostart"], True)
    subprocess.run([INSTALLED, "autostart", "off", user], check=True, timeout=60)
    task = subprocess.run(["schtasks", "/Query", "/TN", "snaptap", "/XML"], capture_output=True, check=True)
    expect("autostart off from the command line",
           b"<Enabled>false</Enabled>" in task.stdout.replace(b"\0", b""), True)

    api("/api/uninstall?config=delete", "POST")
    wait("uninstalled", lambda: not os.path.exists(INSTALLED) and not os.path.exists(DATA))


main()
