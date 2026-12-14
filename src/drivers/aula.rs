use crate::drivers::{tick_ms, PollContext};
use crate::hid::{hex4, HidDev};
use crate::types::{DeviceKind, DeviceStatus};

fn sum(b: &[u8], n: usize) -> u8 {
    b.iter().take(n).fold(0u8, |acc, &x| acc.wrapping_add(x))
}

fn query_battery(d: &HidDev) -> Option<Vec<u8>> {
    let mut req = vec![0u8; 20];
    req[0] = 0x13;
    req[1] = 0x4A;
    req[19] = sum(&req, 19);
    d.flush();
    if !d.write(&req, 500) {
        return None;
    }
    let end = tick_ms() + 1000;
    loop {
        let now = tick_ms();
        if now >= end {
            return None;
        }
        let left = (end - now) as u32;
        let r = d.read(left)?;
        if r.len() < 20 {
            continue;
        }
        if r[0] == 0x13 && (r[1] & 0x7F) == 0x4A && r[19] == sum(&r, 19) {
            return Some(r);
        }
    }
}

pub fn poll(ctx: &mut PollContext) {
    for (vid, pid) in ctx.products(0x3554) {
        if pid != 0xFA09 {
            continue;
        }
        for c in ctx.find(vid, pid, |c| {
            c.usage_page == 0xFF02 && c.usage == 0x0002 && c.out_len >= 20 && c.in_len >= 20
        }) {
            let Some(d) = HidDev::open(&c) else {
                continue;
            };
            let Some(r) = query_battery(&d).or_else(|| query_battery(&d)) else {
                continue;
            };
            let level = r[5] as i32;
            if !(1..=100).contains(&level) {
                continue;
            }
            let s = DeviceStatus {
                key: format!("aula:{}:{}", hex4(vid), hex4(pid)),
                name: "AULA wireless keyboard".to_string(),
                kind: DeviceKind::Keyboard,
                via: "2.4 GHz receiver".to_string(),
                percent: level,
                charging: r[6] == 0x10,
                ..Default::default()
            };
            ctx.add(s, vid, pid);
            break;
        }
    }
}
