use crate::drivers::glorious::{gwolves_is_cable, gwolves_model_name};
use crate::drivers::{tick_ms, PollContext};
use crate::hid::{hex4, hid_product, kind_from_collections, HidDev};
use crate::types::{DeviceKind, DeviceStatus};

fn is_redragon(vid: u16, pid: u16) -> bool {
    vid == 0x3554 && matches!(pid, 0xF55D | 0xF5D5 | 0xF55E)
}

fn is_cable(vid: u16, pid: u16) -> bool {
    (vid == 0x33E4 && gwolves_is_cable(pid)) || (vid == 0x3554 && pid == 0xF55E)
}

fn checksum(b: &[u8]) -> u8 {
    let sum: u8 = b.iter().take(16).fold(0u8, |a, &x| a.wrapping_add(x));
    0x55u8.wrapping_sub(sum)
}

fn query(d: &HidDev, cmd: u8) -> Option<Vec<u8>> {
    let mut req = vec![0u8; 17];
    req[0] = 0x08;
    req[1] = cmd;
    req[16] = checksum(&req);
    d.flush();
    if !d.write(&req, 500) {
        return None;
    }
    let end = tick_ms() + 500;
    loop {
        let now = tick_ms();
        if now >= end {
            return None;
        }
        let left = (end - now) as u32;
        let r = d.read(left)?;
        if r.len() < 17 {
            return None;
        }
        if r[0] == 0x08 && r[1] == cmd && r[16] == checksum(&r) {
            return Some(r);
        }
    }
}

fn clean_name(mut n: String, vid: u16, pid: u16) -> String {
    if vid == 0x33E4 {
        return gwolves_model_name(pid).to_string();
    }
    if is_redragon(vid, pid) {
        return "Redragon wireless mouse".to_string();
    }
    for suffix in [" Dongle", " Receiver", " 2.4G", " Wireless Receiver"] {
        if n.len() > suffix.len() && n.ends_with(suffix) {
            n.truncate(n.len() - suffix.len());
        }
    }
    if vid == 0x3770 {
        return "Hitscan Hyperlight".to_string();
    }
    if n.is_empty() {
        if vid == 0x373B {
            "ATK wireless mouse".to_string()
        } else {
            "Wireless mouse".to_string()
        }
    } else {
        n
    }
}

pub fn poll(ctx: &mut PollContext) {
    let mut seen_names: Vec<String> = Vec::new();
    for vendor in [0x3554u16, 0x373B, 0x3770, 0x33E4, 0x3710] {
        for (vid, pid) in ctx.products(vendor) {
            for c in ctx.find(vid, pid, |c| {
                (c.out_len == 17 && c.in_len == 17)
                    || (c.usage_page >= 0xFF00 && c.out_len >= 17 && c.in_len >= 17)
            }) {
                let Some(d) = HidDev::open(&c) else {
                    continue;
                };
                let mut s = DeviceStatus::default();
                let mut answered = false;
                if let Some(r) = query(&d, 0x03) {
                    answered = true;
                    s.connected = r[6] != 0;
                }
                if !answered || s.connected {
                    if let Some(r) = query(&d, 0x04) {
                        answered = true;
                        s.connected = true;
                        if r[6] <= 100 {
                            s.percent = r[6] as i32;
                        }
                        s.charging = r[7] != 0;
                        s.millivolts = ((r[8] as i32) << 8) | (r[9] as i32);
                    }
                }
                if !answered {
                    continue;
                }
                s.key = format!("kysona:{}:{}", hex4(vid), hex4(pid));
                s.name = clean_name(hid_product(&c), vid, pid);
                s.kind = kind_from_collections(&ctx.colls, vid, pid);
                if s.kind == DeviceKind::Other {
                    s.kind = DeviceKind::Mouse;
                }
                s.via = if is_cable(vid, pid) {
                    "USB cable".to_string()
                } else {
                    "2.4 GHz receiver".to_string()
                };
                if seen_names.iter().any(|n| n == &s.name) {
                    ctx.claim(vid, pid);
                    for o in &mut ctx.out {
                        if o.name == s.name && s.charging {
                            o.charging = true;
                        }
                    }
                } else {
                    seen_names.push(s.name.clone());
                    ctx.add(s, vid, pid);
                }
                break;
            }
        }
    }
}
