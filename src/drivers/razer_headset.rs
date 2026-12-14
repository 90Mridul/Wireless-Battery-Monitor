use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::thread::sleep;
use std::time::Duration;

use crate::drivers::{tick_ms, PollContext};
use crate::hid::{hex4, HidDev};
use crate::types::{DeviceKind, DeviceStatus};

const MIN_INTERVAL_MS: u64 = 5 * 60 * 1000;

fn packet(dir: u8, cls: u8) -> Vec<u8> {
    let mut b = vec![0u8; 64];
    b[0] = 0x02;
    b[2] = 0x60;
    b[6] = 0x04;
    b[9] = dir;
    b[10] = cls;
    let crc = b[..62].iter().fold(0u8, |a, &x| a ^ x);
    b[62] = crc;
    b
}

fn get(d: &HidDev, cls: u8) -> Option<Vec<u8>> {
    if !d.write(&packet(0x80, cls), 500) {
        return None;
    }
    let end = tick_ms() + 600;
    while tick_ms() < end {
        let left = (end - tick_ms()) as u32;
        let r = d.read(left)?;
        if r.len() < 15 {
            return None;
        }
        if r[0] == 0x02 && r[2] == 0x60 && r[10] == cls {
            return Some(r);
        }
    }
    None
}

#[derive(Clone)]
struct Cached {
    at: u64,
    status: DeviceStatus,
}

static CACHE: OnceLock<Mutex<HashMap<u16, Cached>>> = OnceLock::new();

pub fn poll(ctx: &mut PollContext) {
    let cache_map = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    for pid in [0x0576u16, 0x0577, 0x0579, 0x057A] {
        if ctx.is_claimed(0x1532, pid) {
            continue;
        }
        let colls = ctx.find(0x1532, pid, |c| {
            c.iface == 5 && c.out_len >= 64 && c.in_len >= 15
        });
        let Some(first) = colls.first() else {
            continue;
        };
        if let Ok(guard) = cache_map.lock() {
            if let Some(c) = guard.get(&pid) {
                if tick_ms().saturating_sub(c.at) < MIN_INTERVAL_MS {
                    ctx.add(c.status.clone(), 0x1532, pid);
                    continue;
                }
            }
        }
        let Some(d) = HidDev::open(first) else {
            continue;
        };
        d.write(&packet(0x00, 0x02), 500);
        d.write(&packet(0x00, 0x2A), 500);
        d.write(&packet(0x80, 0x2A), 500);
        sleep(Duration::from_millis(250));
        d.flush();
        let Some(r) = get(&d, 0x21) else {
            continue;
        };
        if r[13] > 100 {
            continue;
        }
        let name = if pid == 0x0576 || pid == 0x0577 {
            "Razer BlackShark V3 Pro"
        } else {
            "Razer BlackShark V3"
        };
        let s = DeviceStatus {
            key: format!("blackshark:{}", hex4(pid)),
            name: name.to_string(),
            kind: DeviceKind::Headset,
            via: "2.4 GHz receiver".to_string(),
            percent: r[13] as i32,
            charging: r[14] != 0,
            ..Default::default()
        };
        if let Ok(mut guard) = cache_map.lock() {
            guard.insert(
                pid,
                Cached {
                    at: tick_ms(),
                    status: s.clone(),
                },
            );
        }
        ctx.add(s, 0x1532, pid);
    }
}
