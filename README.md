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

- click two keys on the keyboard to pair them; in the list, click a key to change it, label or remove a pair (with undo);
- ANSI and ISO layouts; QMK/VIA keyboards can show their own (see below);
- the switch next to the status releases or re-grabs the keyboards without stopping the daemon;
- **⋯ → Stop snaptap service** ends the daemon and the UI; it stays stopped until `sudo systemctl start snaptap` or reboot.

Pairs are stored in `/etc/snaptap/config.json` (override with `SNAPTAP_CONFIG`).
After editing it by hand: `sudo systemctl reload snaptap`.

Keyboards plugged in later are grabbed automatically; a disconnected keyboard is dropped and its held keys released.

The **Devices** list groups event nodes per physical device and shows which one each key press comes from.
Some mice (wireless receivers especially) also expose keyboard interfaces and can't be told apart from a keyboard
automatically; switch snap tap off for them there (stored as `"ignore": ["vendor:product"]` in the config; the device
keeps working, just without snap tap). Devices can be renamed (`"names": {"vendor:product": "name"}`).

### QMK / VIA keyboards (experimental)

If a keyboard exposes a QMK raw HID (VIA) interface, the UI offers its own layout as a tab next to *Standard*:
the physical layout comes from the [VIA keyboard database](https://github.com/the-via/keyboards) (served by usevia.app)
and the key behind each position is read from layer 0 of the keyboard's dynamic keymap over hidraw.

> **Disclaimer.** This was written from the VIA/QMK sources and tested only against a simulated keyboard, never a real
> VIA keyboard. Expect rough edges: keys that aren't a single plain key on layer 0 (layer switches, macros, mod-taps,
> RGB controls) show up blank, rotated layouts may render imperfectly, and layout options default to the first choice
> until you pick yours. Only keyboards with VIA firmware and an entry in the VIA database are supported.
> Opening a VIA tab makes your browser download the definition from usevia.app, which reveals the keyboard's USB
> vendor/product ID to that site. Snap tap itself does not depend on any of this; it keeps working with the standard layout.
