#![windows_subsystem = "windows"]

mod config;
mod drivers;
mod hid;
mod history;
mod history_view;
mod panel;
mod tray;
mod types;
mod widget;
mod win32_raii;

use std::collections::HashMap;
use std::ptr::null_mut;
use std::sync::{Arc, Mutex};
use windows_sys::Win32::Foundation::{
    GetLastError, SetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_DWORD,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, SetEvent, WaitForSingleObject, INFINITE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW, GetWindowRect, KillTimer,
    PostMessageW, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW, SetForegroundWindow,
    SetTimer, TrackPopupMenuEx, TranslateMessage, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING,
    MF_UNCHECKED, MSG, PBT_APMPOWERSTATUSCHANGE, PBT_APMRESUMEAUTOMATIC, TPM_BOTTOMALIGN,
    TPM_LEFTALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TPM_TOPALIGN, WM_APP, WM_DESTROY,
    WM_DEVICECHANGE, WM_DISPLAYCHANGE, WM_ENDSESSION, WM_LBUTTONUP, WM_NULL, WM_POWERBROADCAST,
    WM_RBUTTONUP, WM_SETTINGCHANGE, WM_TIMER, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};

use config::{
    is_startup_enabled, load_config, log_line, save_config, set_startup_enabled, uninstall_cleanup,
    AppConfig, DisplayMode,
};
use drivers::{dump_hid_collections, poll_all_devices, tick_ms};
use tray::{
    add_or_update_tray_icon, load_app_icon, make_percent_icon, remove_tray_icon,
    show_low_battery_balloon,
};
use types::{DeviceKind, DeviceStatus, WidgetItem};
use win32_raii::{to_wide, OwnedHandle, OwnedIcon};

const MUTEX_NAME: &str = "Local\\90Mridul_WirelessBattery_2_0_SingleInstance";
const HOST_CLASS: &str = "WirelessBatteryHostRust";

const WM_POLL_DONE: u32 = WM_APP + 1;
const WM_TRAY_BASE: u32 = WM_APP + 2;
const WM_WIDGET_CLICK: u32 = WM_APP + 3;
const WM_SECOND_INSTANCE: u32 = WM_APP + 4;
const WM_PANEL_ACTION: u32 = WM_APP + 5;

const TIMER_DEBOUNCE: usize = 1;
const TIMER_WIDGET: usize = 2;
const TIMER_AUTOPOLL: usize = 3;

const DBT_DEVICEARRIVAL: usize = 0x8000;
const DBT_DEVICEREMOVECOMPLETE: usize = 0x8004;

const ID_REFRESH: u32 = 1001;
const ID_MODE_WIDGET: u32 = 1002;
const ID_MODE_TRAY: u32 = 1003;
const ID_STARTUP: u32 = 1004;
const ID_EXIT: u32 = 1005;
const ID_POLL_BASE: u32 = 1100;
const ID_HISTORY_BASE: u32 = 1200;
const ID_DEV_BASE: u32 = 1300;

struct CachedDevice {
    status: DeviceStatus,
    missed: u32,
    last_seen_ms: u64,
    notified_stages: u8,
}

struct AppState {
    hwnd: HWND,
    inst: windows_sys::Win32::Foundation::HINSTANCE,
    cfg: AppConfig,
    devices: Vec<CachedDevice>,
    tray_ids: HashMap<String, u32>,
    tray_icons: HashMap<u32, OwnedIcon>,
    fallback_tray_active: bool,
    light_theme: bool,
    taskbar_created_msg: u32,
    refresh_evt: windows_sys::Win32::Foundation::HANDLE,
    latest_poll: Arc<Mutex<Vec<DeviceStatus>>>,
    menu_keys: Vec<String>,
    history_keys: Vec<(String, String)>,
    panel_keys: Vec<(String, String)>,
}
unsafe impl Send for AppState {}

static APP: std::sync::OnceLock<Mutex<AppState>> = std::sync::OnceLock::new();

fn is_light_theme() -> bool {
    let subkey = to_wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let val = to_wide("SystemUsesLightTheme");
    let mut hkey: HKEY = null_mut();
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return false;
        }
        let mut data = 0u32;
        let mut cb = 4u32;
        let mut typ = 0u32;
        let ok = RegQueryValueExW(
            hkey,
            val.as_ptr(),
            null_mut(),
            &mut typ,
            &mut data as *mut u32 as *mut u8,
            &mut cb,
        ) == 0
            && typ == REG_DWORD;
        RegCloseKey(hkey);
        ok && data != 0
    }
}

