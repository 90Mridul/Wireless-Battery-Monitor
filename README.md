# Wireless Battery (Rust Edition)

An ultra-lightweight, native Win32 Rust rewrite of **Wireless Device Battery Monitor** focused on **minimum RAM usage**, **least privilege**, **zero GDI/handle leaks**, and **rock-solid Windows 10/11 taskbar & virtual desktop behavior**.

## Key Improvements

1. **Minimum RAM & Tiny Binary**:
   - Written in pure Rust against `windows-sys` with zero runtime dependencies, no Electron/WebView, and no async runtime bloat.
   - Compiled with `opt-level = "z"`, `lto = true`, `panic = "abort"`, and `strip = true`.
2. **Taskbar, Fullscreen & Virtual Desktop Fixes**:
   - **Anchored to the taskbar**: Uses a layered taskbar child window when supported, so it follows taskbar visibility and virtual desktops; the popup fallback checks desktop changes and re-anchors promptly.
   - **Follows fullscreen behavior**: The widget stays in the taskbar's Z-order band, so fullscreen windows naturally cover it and ordinary window switches don't make it flash.
   - **Right-click menu always visible**: Hosts `TrackPopupMenuEx` on a `HWND_TOPMOST` window with `SetForegroundWindow` and clamps the anchor above the taskbar so the menu never opens behind `Shell_TrayWnd`.
3. **Least Privilege, Resource Efficiency & Safety**:
   - **Standard User (`asInvoker`)**: Embedded manifest never requests Administrator/UAC privileges.
   - **Local Storage**: Settings stored in `%AppData%\WirelessBattery\config.ini` (plus DPAPI `CryptProtectData`/`CryptUnprotectData` helpers).
   - **Event-Driven**: Waits on a Win32 event + `WM_POWERBROADCAST` + `WM_DEVICECHANGE` + slow configurable `WM_TIMER` (default 5 min) — no tight polling loops.
   - **Zero Handle/GDI Leaks**: Deterministic RAII wrappers (`Drop`) for all `HANDLE`, `HDC`, `HBITMAP`, `HFONT`, and `HICON` resources.
   - **Graceful Recovery**: `catch_unwind` around device polling; never crashes Explorer.
   - **Clean Exit & Uninstall**: Clear `Exit` menu item and `--uninstall` flag to remove startup registry entries (`HKCU\...\Run`) and `%AppData%\WirelessBattery`.
   - **Zero Telemetry / Network Calls**: 100% offline.

## Build & Run

```powershell
cargo build --release --target-dir target\exit-fix-build
.\target\exit-fix-build\release\wireless-battery.exe
```

### Windows installer

Build the release executable with the command above, then compile `installer.iss` with Inno Setup. The per-user installer adds a Start Menu shortcut and an entry in **Settings > Apps > Installed apps**. Uninstalling removes the app and its startup entry while keeping the user's configuration.

### Command-line options

```powershell
wireless-battery.exe --list       # Print detected devices & battery levels, then exit
wireless-battery.exe --dump       # Dump all HID collections
wireless-battery.exe --quit       # Close the running instance
wireless-battery.exe --uninstall  # Remove HKCU startup entry & %AppData%\WirelessBattery
```

### Local Code Signing (Optional)

```powershell
powershell -ExecutionPolicy Bypass -File scripts\sign-local.ps1
```
