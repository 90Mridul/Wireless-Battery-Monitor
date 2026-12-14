use crate::drivers::{tick_ms, PollContext};
use crate::hid::{hex4, hid_product, HidDev};
use crate::types::{DeviceKind, DeviceStatus};

fn set_checksum(payload: &mut [u8]) {
    let sum: u8 = payload.iter().take(63).fold(0u8, |a, &x| a.wrapping_add(x));
    payload[63] = 0xA1u8.wrapping_sub(sum);
}

fn clean_name(n: String) -> String {
    if n.is_empty() || n.contains("Link") || n.contains("Receiver") {
        "Keychron mouse".to_string()
    } else {
        n
    }
}

fn query(d: &HidDev, cmd: u8) -> Option<Vec<u8>> {
    let mut payload = vec![0u8; 64];
    payload[0] = cmd;
    payload[2] = 0x81;
    payload[3] = 0x01;
    set_checksum(&mut payload);
    let mut req = Vec::with_capacity(65);
    req.push(0x00);
    req.extend_from_slice(&payload);
    d.flush();
    if !d.write(&req, 500) {
        return None;
    }
    let end = tick_ms() + 600;
    loop {
        let now = tick_ms();
        if now >= end {
            return None;
        }
        let left = (end - now) as u32;
        let r = d.read(left)?;
        if r.len() < 13 {
            return None;
        }
        if r[0] == cmd && r[3] == 0x01 {
            return Some(r);
        }
    }
}

pub fn poll(ctx: &mut PollContext) {
    for (vid, pid) in ctx.products(0x3434) {
        for c in ctx.find(vid, pid, |c| {
            c.usage_page >= 0xFF00 && c.out_len == 65 && c.in_len == 65
        }) {
            let Some(d) = HidDev::open(&c) else {
                continue;
            };
            let mut percent = -1;
            let mut charging = false;
            let mut wireless = true;
            let r1 = query(&d, 0x01);
            if let Some(ref r1) = r1 {
                let r_vid = (r1[6] as u16) | ((r1[7] as u16) << 8);
                if r_vid == 0x3434 && r1[11] <= 100 {
                    percent = r1[11] as i32;
                    charging = r1[10] != 0;
                }
            }
            if percent < 0 {
                if let Some(r) = query(&d, 0x41) {
                    if r[10] <= 3 && r[11] <= 100 {
                        percent = r[11] as i32;
                        charging = r[10] == 1;
                    }
                }
            }
            if percent < 0 {
                if let Some(ref r1) = r1 {
                    if r1[10] <= 3 && (1..=100).contains(&r1[11]) && (1..=8).contains(&r1[5]) {
                        percent = r1[11] as i32;
                        charging = r1[10] == 1;
                        wireless = false;
                    }
                }
            }
            if percent < 0 {
                continue;
            }
            let s = DeviceStatus {
                key: format!("keychron:{}", hex4(pid)),
                name: clean_name(hid_product(&c)),
                kind: DeviceKind::Mouse,
                via: if wireless {
                    "2.4 GHz receiver".to_string()
                } else {
                    "USB cable".to_string()
                },
                percent,
                charging,
                ..Default::default()
            };
            ctx.add(s, vid, pid);
            break;
        }
    }
}