fn sync_ui(st: &mut AppState) {
    let mut items = Vec::new();
    for d in &st.devices {
        if st.cfg.hidden_keys.contains(&d.status.key) || !d.status.connected {
            continue;
        }
        items.push(WidgetItem {
            kind: d.status.kind,
            percent: d.status.percent,
            text: d.status.level_text.clone(),
            charging: d.status.charging,
            dim: d.status.asleep || d.missed > 0,
            low: d.status.percent >= 0
                && d.status.percent <= st.cfg.low_battery_pct
                && !d.status.charging,
            bluetooth: d.status.via == "Bluetooth",
        });
    }

    let mut use_tray = st.cfg.display_mode == DisplayMode::Tray;
    if !use_tray {
        if !widget::alive() {
            if !widget::create(st.inst, st.hwnd, WM_WIDGET_CLICK, st.light_theme) {
                use_tray = true;
            }
        }
        if !use_tray {
            widget::set_items(items.clone());
        }
    } else if widget::alive() {
        widget::destroy();
    }

    // One notification-area icon avoids Windows hiding a row of per-device icons.
    let active: Vec<_> = st
        .devices
        .iter()
        .filter(|d| d.status.connected && !st.cfg.hidden_keys.contains(&d.status.key))
        .collect();
    let (hicon, icon) = if let Some(d) = active
        .iter()
        .filter(|d| d.status.percent >= 0)
        .min_by_key(|d| d.status.percent)
    {
        let low = d.status.percent <= st.cfg.low_battery_pct && !d.status.charging;
        let icon = make_percent_icon(d.status.percent, low, d.status.charging, st.light_theme);
        let hicon = if icon.0.is_null() {
            load_app_icon(st.inst)
        } else {
            icon.0
        };
        (hicon, Some(icon))
    } else {
        (load_app_icon(st.inst), None)
    };
    let tip = if active.is_empty() {
        "Wireless Battery Monitor - No devices".to_string()
    } else {
        format!(
            "Wireless Battery Monitor - {} device(s); click to view",
            active.len()
        )
    };
    add_or_update_tray_icon(
        st.hwnd,
        1,
        WM_TRAY_BASE,
        hicon,
        &tip,
        st.fallback_tray_active,
    );
    st.fallback_tray_active = true;
    for (_, id) in st.tray_ids.drain() {
        if id != 1 {
            remove_tray_icon(st.hwnd, id);
        }
    }
    st.tray_ids.clear();
    for d in active {
        st.tray_ids.insert(d.status.key.clone(), 1);
    }
    st.tray_icons.clear();
    if let Some(icon) = icon {
        st.tray_icons.insert(1, icon);
    }
}

fn merge_poll_results(st: &mut AppState, polled: Vec<DeviceStatus>) {
    let now = tick_ms();
    let mut new_list: Vec<CachedDevice> = Vec::new();

    for fresh in polled {
        if let Some(prev) = st.devices.iter().find(|d| d.status.key == fresh.key) {
            let mut merged = fresh.clone();
            if (merged.percent < 0 || merged.asleep) && prev.status.percent >= 0 {
                merged.percent = prev.status.percent;
                merged.level_text = prev.status.level_text.clone();
                merged.asleep = true;
            }
            history::record(&merged.key, merged.percent);
            let (notified_stages, alert) =
                battery_alert(merged.percent, merged.charging, prev.notified_stages);
            if let Some(threshold) = alert {
                let id = st.tray_ids.get(&merged.key).copied().unwrap_or(1);
                show_low_battery_balloon(
                    st.hwnd,
                    id,
                    "Battery low",
                    &format!(
                        "{} is at {}% ({}% alert)",
                        merged.name, merged.percent, threshold
                    ),
                );
            }
            new_list.push(CachedDevice {
                status: merged,
                missed: 0,
                last_seen_ms: now,
                notified_stages,
            });
        } else {
            history::record(&fresh.key, fresh.percent);
            let (notified_stages, alert) = battery_alert(fresh.percent, fresh.charging, 0);
            if let Some(threshold) = alert {
                show_low_battery_balloon(
                    st.hwnd,
                    1,
                    "Battery low",
                    &format!(
                        "{} is at {}% ({}% alert)",
                        fresh.name, fresh.percent, threshold
                    ),
                );
            }
            new_list.push(CachedDevice {
                status: fresh,
                missed: 0,
                last_seen_ms: now,
                notified_stages,
            });
        }
    }

    // Keep sleeping/grace devices until grace_sec or missed_threshold expires
    for prev in &st.devices {
        if new_list.iter().any(|n| n.status.key == prev.status.key) {
            continue;
        }
        let elapsed_sec = now.saturating_sub(prev.last_seen_ms) / 1000;
        let in_grace = prev.status.grace_sec > 0 && elapsed_sec < prev.status.grace_sec as u64;
        let missed = prev.missed + 1;
        if in_grace || missed < st.cfg.missed_threshold {
            let mut kept = prev.status.clone();
            kept.asleep = true;
            new_list.push(CachedDevice {
                status: kept,
                missed,
                last_seen_ms: prev.last_seen_ms,
                notified_stages: prev.notified_stages,
            });
        }
    }

    st.devices = new_list;
    sync_ui(st);
}

