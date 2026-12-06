# snaptap

Kernel-level snap tap. Works with DirectInput and RawInput games — input is intercepted before any application sees it.

> **Warning:** kernel-level input interception may trigger anti-cheat bans in some games.
> Counter-Strike 2 (VAC + CS2 anti-cheat) is known to flag both Interception (Windows) and evdev-grab (Linux) tools.
> Use at your own risk. Safe for games without kernel anti-cheat (e.g. most racing sims).

## How it works

When two opposing keys are held simultaneously, the older one is synthetically released and restored on key-up.
Pairs are fully independent: holding `Up` does not affect `Left`/`Right` snap tap.

Pairs: `A/D`, `W/S`, `Left/Right`, `Up/Down`.

---

## Windows

Uses the [Interception](https://github.com/oblitum/Interception/releases) driver — hooks into the keyboard driver stack below DirectInput/RawInput.

### Prerequisites

**Build machine (Linux)**

- `mingw-w64-gcc` - linker for the Windows GNU target
- Rust target `x86_64-pc-windows-gnu`

```zsh
sudo pacman -S mingw-w64-gcc
rustup target add x86_64-pc-windows-gnu
```

**Target machine (Windows)**

- Interception driver installed and system rebooted
- `interception.dll` next to `snaptap.exe`

Install the driver (run as Administrator, then reboot):

```cmd
install-interception.exe /install
```

### Build

```zsh
cargo build --release --target x86_64-pc-windows-gnu
# -> target/x86_64-pc-windows-gnu/release/snaptap.exe
```

### Deploy

```
snaptap.exe
interception.dll
start.bat
stop.bat
```

- `start.bat` - starts snaptap, adds to autostart via Task Scheduler (requires UAC prompt)
- `stop.bat` - kills process, removes from autostart (requires UAC prompt)

The process runs hidden (`--hidden` flag). No tray icon, no console window.

---

## Linux

Uses evdev + uinput — grabs real keyboard devices exclusively and forwards events through a virtual device.
Works on any Linux system with Wayland or X11 (tested on Niri, also compatible with Hyprland, Sway, GNOME, KDE).

### Prerequisites

Rust toolchain (`cargo`). Ensure the uinput module is loaded:

```zsh
sudo modprobe uinput
echo uinput | sudo tee /etc/modules-load.d/uinput.conf   # persistent
```

### Build and install

```zsh
cargo build --release
sudo ./target/release/snaptap install
```

`install` copies the binary to `/usr/local/bin/snaptap`, enables and starts `snaptap.service`
(root, required for EVIOCGRAB), adds a "SnapTap" entry to the app menu and opens the web UI.
Run it again after rebuilding to update.

```zsh
snaptap open              # open the web UI
sudo snaptap uninstall    # stop and remove everything except the config
journalctl -u snaptap -f  # logs
```

### Web UI

The daemon serves it on <http://127.0.0.1:7878> (localhost only):

- click two keys on the keyboard to pair them, label or remove pairs in the list;
- **Turn off / Turn on** releases or re-grabs the keyboards without stopping the daemon;
- **Kill** stops the daemon and the UI; it stays stopped until `sudo systemctl start snaptap` or reboot.

Pairs are stored in `/etc/snaptap/config.json` (override with `SNAPTAP_CONFIG`).
After editing it by hand: `sudo systemctl reload snaptap`.

Keyboards plugged in later are grabbed automatically; a disconnected keyboard is dropped and its held keys released.
