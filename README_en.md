<p align="right"><a href="README.md">Русский</a> · <b>English</b></p>
<p align="center"><img src="assets/snaptap.svg" width="96" alt=""></p>
<h1 align="center">snaptap</h1>
<p align="center">Snap tap (SOCD, last key wins) for any keyboard, on Windows and Linux.<br>One small program, set up in the browser.</p>
<p align="center">
  <a href="https://github.com/rozeraf/snaptap/releases/latest/download/snaptap-windows-x86_64.exe"><b>Download for Windows</b></a> ·
  <a href="#linux"><b>Install on Linux</b></a> ·
  <a href="https://github.com/rozeraf/snaptap/releases">All releases</a> ·
  <a href="CHANGELOG.md">Changelog</a>
</p>

![The settings: a keyboard with coloured key pairs, the list of pairs and the devices](assets/screenshot_en.png)

Hold `A`, press `D`: `A` is released for the game at once, without you lifting the finger. Let go of `D` and `A` is
back. Pairs are independent, so `W`/`S` doesn't affect `A`/`D`.

- Works with any keyboard; no special hardware or firmware.
- `A/D`, `W/S` and the arrow keys are paired from the start. Click two keys to pair any others.
- Shows live what you hold and what the game sees.
- Tray icon, autostart, clean uninstall.
- In English and Russian.

> [!WARNING]
> **You can get kicked or banned.** Counter-Strike 2 forbids snap tap and input automation on its official servers.
> Other games with an anti-cheat, above all a kernel-level one (Vanguard, FACEIT, EAC, BattlEye), may notice the
> synthetic key events (Windows) or the virtual keyboard (Linux) too. Stop snaptap completely before playing them:
> **⋯ → Stop snaptap**. Use at your own risk.

## Install

### Windows