fn battery_alert(percent: i32, charging: bool, previous: u8) -> (u8, Option<i32>) {
    if charging || percent > 25 {
        return (0, None);
    }
    let mut stages = previous;
    let mut alert = None;
    for (bit, threshold) in [(1, 20), (2, 10), (4, 5)] {
        if percent >= 0 && percent <= threshold {
            if stages & bit == 0 {
                alert = Some(threshold);
            }
            stages |= bit;
        }
    }
    (stages, alert)
}

pub const fn panel_message() -> u32 {
    WM_PANEL_ACTION
}

fn show_context_menu(hwnd: HWND) {
    let Some(app) = APP.get() else {
        return;
    };
    let (menu, pt, align_flag) = {
        let mut st = app.lock().unwrap();
        let m = unsafe { CreatePopupMenu() };
        if m.is_null() {
            return;
        }

        let mut keys = Vec::new();
        if st.devices.is_empty() {
            let w = to_wide("No devices detected");
            unsafe { AppendMenuW(m, MF_STRING | 1, 0, w.as_ptr()) }; // MF_GRAYED=1
        } else {
            for (idx, d) in st.devices.iter().enumerate() {
                let lvl = if !d.status.level_text.is_empty() {
                    d.status.level_text.clone()
                } else if d.status.percent >= 0 {
                    format!("{}%", d.status.percent)
                } else {
                    "?".to_string()
                };
                let label = format!(
                    "{}: {}{}",
                    d.status.name,
                    lvl,
                    if d.status.charging { " ⚡" } else { "" }
                );
                let w = to_wide(&label);
                let checked = !st.cfg.hidden_keys.contains(&d.status.key);
                let flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
                unsafe { AppendMenuW(m, flags, (ID_DEV_BASE as usize) + idx, w.as_ptr()) };
                keys.push(d.status.key.clone());
            }
        }
        st.menu_keys = keys;
        let history_menu = unsafe { CreatePopupMenu() };
        let mut history_keys = Vec::new();
        if !history_menu.is_null() {
            for (idx, d) in st.devices.iter().enumerate() {
                let label = to_wide(&d.status.name);
                unsafe {
                    AppendMenuW(
                        history_menu,
                        MF_STRING,
                        (ID_HISTORY_BASE as usize) + idx,
                        label.as_ptr(),
                    )
                };
                history_keys.push((d.status.key.clone(), d.status.name.clone()));
            }
            let label = to_wide("Battery History");
            unsafe { AppendMenuW(m, MF_POPUP, history_menu as usize, label.as_ptr()) };
        }
        st.history_keys = history_keys;

        unsafe { AppendMenuW(m, MF_SEPARATOR, 0, null_mut()) };

        let w_wid = to_wide("Taskbar Widget");
        let w_try = to_wide("Tray Icons");
        unsafe {
            AppendMenuW(
                m,
                MF_STRING
                    | if st.cfg.display_mode == DisplayMode::Widget {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    },
                ID_MODE_WIDGET as usize,
                w_wid.as_ptr(),
            );
            AppendMenuW(
                m,
                MF_STRING
                    | if st.cfg.display_mode == DisplayMode::Tray {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    },
                ID_MODE_TRAY as usize,
                w_try.as_ptr(),
            );
        }

        let sub = unsafe { CreatePopupMenu() };
        if !sub.is_null() {
            for (idx, (label, ms)) in [
                ("1 minute", 60_000u32),
                ("3 minutes", 180_000),
                ("5 minutes", 300_000),
                ("10 minutes", 600_000),
                ("30 minutes", 1_800_000),
            ]
            .iter()
            .enumerate()
            {
                let w = to_wide(label);
                let fl = MF_STRING
                    | if st.cfg.poll_interval_ms == *ms {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    };
                unsafe { AppendMenuW(sub, fl, (ID_POLL_BASE as usize) + idx, w.as_ptr()) };
            }
            let w_sub = to_wide("Refresh Interval");
            unsafe { AppendMenuW(m, MF_POPUP, sub as usize, w_sub.as_ptr()) };
        }

        let w_ref = to_wide("Refresh Now");
        let w_start = to_wide("Start with Windows");
        let w_exit = to_wide("Exit");
        unsafe {
            AppendMenuW(m, MF_STRING, ID_REFRESH as usize, w_ref.as_ptr());
            AppendMenuW(
                m,
                MF_STRING
                    | if is_startup_enabled() {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    },
                ID_STARTUP as usize,
                w_start.as_ptr(),
            );
            AppendMenuW(m, MF_SEPARATOR, 0, null_mut());
            AppendMenuW(m, MF_STRING, ID_EXIT as usize, w_exit.as_ptr());
        }

        let mut pt = POINT { x: 0, y: 0 };
        unsafe { GetCursorPos(&mut pt) };

        // Clamp Y outside taskbar bounds so menu is NEVER behind or clipped by the taskbar
        let mut align_flag = TPM_BOTTOMALIGN;
        let tb_cls = to_wide("Shell_TrayWnd");
        let taskbar = unsafe { FindWindowW(tb_cls.as_ptr(), null_mut()) };
        if !taskbar.is_null() {
            let mut tb_r = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if unsafe { GetWindowRect(taskbar, &mut tb_r) } != 0 {
                if tb_r.top <= 4 {
                    align_flag = TPM_TOPALIGN;
                    if pt.y <= tb_r.bottom {
                        pt.y = tb_r.bottom + 2;
                    }
                } else if pt.y >= tb_r.top {
                    pt.y = tb_r.top - 2;
                }
            }
        }

        (m, pt, align_flag)
    };

    // Ensure host window is topmost & foreground so TrackPopupMenuEx renders ABOVE the taskbar
    widget::ensure_menu_topmost(hwnd);
    unsafe {
        SetForegroundWindow(hwnd);
    }
    let cmd = unsafe {
        TrackPopupMenuEx(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_LEFTALIGN | align_flag,
            pt.x,
            pt.y,
            hwnd,
            null_mut(),
        )
    };
    unsafe {
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
    }

    if cmd == 0 {
        return;
    }

    let mut st = app.lock().unwrap();
    let cmd = cmd as u32;
    if cmd == ID_EXIT {
        drop(st);
        unsafe { DestroyWindow(hwnd) };
        return;
    } else if cmd == ID_REFRESH {
        unsafe { SetEvent(st.refresh_evt) };
    } else if cmd == ID_MODE_WIDGET {
        st.cfg.display_mode = DisplayMode::Widget;
        save_config(&st.cfg);
        sync_ui(&mut st);
    } else if cmd == ID_MODE_TRAY {
        st.cfg.display_mode = DisplayMode::Tray;
        save_config(&st.cfg);
        sync_ui(&mut st);
    } else if cmd == ID_STARTUP {
        let cur = is_startup_enabled();
        set_startup_enabled(!cur);
    } else if (ID_POLL_BASE..ID_POLL_BASE + 5).contains(&cmd) {
        let intervals = [60_000u32, 180_000, 300_000, 600_000, 1_800_000];
        let ms = intervals[(cmd - ID_POLL_BASE) as usize];
        st.cfg.poll_interval_ms = ms;
        save_config(&st.cfg);
        unsafe { SetTimer(hwnd, TIMER_AUTOPOLL, ms, None) };
    } else if (ID_HISTORY_BASE..ID_DEV_BASE).contains(&cmd) {
        let idx = (cmd - ID_HISTORY_BASE) as usize;
        if let Some((key, name)) = st.history_keys.get(idx).cloned() {
            let inst = st.inst;
            drop(st);
            history_view::show(hwnd, inst, &key, &name);
            return;
        }
    } else if cmd >= ID_DEV_BASE {
        let idx = (cmd - ID_DEV_BASE) as usize;
        if let Some(key) = st.menu_keys.get(idx).cloned() {
            if st.cfg.hidden_keys.contains(&key) {
                st.cfg.hidden_keys.remove(&key);
            } else {
                st.cfg.hidden_keys.insert(key);
            }
            save_config(&st.cfg);
            sync_ui(&mut st);
        }
    }
}

