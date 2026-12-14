use crate::drivers::{tick_ms, PollContext};
use crate::hid::{hex4, HidDev};
use crate::types::{DeviceKind, DeviceStatus};

const DONGLE: u16 = 0x01B7;
const MM712_CABLE: u16 = 0x0169;
const MM731_CABLE: u16 = 0x0167;

fn model_name(pid: u16, model: u8) -> &'static str {
    if pid == MM712_CABLE || (pid == DONGLE && model == 0x50) {
        "Cooler Master MM712"
    } else if pid == MM731_CABLE || (pid == DONGLE && model == 0x70) {
        "Cooler Master MM731"
    } else {
        "Cooler Master wireless mouse"
    }
}

fn query_status(d: &HidDev) -> Option<Vec<u8>> {
    d.flush();
    if !d.write(&[0x00, 0x46, 0x81, 0x00], 500) {
        return None;
    }
    let end = tick_ms() + 500;
    while tick_ms() < end {
        let left = (end - tick_ms()) as u32;
        let r = d.read(left)?;
        if r.len() < 13 {
            return None;
        }
        if r[0] == 0x47 && r[1] == 0x81 {
            return Some(r);
        }
    }
    None
}

pub fn poll(ctx: &mut PollContext) {
    for (vid, pid) in ctx.products(0x2516) {
        if pid != DONGLE && pid != MM712_CABLE && pid != MM731_CABLE {
            continue;
        }
        for c in ctx.find(vid, pid, |c| c.iface == 3 && c.usage_page == 0xFF0A) {
            let Some(d) = HidDev::open(&c) else {
                continue;
            };
            let Some(r) = query_status(&d) else {
                continue;
            };
            let s = DeviceStatus {
                key: format!("coolermaster:{}", hex4(pid)),
                name: model_name(pid, r[2]).to_string(),
                kind: DeviceKind::Mouse,
                via: if r[12] == 0 {
                    "USB cable".to_string()
                } else {
                    "2.4 GHz receiver".to_string()
                },
                percent: if (1..=100).contains(&r[10]) {
                    r[10] as i32
                } else {
                    -1
                },
                charging: r[11] != 0,
                grace_sec: 1800,
                ..Default::default()
            };
            let mut dup = false;
            for o in &mut ctx.out {
                if o.name == s.name {
                    dup = true;
                    o.charging |= s.charging;
                }
            }
            if dup {
                ctx.claim(vid, pid);
            } else {
                ctx.add(s, vid, pid);
            }
            break;
        }
    }
}
