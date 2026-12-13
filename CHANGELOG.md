# Changelog

Versions 1.x were an earlier C++ program. snaptap has since been rewritten in Rust, released as 0.2.0 and then from 2.0.0 on;
the old versions are on the [releases page](https://github.com/rozeraf/snaptap/releases).

## 2.0.0 - 2026-12-13

### Fixed

- **windows:** switching autostart works without admin rights
- **linux:** keys no longer stick after lost events

## 0.2.0 - 2026-12-13

### Added

- **breaking:** rewrite in Rust
- **linux:** grab keyboards plugged in after startup
- **linux:** web UI, configurable pairs and in-process device recovery
- **linux:** add install, uninstall and open commands
- **linux:** group devices, per-device grab switch and live key view
- **linux:** read QMK/VIA keymaps over hidraw
- **ui:** numpad and QMK/VIA keyboard layouts
- **config:** user-given device names and the ISO key
- **ui:** clearer controls, pick mode, undo, ISO layout
- **ui:** pair counter, new-pair row, quieter device rows
- **ui:** neutral colour scheme, aligned layout
- **windows:** snap tap via low-level keyboard hook
- **windows:** device list via Raw Input
- **ui:** hide per-device switches where unsupported
- **windows:** self-installing exe
- **windows:** open the UI as a browser app window
- **ui:** pressed keys keep their shape, softer panels and buttons
- logo, embedded in the UI and snaptap.exe
- **windows:** tray icon with an on/off state and a menu
- **windows:** autostart switch and uninstall in the UI
- **windows:** installer window
- installable as a PWA, logo in the Linux app menu
- remember whether snap tap is on across restarts
- **windows:** open the UI in its own window or the default browser
- **windows:** remember the place and size of the UI window
- **windows:** uninstall can delete the settings and closes the UI window
- **linux:** tray icon, app window, autostart and uninstall in the UI
- Russian and English
- **ui:** warn about games that forbid snap tap or have an anti-cheat
- **windows:** file properties, publisher and size in Installed apps

### Fixed

- **linux:** exit on device disconnect instead of busy-looping
- **windows:** recreate Interception context instead of exiting
- **ui:** legend shows a real paired key; short labels no longer wrap
- **ui:** scale the keyboard to narrow windows instead of clipping it
- **windows:** backslashes lost in browser and ProgramData paths
- **ui:** no Linux commands on Windows
- **windows:** held keys keep repeating through snap tap
- **windows:** the UI window no longer flashes at its default place
- **linux:** the app window closes after uninstalling
- **ui:** picking keys for a pair no longer moves the keyboard
- **security:** protect key presses and the parts that run as admin
- **security:** keep the port while the web server restarts
- restart the web server even when its queue is full

