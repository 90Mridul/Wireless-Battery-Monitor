use std::sync::OnceLock;
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows_sys::Win32::UI::Input::XboxController::{
    BATTERY_DEVTYPE_GAMEPAD, BATTERY_DEVTYPE_HEADSET, BATTERY_LEVEL_EMPTY, BATTERY_LEVEL_LOW,
    BATTERY_LEVEL_MEDIUM, BATTERY_TYPE_DISCONNECTED, BATTERY_TYPE_UNKNOWN, BATTERY_TYPE_WIRED,
    XINPUT_BATTERY_INFORMATION, XINPUT_STATE,
};

use crate::drivers::PollContext;
use crate::types::{DeviceKind, DeviceStatus};
use crate::win32_raii::to_wide;

type GetBatteryFn = unsafe extern "system" fn(u32, u8, *mut XINPUT_BATTERY_INFORMATION) -> u32;
type GetStateFn = unsafe extern "system" fn(u32, *mut XINPUT_STATE) -> u32;

struct XInputApi {
    battery: Option<GetBatteryFn>,
    state: Option<GetStateFn>,
}

unsafe impl Send for XInputApi {}
unsafe impl Sync for XInputApi {}

static API: OnceLock<XInputApi> = OnceLock::new();

fn load_xinput() -> &'static XInputApi {
    API.get_or_init(|| {
        for dll in ["xinput1_4.dll", "xinput9_1_0.dll"] {
            let wdll = to_wide(dll);
            let m = unsafe {
                LoadLibraryExW(
                    wdll.as_ptr(),
                    std::ptr::null_mut(),
                    LOAD_LIBRARY_SEARCH_SYSTEM32,
                )
            };
            if !m.is_null() {
                let p_bat = unsafe { GetProcAddress(m, b"XInputGetBatteryInformation\0".as_ptr()) };
                let p_st = unsafe { GetProcAddress(m, b"XInputGetState\0".as_ptr()) };
                if let (Some(b), Some(s)) = (p_bat, p_st) {
                    return XInputApi {
                        battery: Some(unsafe { std::mem::transmute(b) }),
                        state: Some(unsafe { std::mem::transmute(s) }),
                    };
                }
            }
        }
        XInputApi {
            battery: None,
            state: None,
        }
    })
}

pub fn poll(ctx: &mut PollContext) {
    let bt_xbox = ctx
        .out
        .iter()
        .any(|s| s.via == "Bluetooth" && s.name.contains("Xbox"));
    let api = load_xinput();
    let (Some(get_battery), Some(get_state)) = (api.battery, api.state) else {
        return;
    };

    for user in 0..4u32 {
        let mut state: XINPUT_STATE = unsafe { std::mem::zeroed() };
        if unsafe { get_state(user, &mut state) } != 0 {
            continue;
        }
        for typ in [BATTERY_DEVTYPE_GAMEPAD as u8, BATTERY_DEVTYPE_HEADSET as u8] {
            if typ == BATTERY_DEVTYPE_GAMEPAD as u8 && bt_xbox {
                continue;
            }
            let mut bi: XINPUT_BATTERY_INFORMATION = unsafe { std::mem::zeroed() };
            if unsafe { get_battery(user, typ, &mut bi) } != 0 {
                continue;
            }
            if bi.BatteryType == BATTERY_TYPE_DISCONNECTED as u8
                || bi.BatteryType == BATTERY_TYPE_WIRED as u8
            {
                continue;
            }
            if typ == BATTERY_DEVTYPE_HEADSET as u8 && bi.BatteryType == BATTERY_TYPE_UNKNOWN as u8
            {
                continue;
            }
            let (percent, level_text) = match bi.BatteryLevel as u32 {
                x if x == BATTERY_LEVEL_EMPTY as u32 => (5, "Empty"),
                x if x == BATTERY_LEVEL_LOW as u32 => (25, "Low"),
                x if x == BATTERY_LEVEL_MEDIUM as u32 => (60, "Medium"),
                _ => (100, "Full"),
            };
            ctx.out.push(DeviceStatus {
                key: format!("xinput:{}:{}", user, typ),
                name: if typ == BATTERY_DEVTYPE_GAMEPAD as u8 {
                    format!("Xbox controller {}", user + 1)
                } else {
                    "Xbox headset".to_string()
                },
                kind: if typ == BATTERY_DEVTYPE_GAMEPAD as u8 {
                    DeviceKind::Gamepad
                } else {
                    DeviceKind::Headset
                },
                via: "Xbox Wireless".to_string(),
                percent,
                level_text: level_text.to_string(),
                ..Default::default()
            });
        }
    }
}
