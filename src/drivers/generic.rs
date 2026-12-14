use std::ptr::null_mut;
use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    HidD_FreePreparsedData, HidD_GetFeature, HidD_GetInputReport, HidD_GetPreparsedData,
    HidP_Feature, HidP_GetCaps, HidP_GetUsageValue, HidP_GetValueCaps, HidP_Input, HIDP_CAPS,
    HIDP_STATUS_SUCCESS, HIDP_VALUE_CAPS, PHIDP_PREPARSED_DATA,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};

use crate::drivers::PollContext;
use crate::hid::{clamp100, guess_kind, hex4, hid_product, kind_from_collections};
use crate::types::{DeviceKind, DeviceStatus};
use crate::win32_raii::{to_wide, OwnedHandle};

fn is_battery_usage(page: u16, usage: u16) -> bool {
    (page == 0x06 && usage == 0x20) || (page == 0x85 && usage == 0x65)
}

pub fn poll(ctx: &mut PollContext) {
    let colls = ctx.colls.clone();
    for c in colls {
        if ctx.is_claimed(c.vid, c.pid) {
            continue;
        }
        if c.usage_page == 0x84 || c.usage_page == 0x85 {
            continue;
        }
        let wpath = to_wide(&c.path);
        let h = OwnedHandle(unsafe {
            CreateFileW(
                wpath.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null_mut(),
                OPEN_EXISTING,
                0,
                null_mut(),
            )
        });
        if !h.is_valid() {
            continue;
        }
        let mut pp: PHIDP_PREPARSED_DATA = 0;
        if unsafe { HidD_GetPreparsedData(h.0, &mut pp) } == 0 || pp == 0 {
            continue;
        }
        let mut caps: HIDP_CAPS = unsafe { std::mem::zeroed() };
        unsafe { HidP_GetCaps(pp, &mut caps) };

        if caps.NumberFeatureValueCaps == 0 && caps.NumberInputValueCaps == 0 {
            unsafe { HidD_FreePreparsedData(pp) };
            continue;
        }

        let mut pct = -1i32;
        for (rtype, n_caps, len) in [
            (HidP_Feature, caps.NumberFeatureValueCaps, c.feat_len),
            (HidP_Input, caps.NumberInputValueCaps, c.in_len),
        ] {
            if n_caps == 0 || len == 0 {
                continue;
            }
            let mut n = n_caps;
            let mut vc: Vec<HIDP_VALUE_CAPS> = vec![unsafe { std::mem::zeroed() }; n as usize];
            if unsafe { HidP_GetValueCaps(rtype, vc.as_mut_ptr(), &mut n, pp) }
                != HIDP_STATUS_SUCCESS
            {
                continue;
            }
            for v in vc.iter().take(n as usize) {
                let u = unsafe {
                    if v.IsRange != 0 {
                        v.Anonymous.Range.UsageMin
                    } else {
                        v.Anonymous.NotRange.Usage
                    }
                };
                if !is_battery_usage(v.UsagePage, u) {
                    continue;
                }
                let mut buf = vec![0u8; len as usize];
                buf[0] = v.ReportID;
                let got = unsafe {
                    if rtype == HidP_Feature {
                        HidD_GetFeature(h.0, buf.as_mut_ptr() as *mut _, len as u32)
                    } else {
                        HidD_GetInputReport(h.0, buf.as_mut_ptr() as *mut _, len as u32)
                    }
                };
                if got == 0 {
                    continue;
                }
                let mut val = 0u32;
                let st = unsafe {
                    HidP_GetUsageValue(
                        rtype,
                        v.UsagePage,
                        v.LinkCollection,
                        u,
                        &mut val,
                        pp,
                        buf.as_ptr(),
                        len as u32,
                    )
                };
                if st != HIDP_STATUS_SUCCESS {
                    continue;
                }
                let percent_quirk = c.vid == 0x05AC && val <= 100;
                if percent_quirk {
                    pct = val as i32;
                } else if v.LogicalMax > v.LogicalMin {
                    let span = v.LogicalMax - v.LogicalMin;
                    pct = clamp100(((val as i32 - v.LogicalMin) * 100) / span);
                } else if val <= 100 {
                    pct = val as i32;
                }
                if pct >= 0 {
                    break;
                }
            }
            if pct >= 0 {
                break;
            }
        }
        unsafe { HidD_FreePreparsedData(pp) };
        if pct < 0 {
            continue;
        }

        let mut name = hid_product(&c);
        if name.is_empty() {
            name = "Wireless device".to_string();
        }
        let mut kind = kind_from_collections(&ctx.colls, c.vid, c.pid);
        if kind == DeviceKind::Other {
            kind = guess_kind(&name);
        }
        ctx.add(
            DeviceStatus {
                key: format!("hid:{}:{}", hex4(c.vid), hex4(c.pid)),
                name,
                via: "HID".to_string(),
                kind,
                percent: pct,
                ..Default::default()
            },
            c.vid,
            c.pid,
        );
    }
}
