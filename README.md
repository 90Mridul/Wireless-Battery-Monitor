# Wireless Battery Monitor for Windows

**Wireless Battery Monitor is a free, open-source Windows 10/11 battery monitor for wireless mice, headsets, keyboards, and controllers.** See reported battery levels in a native Rust taskbar widget or system tray, review 24-hour, 7-day, and 30-day history, and get staged low-battery warnings before your next game.

[Windows releases](https://github.com/90Mridul/Wireless-Battery-Monitor/releases) · [GPL-3.0-or-later](https://www.gnu.org/licenses/gpl-3.0.html) · Built with Rust and Win32

## Features

- **Battery levels at a glance:** View reported percentages, charging state, and device type in the taskbar widget or system tray.
- **Staged low-battery warnings:** Get Windows notifications at 20%, 10%, and 5%, once per stage until charged or recovered above 25%.
- **Battery history:** Review locally recorded readings for the last 24 hours, 7 days, or 30 days from the device menu.
- **Mouse, headset, keyboard, and controller support:** Native drivers cover selected Logitech, Razer, SteelSeries, Corsair, HyperX, ASUS ROG, ATK, AULA, Cooler Master, GameSir, Glorious, Keychron, Lamzu, Rapoo, and Zowie devices, plus Bluetooth HID and XInput/PlayStation controllers. Support depends on the exact model, firmware, and connection.
- **Choose what you see:** Hide devices you do not want in the display.
- **Refresh when you need it:** Run a manual scan or select a 1, 3, 5, 10, or 30 minute polling interval. Device and power events can also trigger refreshes.
- **Start with Windows:** Enable or disable startup from the app menu.
- **Small native app:** Rust and Win32, with no browser runtime and no administrator permission required for the per-user installer.
- **Local by design:** No account, cloud sync, analytics, or telemetry. Settings and logs stay on your PC.

Device battery reporting varies by vendor. A device that does not expose battery information to Windows or its supported driver cannot show a reliable level here.

## Download and install

Download the Windows installer or portable ZIP from [GitHub Releases](https://github.com/90Mridul/Wireless-Battery-Monitor/releases).

The installer is per-user and does not require administrator rights. After launch, Wireless Battery Monitor runs in the background. Click the taskbar widget or notification-area icon to open its device window; close it with the window's **X** when you are done.

## Use the app

- Click the taskbar widget or tray icon to open the device window. Use **History** beside a device to open its battery line graph, with 24-hour, 7-day, and 30-day ranges.
- Right-click the taskbar widget or tray icon to open the quick menu.
- Switch between **Widget** and **Tray** display modes.
- Choose **Refresh Now**, set the polling interval, hide individual devices, or toggle **Start with Windows**.
- The low-battery warning defaults to 15%. The threshold is stored in `%APPDATA%\WirelessBattery\config.ini`.

## Compatibility

Wireless Battery Monitor is built for Windows 10 and Windows 11. Coverage includes vendor-specific HID readers, Bluetooth devices that report battery information to Windows, and supported XInput controllers. Brand names identify driver families; they do not guarantee support for every product from that brand.

## Frequently asked questions

### How do I check my wireless mouse battery on Windows?

Install Wireless Battery Monitor, then look for the taskbar widget or system tray icon. The app displays battery data that the mouse or its receiver reports to Windows.

### Does it work with Logitech, Razer, Xbox, or PlayStation devices?

Selected models have dedicated readers, and compatible Bluetooth HID and XInput devices can also be detected. Exact model and connection support varies; see the device driver modules in `src/drivers/`.

### Does Wireless Battery Monitor include battery history?

Yes. It stores readings locally and summarizes 24-hour, 7-day, and 30-day ranges with compact sparklines.

### Does it send device data online?

No. Device readings, settings, and logs are stored locally. The app has no account, cloud service, or telemetry.

## Build from source

Requirements: Rust and the Windows MSVC build tools.

```powershell
cargo build --release --target-dir target\exit-fix-build
.\target\exit-fix-build\release\wireless-battery.exe
```

To build the per-user Windows installer, compile `installer.iss` with Inno Setup after building the executable.

### Command-line options

```powershell
wireless-battery.exe --list       # Print detected devices and battery levels, then exit
wireless-battery.exe --dump       # Dump HID collections
wireless-battery.exe --quit       # Close the running instance
wireless-battery.exe --uninstall  # Remove startup registration and local app data
```

## Contributing

Device compatibility reports are especially useful. Include the device model, connection type (Bluetooth or receiver), and whether Windows itself shows a battery level. Please do not include serial numbers or personal device paths.

## License

GPL-3.0-or-later. See the license metadata in `Cargo.toml` and the [GNU GPL v3 text](https://www.gnu.org/licenses/gpl-3.0.html).
