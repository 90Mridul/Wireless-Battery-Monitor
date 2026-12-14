use crate::drivers::{tick_ms, PollContext};
use crate::hid::{hex4, HidDev};
use crate::types::{DeviceKind, DeviceStatus};

pub fn poll(ctx: &mut PollContext) {
    for (vid, pid) in ctx.products(0x3537) {
        if pid != 0x1098 && pid != 0x100F {
            continue;
        }
        for c in ctx.find(vid, pid, |c| c.usage_page == 0xFF7A && c.out_len >= 3) {
            let Some(d) = HidDev::open(&c) else {
                continue;
            };
            d.flush();
            if !d.write(&[0x00, 0x01, 0x01], 500) {
                continue;
            }
            let end = tick_ms() + 800;
            let mut found = None;
            while tick_ms() < end {
                let Some(r) = d.read(200) else {
                    continue;
                };
                if r.len() >= 19 && r[0] == 0x01 {
                    found = Some(r);
                    break;
                }
            }
            let Some(r) = found else {
                continue;
            };
            if r[18] > 100 && r[18] != 0xFF {
                continue;
            }
            let mut s = DeviceStatus {
                key: format!("gamesir:{}", hex4(pid)),
                name: "GameSir Nova".to_string(),
                kind: DeviceKind::Gamepad,
                via: if pid == 0x1098 {
                    "2.4 GHz receiver".to_string()
                } else {
                    "USB cable".to_string()
                },
                ..Default::default()
            };
            if r[18] == 0xFF {
                s.charging = true;
            } else {
                s.percent = r[18] as i32;
            }
            ctx.add(s, vid, pid);
            break;
        }
    }
}