fn show_mini_panel(hwnd: HWND, from_tray_overflow: bool) {
    let Some(app) = APP.get() else {
        return;
    };
    let (inst, startup, rows) = {
        let mut st = app.lock().unwrap();
        let devices: Vec<_> = st.devices.iter().filter(|d| d.status.connected).collect();
        let rows: Vec<(String, String, bool)> = devices
            .iter()
            .map(|d| {
                let level = if !d.status.level_text.is_empty() {
                    d.status.level_text.clone()
                } else if d.status.percent >= 0 {
                    format!(
                        "{}%{}",
                        d.status.percent,
                        if d.status.charging { " (charging)" } else { "" }
                    )
                } else {
                    "Battery unknown".to_string()
                };
                (
                    d.status.name.clone(),
                    level,
                    !st.cfg.hidden_keys.contains(&d.status.key),
                )
            })
            .collect();
        let keys: Vec<(String, String)> = devices
            .iter()
            .map(|d| (d.status.key.clone(), d.status.name.clone()))
            .collect();
        st.panel_keys = keys.clone();
        (st.inst, is_startup_enabled(), rows)
    };
    panel::show(hwnd, inst, &rows, startup, from_tray_overflow);
}

fn handle_panel_action(hwnd: HWND, action: u32) {
    let Some(app) = APP.get() else {
        return;
    };
    let mut st = app.lock().unwrap();
    match action {
        panel::ACTION_REFRESH => unsafe {
            SetEvent(st.refresh_evt);
        },
        panel::ACTION_WIDGET => {
            st.cfg.display_mode = DisplayMode::Widget;
            save_config(&st.cfg);
            sync_ui(&mut st);
        }
        panel::ACTION_TRAY => {
            st.cfg.display_mode = DisplayMode::Tray;
            save_config(&st.cfg);
            sync_ui(&mut st);
        }
        panel::ACTION_STARTUP => {
            let enabled = is_startup_enabled();
            set_startup_enabled(!enabled);
        }
        panel::ACTION_EXIT => {
            drop(st);
            unsafe { DestroyWindow(hwnd) };
        }
        _ if (panel::ACTION_HISTORY_BASE..panel::ACTION_HIDE_BASE).contains(&action) => {
            let idx = (action - panel::ACTION_HISTORY_BASE) as usize;
            if let Some((key, name)) = st.panel_keys.get(idx).cloned() {
                let inst = st.inst;
                drop(st);
                history_view::show(hwnd, inst, &key, &name);
            }
        }
        _ if (panel::ACTION_HIDE_BASE..panel::ACTION_HIDE_BASE + 10).contains(&action) => {
            let idx = (action - panel::ACTION_HIDE_BASE) as usize;
            if let Some((key, _)) = st.panel_keys.get(idx).cloned() {
                if st.cfg.hidden_keys.contains(&key) {
                    st.cfg.hidden_keys.remove(&key);
                } else {
                    st.cfg.hidden_keys.insert(key);
                }
                save_config(&st.cfg);
                sync_ui(&mut st);
            }
        }
        _ => {}
    }
}

