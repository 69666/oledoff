**English** | [Русский](README.ru.md)

# OledOff

OledOff protects your OLED screen from burn-in. When you stop using the computer, it smoothly dims the screen and then fades it to pure black. The monitor itself stays on.

![OledOff dimming the screen](assets/demo.gif)

![OledOff settings window](assets/settings-en.png)

## Features

- Dims after a pause, then goes pure black. You set both delays and the fade speed.
- Night schedule and battery mode with their own delays.
- "Blank now" hotkey (Ctrl+Alt+B by default) and a screen corner that does the same when you hold the mouse there.
- Mouse threshold: a small bump of the mouse does not wake the screen.
- Stays awake during video, calls and sound, in full-screen apps, and for any programs you list.
- Dims the taskbar, and can hide desktop icons.
- Autostart through a Task Scheduler task, no administrator rights needed.
- Interface in English, Russian and Chinese.
- ThinkPad only: a "Red dot" section, if you unzip [ThinkPad Red Dot Off](https://github.com/69666/thinkpad-reddot/releases/latest) into a folder named `reddot` next to the exe.

## Light on the system

- One exe, about 300 KB.
- About 1.5 MB of private memory when idle.
- One thread (two or three while the "call or sound" option is on).
- No network, no administrator rights, no hooks into your input, no services.

## Install

Tested on Windows 10 x64 (not yet on Windows 11).

1. Download `OledOff.exe` from [Releases](https://github.com/69666/oledoff/releases).
2. Put it in any folder and run it.
3. To open settings, click the tray icon near the clock, or just run `OledOff.exe` a second time.

Settings are saved to `OledOff.ini` next to the exe.

The exe is not code-signed, so Windows SmartScreen may warn you on first run. Click "More info", then "Run anyway".

## Uninstall

Turn off autostart in the settings window, choose "Exit" from the tray menu, and delete the folder.

## Build

```
cd oled-lite
cargo build --release
```

The result is `oled-lite\target\release\OledOff.exe`.

## Thanks

The idea and the feature set come from [OLED-Engine](https://github.com/dxrksin/OLED-Engine), an AutoHotkey script by dxrksin (MIT). OledOff is a separate rewrite in Rust.

## License

MIT, see [LICENSE](LICENSE).
