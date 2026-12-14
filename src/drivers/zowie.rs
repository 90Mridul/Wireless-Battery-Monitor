use crate::drivers::{tick_ms, PollContext};
use crate::hid::{hex4, hid_product, interpolate, HidDev};
use crate::types::{DeviceKind, DeviceStatus};

fn zowie_percent(mv: i32) -> i32 {
    const V: &[i32] = &[4200, 4000, 3890, 3760, 3680, 3500];
    const P: &[i32] = &[100, 75, 50, 25, 10, 0];
    interpolate(mv, V, P)
}

fn poll_cw(ctx: &mut PollContext, pid: u16) -> bool {
    for c in ctx.find(0x04A5, pid, |c| c.usage_page >= 0xFF00 && c.out_len == 65) {
        let Some(d) = HidDev::open(&c) else {
            continue;
        };
        d.flush();
        if !d.write(&[0x00, 0xA5, 0x03], 500) {
            continue;
        }
        let Some(r) = d.read(1000) else {
            continue;
        };
        if r.len() < 3 {
            continue;
        }
        let mv = (r[0] as i32) | ((r[1] as i32) << 8);
        if mv != 0 && !(3000..=4500).contains(&mv) {
            continue;
        }
        let mut s = DeviceStatus {
            key: format!("zowie:{}", hex4(pid)),
            name: "ZOWIE EC-CW".to_string(),
            kind: DeviceKind::Mouse,
            via: if pid == 0x8005 {
                "USB cable".to_string()
            } else {
                "2.4 GHz receiver".to_string()
            },
            charging: pid == 0x8005,
            ..Default::default()
        };
        if mv == 0 {
            s.connected = false;
        } else {
            s.millivolts = mv;
            s.percent = if (1..=100).contains(&r[2]) {
                r[2] as i32
            } else {
                zowie_percent(mv)
            };
        }
        ctx.add(s, 0x04A5, pid);
        return true;
    }
    false
}

fn poll_dw(ctx: &mut PollContext, pid: u16) -> bool {
    let cmd = ctx.find(0x04A5, pid, |c| c.usage_page == 0xFF03 && c.out_len == 16);
    let rep = ctx.find(0x04A5, pid, |c| c.usage_page == 0xFF04 && c.in_len == 16);
    if cmd.is_empty() || rep.is_empty() {
        return false;
    }
    let (Some(in_dev), Some(out_dev)) = (HidDev::open(&rep[0]), HidDev::open(&cmd[0])) else {
        return false;
    };
    in_dev.flush();
    if !out_dev.write(&[0x08, 0xB4, 0x15], 500) {
        return false;
    }
    let end = tick_ms() + 1500;
    let mut r_opt = None;
    while tick_ms() < end {
        let left = (end - tick_ms()) as u32;
        let Some(r) = in_dev.read(left) else {
            break;
        };
        if r.len() < 5 {
            break;
        }
        if r[0] == 0x09 {
            r_opt = Some(r);
            break;
        }
    }
    let Some(r) = r_opt else {
        return false;
    };
    if r[1] == 0xE6 || r[4] != 0xC8 {
        return false;
    }
    let mv = (r[1] as i32 * 256 + r[2] as i32) * 10;
    let cable = pid != 0x800A;
    let mut name = hid_product(&cmd[0]);
    if name.is_empty() || name.contains("Receiver") {
        name = "ZOWIE DW mouse".to_string();
    }
    let mut s = DeviceStatus {
        key: format!("zowie:{}", hex4(pid)),
        name,
        kind: DeviceKind::Mouse,
        via: if cable {
            "USB cable".to_string()
        } else {
            "2.4 GHz receiver".to_string()
        },
        ..Default::default()
    };
    if mv == 0 {
        s.connected = false;
    } else {
        s.millivolts = mv;
        s.percent = zowie_percent(mv);
        s.charging = cable || mv >= 4250;
    }
    ctx.add(s, 0x04A5, pid);
    true
}

pub fn poll(ctx: &mut PollContext) {
    for (_, pid) in ctx.products(0x04A5) {
        if pid == 0x8005 || pid == 0x8006 {
            poll_cw(ctx, pid);
        } else {
            poll_dw(ctx, pid);
        }
    }
}