1. Download [**snaptap-windows-x86_64.exe**](https://github.com/rozeraf/snaptap/releases/latest/download/snaptap-windows-x86_64.exe) and run it.
2. The exe is not signed, so SmartScreen may stop it: **More info → Run anyway**.
3. Pick autostart and a desktop shortcut, or run it without installing.

If Smart App Control is on in Windows 11, it blocks unsigned programs and has no exceptions. An antivirus may raise a
false alarm too: snaptap hooks the keyboard and runs as administrator.

It asks for admin rights because snap tap otherwise can't work in windows that run as administrator.
Made for 64-bit Windows 10 and 11; installing and using it was tested on Windows 11.

### Linux

For x86-64 with systemd, Wayland or X11; any distribution, nothing else to install:

```sh
curl -fLo snaptap https://github.com/rozeraf/snaptap/releases/latest/download/snaptap-linux-x86_64
chmod +x snaptap
sudo ./snaptap install
```

This installs the service and the tray icon, adds "SnapTap" to the app menu and opens the settings.
You can delete the downloaded file afterwards. Tested on Arch Linux with Niri.

### Update

Download the new version and do the same again. Your settings stay.

### Uninstall

**⋯ → Uninstall snaptap…** in the settings. On Windows also from *Installed apps*, on Linux also with
`sudo snaptap uninstall`. You choose whether your settings are deleted too.

## Use

- **Tray icon:** coloured while snap tap is on, grey while it is off. Click it to open the settings, right-click to
  switch snap tap or stop snaptap. Windows 11 hides new icons behind the `^` arrow; drag it out.
- **Settings:** open in a window of their own if you have Chrome, Chromium, Edge, Brave or Vivaldi, otherwise in your
  browser. Open them from the tray icon or the app menu: the address alone lets nobody in.
- **Pairs:** click two keys on the keyboard to pair them. In the list, click a key to change it, name a pair or remove it.
- **On/off:** the switch at the top. Snaptap remembers it across restarts.
- **Devices:** shows which device each key press comes from. On Linux you can switch snap tap off for single devices,
  for example a mouse that also poses as a keyboard. On Windows it applies to all keyboards at once.
- **Language:** the RU/EN switch at the top. At first it follows your browser and system.
- **⋯:** tray icon, own window or browser, autostart, stop, uninstall.

## Problems

**Windows: it works in Notepad but not in a game.** The game ignores synthetic key events. There is no way around that
without a driver.

**Windows: the log says "Keyboard hook missed a key".** Windows dropped the hook for being too slow; snaptap puts it
back. If it repeats, some "tweaker" has probably lowered `LowLevelHooksTimeout` in `HKCU\Control Panel\Desktop`:
delete that value and sign in again.

**Linux: no tray icon.** The desktop or panel must support StatusNotifierItem (GNOME needs the AppIndicator extension)
and `graphical-session.target`; without the latter, start `snaptap tray` with your session yourself.

**Linux: "Open snaptap again" or no tray icon over SSH, VNC or xrdp.** Only the user at the computer itself gets
access to the settings. Everything else works.

**Linux: "Cannot open /dev/uinput".** Load the module, now and at every boot:

```sh
sudo modprobe uinput
echo uinput | sudo tee /etc/modules-load.d/uinput.conf
```

Something else? [Open an issue](https://github.com/rozeraf/snaptap/issues) and attach the log.

| | Windows | Linux |
|---|---|---|
| Settings | `C:\ProgramData\snaptap\config.json` | `/etc/snaptap/config.json` |
| Log | `snaptap.log` in the same folder | `journalctl -u snaptap` |
| After editing the settings by hand | stop and start snaptap (edit as administrator) | `sudo systemctl reload snaptap` |

## How it works

**Windows:** a low-level keyboard hook plus `SendInput`. No driver, no DLL, no reboot. Games that read Raw Input get
the resulting keys too.

**Linux:** evdev and uinput. The daemon grabs the keyboards exclusively and forwards their events through a virtual
one, which takes root. Keyboards plugged in later are grabbed automatically.

**Security:** the settings page shows key presses, so it is served to this computer only, and only to whoever opened it
through snaptap. Other web sites, other users and sandboxed programs get no access. It can't protect you from a program
running under your own account, which can get access the way you do. Key presses are never recorded or sent anywhere.
Found a vulnerability? Tell us in the [issues](https://github.com/rozeraf/snaptap/issues).

## QMK / VIA keyboards (experimental, Linux only)

If a keyboard exposes a QMK raw HID (VIA) interface, the UI offers its own layout as a tab next to *ANSI* and *ISO*:
the physical layout comes from the [VIA keyboard database](https://github.com/the-via/keyboards) (served by usevia.app)
and the key behind each position is read from layer 0 of the keyboard's dynamic keymap over hidraw.

> **Disclaimer.** This was written from the VIA/QMK sources and tested only against a simulated keyboard, never a real
> VIA keyboard. Expect rough edges: keys that aren't a single plain key on layer 0 (layer switches, macros, mod-taps,
> RGB controls) show up blank, rotated layouts may render imperfectly, and layout options default to the first choice
> until you pick yours. Only keyboards with VIA firmware and an entry in the VIA database are supported.
> Opening a VIA tab makes your browser download the definition from usevia.app, which reveals the keyboard's USB
> vendor/product ID to that site. Snap tap itself does not depend on any of this; it keeps working with the standard layout.

## Command line

```text
snaptap.exe install --desktop --no-autostart
snaptap.exe uninstall --delete-config

sudo snaptap install
sudo snaptap uninstall --delete-config
snaptap open
```

## Build

With a current stable [Rust](https://rustup.rs):

```sh
cargo build --release          # Linux: target/release/snaptap

# The Windows exe, from Linux; needs mingw-w64 (Arch: mingw-w64-gcc, Debian and Ubuntu: mingw-w64)
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
```

## License

[MIT](LICENSE). Licenses of the libraries used: [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).
