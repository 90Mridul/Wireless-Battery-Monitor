use crate::drivers::{tick_ms, PollContext};
use crate::hid::{clamp100, hex4, HidDev};
use crate::types::{DeviceKind, DeviceStatus};

fn is_ds4(pid: u16) -> bool {
    matches!(pid, 0x05C4 | 0x09CC | 0x0BA0)
}

fn is_dualsense(pid: u16) -> bool {
    matches!(pid, 0x0CE6 | 0x0DF2)
}

pub fn poll(ctx: &mut PollContext) {
    let colls = ctx.colls.clone();
    for c in colls {
        if c.vid != 0x054C || !(is_ds4(c.pid) || is_dualsense(c.pid)) {
            continue;
        }
        if c.usage_page != 0x01 || c.usage != 0x05 {
            continue;
        }
        let Some(d) = HidDev::open(&c) else {
            continue;
        };
        let bt = c.in_len > 64;
        if bt {
            let _ = d.get_feature(0x05);
        }
        let mut pct = -1;
        let mut charging = false;
        let mut found = false;
        let end = tick_ms() + 500;
        while !found && tick_ms() < end {
            let Some(r) = d.read(100) else {
                continue;
            };
            if r.len() < 10 {
                continue;
            }
            if is_ds4(c.pid) {
                let at = match r[0] {
                    0x01 => 30,
                    0x11 => 32,
                    _ => 0,
                };
                if at == 0 || r.len() <= at || (r[0] == 0x01 && bt) {
                    continue;
                }
                let level = (r[at] & 0x0F) as i32;
                let cable = (r[at] & 0x10) != 0;
                if c.pid == 0x0BA0 && r[at] == 0 {
                    break;
                }
                pct = if cable {
                    if level >= 11 {
                        100
                    } else {
                        clamp100(level * 10)
                    }
                } else {
                    clamp100(level * 10 + 5)
                };
                charging = cable && level < 11;
                found = true;
            } else {
                let at = match r[0] {
                    0x01 => 53,
                    0x31 => 54,
                    _ => 0,
                };
                if at == 0 || r.len() <= at || (r[0] == 0x01 && bt) {
                    continue;
                }
                let level = (r[at] & 0x0F) as i32;
                let state = r[at] >> 4;
                pct = clamp100(level * 10 + 5);
                charging = state == 0x1;
                if state == 0x2 {
                    pct = 100;
                    charging = true;
                }
                found = true;
            }
        }
        if !found {
            continue;
        }
        let mut h = 2166136261u32;
        for b in c.path.bytes() {
            h ^= b as u32;
            h = h.wrapping_mul(16777619);
        }
        let s = DeviceStatus {
            key: format!("ps:{}:{}", hex4(c.pid), h),
            name: if is_ds4(c.pid) {
                "DualShock 4"
            } else if c.pid == 0x0DF2 {
                "DualSense Edge"
            } else {
                "DualSense"
            }
            .to_string(),
            kind: DeviceKind::Gamepad,
            via: if bt {
                "Bluetooth"
            } else if c.pid == 0x0BA0 {
                "Wireless adapter"
            } else {
                "USB cable"
            }
            .to_string(),
            percent: pct,
            charging,
            ..Default::default()
        };
        ctx.out.push(s);
        ctx.claim(c.vid, c.pid);
    }
}