fn refresh_soon(hwnd: HWND, delay_ms: u32) {
    unsafe { SetTimer(hwnd, TIMER_DEBOUNCE, delay_ms, None) };
}

unsafe extern "system" fn host_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(app) = APP.get() {
        let tb_msg = app.lock().unwrap().taskbar_created_msg;
        if tb_msg != 0 && msg == tb_msg {
            let mut st = app.lock().unwrap();
            widget::destroy();
            st.tray_ids.clear();
            st.tray_icons.clear();
            st.fallback_tray_active = false;
            sync_ui(&mut st);
            return 0;
        }
    }

    match msg {
        WM_POLL_DONE => {
            if let Some(app) = APP.get() {
                let mut st = app.lock().unwrap();
                let polled = {
                    let mut g = st.latest_poll.lock().unwrap();
                    std::mem::take(&mut *g)
                };
                merge_poll_results(&mut st, polled);
            }
            0
        }
        WM_WIDGET_CLICK => {
            if wp as u32 == WM_RBUTTONUP {
                show_context_menu(h);
            } else {
                show_mini_panel(h, false);
            }
            0
        }
        WM_SECOND_INSTANCE => {
            show_mini_panel(h, false);
            0
        }
        WM_PANEL_ACTION => {
            handle_panel_action(h, wp as u32);
            0
        }
        WM_TRAY_BASE => {
            let ev = (lp & 0xFFFF) as u32;
            if ev == WM_LBUTTONUP {
                show_mini_panel(h, true);
            } else if ev == WM_RBUTTONUP {
                show_context_menu(h);
            }
            0
        }
        WM_SETTINGCHANGE => {
            if let Some(app) = APP.get() {
                let mut st = app.lock().unwrap();
                let light = is_light_theme();
                if light != st.light_theme {
                    st.light_theme = light;
                    widget::set_light_theme(light);
                    sync_ui(&mut st);
                }
            }
            0
        }
        WM_DISPLAYCHANGE => {
            widget::reposition();
            0
        }
        WM_DEVICECHANGE => {
            if wp == DBT_DEVICEARRIVAL || wp == DBT_DEVICEREMOVECOMPLETE {
                refresh_soon(h, 2500);
            }
            1
        }
        WM_POWERBROADCAST => {
            if wp == PBT_APMRESUMEAUTOMATIC as usize || wp == PBT_APMPOWERSTATUSCHANGE as usize {
                refresh_soon(h, 3000);
            }
            1
        }
        WM_TIMER => {
            if wp == TIMER_DEBOUNCE {
                KillTimer(h, TIMER_DEBOUNCE);
                if let Some(app) = APP.get() {
                    let st = app.lock().unwrap();
                    SetEvent(st.refresh_evt);
                }
            } else if wp == TIMER_WIDGET {
                if let Some(app) = APP.get() {
                    let mut st = app.lock().unwrap();
                    if st.cfg.display_mode == DisplayMode::Widget && !widget::reposition() {
                        sync_ui(&mut st);
                    }
                }
            } else if wp == TIMER_AUTOPOLL {
                if let Some(app) = APP.get() {
                    let st = app.lock().unwrap();
                    SetEvent(st.refresh_evt);
                }
            }
            0
        }
        WM_ENDSESSION => {
            if wp != 0 {
                log_line("Windows is ending the session; closing host window");
                DestroyWindow(h);
            }
            0
        }
        WM_DESTROY => {
            log_line("Host window destroyed; shutting down");
            widget::destroy();
            if let Some(app) = APP.get() {
                let mut st = app.lock().unwrap();
                for (_, id) in st.tray_ids.drain() {
                    remove_tray_icon(h, id);
                }
                st.tray_icons.clear();
                if st.fallback_tray_active {
                    remove_tray_icon(h, 1);
                    st.fallback_tray_active = false;
                }
            }
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

fn attach_parent_console() {
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--list") {
        attach_parent_console();
        for d in poll_all_devices() {
            let lvl = if !d.level_text.is_empty() {
                d.level_text
            } else if d.percent >= 0 {
                format!("{}%", d.percent)
            } else {
                "?".to_string()
            };
            let kind = match d.kind {
                DeviceKind::Mouse => "Mouse",
                DeviceKind::Headset => "Headset",
                DeviceKind::Keyboard => "Keyboard",
                DeviceKind::Gamepad => "Gamepad",
                DeviceKind::Other => "Device",
            };
            println!(
                "{:<8} {:<32} {:<8} {} ({})",
                kind,
                d.name,
                lvl,
                if d.charging { "Charging" } else { "" },
                d.via
            );
        }
        return;
    }

    if args.iter().any(|a| a == "--dump") {
        attach_parent_console();
        print!("{}", dump_hid_collections());
        return;
    }

    if args.iter().any(|a| a == "--uninstall") {
        uninstall_cleanup();
        return;
    }

    if args.iter().any(|a| a == "--quit") {
        let cls = to_wide(HOST_CLASS);
        let h = unsafe { FindWindowW(cls.as_ptr(), null_mut()) };
        if !h.is_null() {
            unsafe { PostMessageW(h, 0x0010, 0, 0) }; // WM_CLOSE
        }
        return;
    }

    log_line("Starting Wireless Battery Monitor host");
    let w_mutex = to_wide(MUTEX_NAME);
    unsafe { SetLastError(0) };
    let _mutex = OwnedHandle(unsafe { CreateMutexW(null_mut(), 1, w_mutex.as_ptr()) });
    let mutex_error = unsafe { GetLastError() };
    if _mutex.0.is_null() {
        log_line(&format!(
            "Could not create the single-instance mutex (Windows error {mutex_error})"
        ));
        return;
    }
    if mutex_error == ERROR_ALREADY_EXISTS {
        let cls = to_wide(HOST_CLASS);
        for _ in 0..50 {
            let h = unsafe { FindWindowW(cls.as_ptr(), null_mut()) };
            if !h.is_null() {
                log_line("Found the existing host window; forwarding activation");
                unsafe { PostMessageW(h, WM_SECOND_INSTANCE, 0, 0) };
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        log_line(&format!(
            "Single-instance mutex exists but no host window appeared (Windows error {mutex_error}); starting recovery instance"
        ));
    }

    let inst = unsafe { GetModuleHandleW(null_mut()) };
    let w_cls = to_wide(HOST_CLASS);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: Some(host_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: inst,
        hIcon: null_mut(),
        hCursor: null_mut(),
        hbrBackground: null_mut(),
        lpszMenuName: null_mut(),
        lpszClassName: w_cls.as_ptr(),
        hIconSm: null_mut(),
    };
    unsafe { RegisterClassExW(&wc) };

    let w_title = to_wide("WirelessBattery");
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w_cls.as_ptr(),
            w_title.as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            inst,
            null_mut(),
        )
    };
    if hwnd.is_null() {
        log_line(&format!(
            "Host window creation failed (Windows error {})",
            unsafe { GetLastError() }
        ));
        return;
    }
    log_line("Host window created; entering message loop");

    let refresh_evt = OwnedHandle(unsafe { CreateEventW(null_mut(), 0, 1, null_mut()) });
    let tb_msg = unsafe { RegisterWindowMessageW(to_wide("TaskbarCreated").as_ptr()) };
    let cfg = load_config();
    let poll_ms = cfg.poll_interval_ms;
    let latest_poll = Arc::new(Mutex::new(Vec::new()));

    let _ = APP.set(Mutex::new(AppState {
        hwnd,
        inst,
        cfg,
        devices: Vec::new(),
        tray_ids: HashMap::new(),
        tray_icons: HashMap::new(),
        fallback_tray_active: false,
        light_theme: is_light_theme(),
        taskbar_created_msg: tb_msg,
        refresh_evt: refresh_evt.0,
        latest_poll: latest_poll.clone(),
        menu_keys: Vec::new(),
        history_keys: Vec::new(),
        panel_keys: Vec::new(),
    }));

    // Initial UI sync
    if let Some(app) = APP.get() {
        let mut st = app.lock().unwrap();
        sync_ui(&mut st);
    }

    // Event-driven background polling thread with minimal 64 KB stack (no tight loops!)
    let evt_raw = refresh_evt.0 as usize;
    let hwnd_raw = hwnd as usize;
    let _ = std::thread::Builder::new()
        .name("wb-poll".to_string())
        .stack_size(64 * 1024)
        .spawn(move || loop {
            let wait_res = unsafe {
                WaitForSingleObject(evt_raw as windows_sys::Win32::Foundation::HANDLE, INFINITE)
            };
            if wait_res != 0 {
                break;
            }
            let res = std::panic::catch_unwind(poll_all_devices);
            match res {
                Ok(polled) => {
                    if let Ok(mut g) = latest_poll.lock() {
                        *g = polled;
                    }
                    unsafe { PostMessageW(hwnd_raw as HWND, WM_POLL_DONE, 0, 0) };
                }
                Err(_) => {
                    log_line("Recovered from panic in poll_all_devices");
                }
            }
        });

    unsafe {
        SetTimer(hwnd, TIMER_WIDGET, 1000, None);
        SetTimer(hwnd, TIMER_AUTOPOLL, poll_ms, None);
    }

    let mut msg: MSG = unsafe { std::mem::zeroed() };
    unsafe {
        loop {
            let result = GetMessageW(&mut msg, null_mut(), 0, 0);
            if result <= 0 {
                log_line(&format!(
                    "Message loop ended (GetMessageW returned {result}, Windows error {})",
                    GetLastError()
                ));
                break;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
