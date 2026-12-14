use std::sync::atomic::{AtomicU16, Ordering};

use crate::drivers::{tick_ms, PollContext};
use crate::hid::{hex4, HidDev};
use crate::types::{DeviceKind, DeviceStatus};

static NEXT_TID: AtomicU16 = AtomicU16::new(2);

struct Event {
    id: u8,
    typ: u8,
    tid: u16,
    payload: Vec<u8>,
}

fn parse_event(b: &[u8]) -> Option<Event> {
    if b.len() < 15 || b[0] != 0x02 {
        return None;
    }
    let len = b[1] as usize;
    if !(12..=62).contains(&len) || b.len() < len + 2 {
        return None;
    }
    if b[2] != 0x04 || b[3] != 0xFF || b[5] != 0x00 || b[6] != 0x96 || b[7] != 0xC3 {
        return None;
    }
    if (b[8] >> 4) != 0x1 {
        return None;
    }
    let sum: u8 = b[5..=len].iter().fold(0u8, |a, &x| a.wrapping_add(x));
    if sum != b[len + 1] {
        return None;
    }
    Some(Event {
        id: b[9],
        typ: b[10],
        tid: (b[11] as u16) | ((b[12] as u16) << 8),
        payload: b[13..=len].to_vec(),
    })
}

fn get_battery(d: &HidDev) -> Option<(i32, bool, bool)> {
    let mut tid = NEXT_TID.fetch_add(1, Ordering::Relaxed);
    if tid <= 1 {
        tid = 2;
        NEXT_TID.store(3, Ordering::Relaxed);
    }
    let mut req = vec![0u8; 64];
    req[0] = 0x02;
    req[1] = 12;
    req[2] = 0x01;
    req[3] = 0x00;
    req[4] = 0xFC;
    req[5] = 8;
    req[6] = 0x96;
    req[7] = 0xC3;
    req[8] = 0x41;
    req[9] = 0x04;
    req[10] = 0x01;
    req[11] = tid as u8;
    req[12] = (tid >> 8) as u8;
    let sum: u8 = req[6..=12].iter().fold(0u8, |a, &x| a.wrapping_add(x));
    req[13] = sum;

    d.flush();
    if !d.write(&req, 500) {
        return None;
    }
    let end = tick_ms() + 1500;
    while tick_ms() < end {
        let left = (end - tick_ms()) as u32;
        let r = d.read(left)?;
        if r.len() < 15 {
            return None;
        }
        let Some(e) = parse_event(&r) else {
            continue;
        };
        if e.id != 0x04 || e.tid != tid || e.payload.len() < 2 {
            continue;
        }
        if e.typ != 0x10 && e.typ != 0xA0 {
            continue;
        }
        let offline = e.payload[1] == 0xFF;
        let percent = if offline || e.payload[1] > 100 {
            -1
        } else {
            e.payload[1] as i32
        };
        let charging = e.payload[0] != 0;
        return Some((percent, charging, offline));
    }
    None
}

pub fn poll(ctx: &mut PollContext) {
    for (pid, name) in [(0x0FA8u16, "Sony INZONE H9 II"), (0x0EBF, "Sony INZONE H5")] {
        if ctx.is_claimed(0x054C, pid) {
            continue;
        }
        for c in ctx.find(0x054C, pid, |c| c.usage_page == 0xFF04 && c.out_len >= 64) {
            let Some(d) = HidDev::open(&c) else {
                continue;
            };
            let Some((pct, charging, offline)) = get_battery(&d) else {
                continue;
            };
            let s = DeviceStatus {
                key: format!("inzone:{}", hex4(pid)),
                name: name.to_string(),
                kind: DeviceKind::Headset,
                via: "2.4 GHz receiver".to_string(),
                connected: !offline,
                percent: pct,
                charging,
                ..Default::default()
            };
            ctx.add(s, 0x054C, pid);
            break;
        }
    }
}
