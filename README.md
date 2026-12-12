# snaptap

Snap tap (SOCD, last key wins) for any keyboard, on Windows and Linux. One program, set up in the browser.

> **Warning:** some games forbid this, whatever the implementation. Counter-Strike 2 bans snap tap and input
> automation on its official servers, and anti-cheats can notice both the synthetic key events (Windows) and the
> virtual keyboard (Linux). Use at your own risk.

## How it works

When two opposing keys are held, the older one is released for the game and restored when the newer one goes up.
Pairs are independent: holding `Up` does not affect `Left`/`Right`.

Default pairs: `A/D`, `W/S`, `Left/Right`, `Up/Down`. Change them in the web UI.

---

## Windows

A low-level keyboard hook plus `SendInput`: no driver, no DLL, no reboot. Games that read Raw Input get the
resulting keys too. Tested on Windows 11, 64-bit.

### Install

Run `snaptap.exe` and pick the folder, autostart and a desktop shortcut, or run it without installing.
It asks for admin rights because snap tap otherwise can't work in windows that run as administrator.
To update, run the newer exe.

The exe is not signed, so SmartScreen may warn about a downloaded copy.

From a terminal:

```cmd
snaptap.exe install --dir D:\Apps\snaptap --desktop --no-autostart
snaptap.exe uninstall --delete-config
```

### Use

- The tray icon is coloured while snap tap is on and grey while it is off. Click it to open the settings,
  right-click to switch snap tap or stop snaptap. Windows 11 hides new icons behind the `^` arrow; drag it out.
- The settings open in a window of their own (with Edge, Chrome, Brave or Vivaldi; it remembers its place and size)
  and work in any browser at <http://localhost:7878>.
- **⋯** in the settings: tray icon, own window or default browser, start with Windows, stop, uninstall.
- Snap tap stays on or off across restarts, the way you left it.
- Snap tap applies to all keyboards at once: the hook can't tell them apart.

Settings are in `C:\ProgramData\snaptap\config.json`, the log in `snaptap.log` next to it. Uninstalling asks whether to delete them.

### Problems

- **The log says "Keyboard hook missed a key".** Windows dropped the hook for being too slow; snaptap puts it back.
  If it repeats, some "tweaker" has probably lowered `LowLevelHooksTimeout` in `HKCU\Control Panel\Desktop`:
  delete that value and sign in again.
- **It works in Notepad but not in a game.** The game ignores synthetic key events. There is no way around that
  without a driver.

### Build

On Arch Linux:

```zsh
sudo pacman -S mingw-w64-gcc
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
# -> target/x86_64-pc-windows-gnu/release/snaptap.exe
```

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
(root, required for EVIOCGRAB), adds a tray icon (`snaptap-tray.service`, a user unit that starts with the desktop
session) and a "SnapTap" entry in the app menu, and opens the web UI. Run it again after rebuilding to update.

The tray icon needs a desktop or panel with StatusNotifierItem support and `graphical-session.target`;
elsewhere start `snaptap tray` yourself.

```zsh
snaptap open              # start snaptap if it was stopped and open the web UI
sudo snaptap uninstall    # stop and remove everything except the config (--delete-config: that too)
journalctl -u snaptap -f  # logs
```

### Web UI

The daemon serves it on <http://127.0.0.1:7878> (localhost only):

- click two keys on the keyboard to pair them; in the list, click a key to change it, label or remove a pair (with undo);
- ANSI and ISO layouts; QMK/VIA keyboards can show their own (see below);
- the switch next to the status releases or re-grabs the keyboards without stopping the daemon, and is remembered
  across restarts;
- **⋯**: tray icon, own window (with a Chromium browser) or default browser, start at boot, stop, uninstall;
- **⋯ → Stop snaptap** ends the daemon and the UI; it stays stopped until you open SnapTap from the app menu,
  run `sudo systemctl start snaptap`, or reboot.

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
