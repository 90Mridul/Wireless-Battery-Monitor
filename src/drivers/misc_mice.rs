use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::thread::sleep;
use std::time::Duration;

use crate::drivers::{tick_ms, PollContext};
use crate::hid::{clamp100, hex4, hid_product, HidDev};
use crate::types::{DeviceKind, DeviceStatus};

fn read_until<F>(d: &HidDev, timeout_ms: u64, mut pred: F) -> Option<Vec<u8>>
where
    F: FnMut(&[u8]) -> bool,
{
    let end = tick_ms() + timeout_ms;
    while tick_ms() < end {
        let left = (end - tick_ms()) as u32;
        let r = d.read(left)?;
        if pred(&r) {
            return Some(r);
        }
    }
    None
}

fn poll_motospeed(ctx: &mut PollContext) {
    for pid in [0xFFE0u16, 0xFFF2, 0xFFF1] {
        if ctx.is_claimed(0x0BDA, pid) {
            continue;
        }
        for c in ctx.find(0x0BDA, pid, |c| c.iface == 4 && c.out_len >= 21) {
            let mut s = DeviceStatus {
                key: format!("motospeed:{}", hex4(pid)),
                name: "Motospeed X6".to_string(),
                kind: DeviceKind::Mouse,
                ..Default::default()
            };
            if pid == 0xFFF1 {
                s.via = "USB cable".to_string();
                s.charging = true;
                ctx.add(s, 0x0BDA, pid);
                break;
            }
            let Some(d) = HidDev::open(&c) else {
                continue;
            };
            d.flush();
            if !d.write(&[0xB5, 0x06], 500) {
                continue;
            }
            let Some(r) = read_until(&d, 1500, |r| r.len() > 20 && r[0] == 0xB4) else {
                continue;
            };
            let raw = r[20] as i32;
            s.via = "2.4 GHz receiver".to_string();
            s.charging = raw >= 128;
            s.percent = clamp100(if s.charging { raw - 128 } else { raw });
            ctx.add(s, 0x0BDA, pid);
            break;
        }
    }
}

struct XentaModel {
    code: u8,
    name: &'static str,
    tens: bool,
}

const XENTA_MODELS: &[XentaModel] = &[
    XentaModel {
        code: 0x3D,
        name: "Delux M900 Pro",
        tens: false,
    },
    XentaModel {
        code: 0x55,
        name: "Attack Shark X11",
        tens: false,
    },
    XentaModel {
        code: 0x4E,
        name: "Attack Shark X3 Max",
        tens: false,
    },
    XentaModel {
        code: 0xE5,
        name: "Attack Shark V3 Pro",
        tens: false,
    },
    XentaModel {
        code: 0x10,
        name: "Attack Shark X6 / R1",
        tens: true,
    },
];

struct XentaListener {
    dev: HidDev,
    last: Vec<u8>,
    prev: Vec<u8>,
    last_frame_at: u64,
}
unsafe impl Send for XentaListener {}

static XENTA_MAP: OnceLock<Mutex<HashMap<String, XentaListener>>> = OnceLock::new();

fn poll_xenta(ctx: &mut PollContext) {
    let map = XENTA_MAP.get_or_init(|| Mutex::new(HashMap::new()));
    let Ok(mut guard) = map.lock() else {
        return;
    };
    let mut present = HashSet::new();

    for pid in [0xFA60u16, 0xFA65, 0xFA55, 0x2155] {
        if ctx.is_claimed(0x1D57, pid) {
            continue;
        }
        for c in ctx.find(0x1D57, pid, |c| c.usage_page == 0x000A && c.in_len >= 5) {
            present.insert(c.path.clone());
            let fresh = !guard.contains_key(&c.path);
            if fresh {
                let Some(dev) = HidDev::open(&c) else {
                    continue;
                };
                guard.insert(
                    c.path.clone(),
                    XentaListener {
                        dev,
                        last: Vec::new(),
                        prev: Vec::new(),
                        last_frame_at: 0,
                    },
                );
            }
            let Some(l) = guard.get_mut(&c.path) else {
                continue;
            };
            let until = tick_ms() + if fresh { 5000 } else { 0 };
            let mut got = 0;
            loop {
                let wait = if fresh && got < 2 {
                    let now = tick_ms();
                    if now >= until {
                        break;
                    }
                    (until - now).max(1) as u32
                } else {
                    30
                };
                let Some(r) = l.dev.read(wait) else {
                    break;
                };
                if r.len() < 5 {
                    break;
                }
                if r[0] != 0x03 || r[2] != 0x40 {
                    continue;
                }
                l.prev = l.last.clone();
                l.last = r[..5].to_vec();
                l.last_frame_at = tick_ms();
                got += 1;
            }
            if l.last.is_empty() || tick_ms().saturating_sub(l.last_frame_at) > 15_000 {
                break;
            }
            let cable = pid == 0xFA55 || pid == 0x2155;
            let code = l.last[1];
            let st = l.last[3];
            let level = l.last[4];
            let model = XENTA_MODELS.iter().find(|m| m.code == code);
            let mut s = DeviceStatus {
                key: format!("xenta:{}", hex4(pid)),
                name: model.map_or("Wireless mouse", |m| m.name).to_string(),
                kind: DeviceKind::Mouse,
                via: if cable {
                    "USB cable".to_string()
                } else {
                    "2.4 GHz receiver".to_string()
                },
                ..Default::default()
            };
            let agreed = l.prev == l.last;
            if cable || st == 0x02 || st == 0x03 {
                s.charging = true;
                if st == 0x02 && !cable {
                    s.percent = 100;
                }
            } else if agreed {
                if model.map_or(false, |m| m.tens) {
                    if (1..=10).contains(&level) {
                        s.percent = level as i32 * 10;
                    }
                } else if st == 0x01 && (1..=100).contains(&level) {
                    s.percent = level as i32;
                }
            }
            if s.percent < 0 && !s.charging {
                s.asleep = true;
            }
            ctx.add(s, 0x1D57, pid);
            break;
        }
    }
    guard.retain(|k, _| present.contains(k));
}

fn poll_ajazz(ctx: &mut PollContext) {
    for vendor in [0x249Au16, 0x248A] {
        for (vid, pid) in ctx.products(vendor) {
            for c in ctx.find(vid, pid, |c| {
                c.iface == 2 && c.out_len == 33 && c.in_len == 33
            }) {
                let Some(d) = HidDev::open(&c) else {
                    continue;
                };
                d.flush();
                if !d.write(&[0x00, 0x10], 500) {
                    continue;
                }
                let Some(r) = read_until(&d, 1500, |r| {
                    if r.len() < 32 || r[0] != 0x10 || r[1] != 0x00 {
                        return false;
                    }
                    let sum: u8 = r[4..=30].iter().fold(0u8, |a, &x| a.wrapping_add(x));
                    sum == r[31]
                }) else {
                    continue;
                };
                if r[13] > 100 {
                    continue;
                }
                let model: String = r[4..8]
                    .iter()
                    .take_while(|&&b| (0x20..0x7F).contains(&b))
                    .map(|&b| b as char)
                    .collect();
                let name = if model.len() == 4 && model.starts_with('M') {
                    format!("Ajazz AJ{}", &model[1..])
                } else {
                    "Ajazz mouse".to_string()
                };
                let receiver = vid == 0x249A;
                let connected = !receiver || r[14] != 0;
                let s = DeviceStatus {
                    key: format!("ajazz:{}:{}", hex4(vid), hex4(pid)),
                    name,
                    kind: DeviceKind::Mouse,
                    via: if receiver {
                        "2.4 GHz receiver".to_string()
                    } else {
                        "USB cable".to_string()
                    },
                    connected,
                    charging: r[12] != 0,
                    percent: if connected { r[13] as i32 } else { -1 },
                    ..Default::default()
                };
                ctx.add(s, vid, pid);
                break;
            }
        }
    }
}

fn poll_ajazz_aj_series(ctx: &mut PollContext) {
    for (vid, pid) in ctx.products(0x3151) {
        for c in ctx.find(vid, pid, |c| {
            c.usage_page == 0xFFFF && c.usage == 0x02 && c.feat_len >= 65
        }) {
            let Some(d) = HidDev::open_feature_only(&c) else {
                continue;
            };
            let mut req = vec![0u8; c.feat_len as usize];
            req[0] = 0x00;
            req[1] = 0xF7;
            if !d.set_feature(&req) {
                continue;
            }
            sleep(Duration::from_millis(30));
            let Some(r) = d.get_feature(0x05) else {
                continue;
            };
            if r.len() < 4 || r[0] != 0x05 || r[1] != 0 || r[2] != 0 || r[3] > 100 {
                continue;
            }
            let pct = r[3] as i32;
            let mut name = hid_product(&c);
            if name.is_empty() {
                name = "AJAZZ mouse".to_string();
            }
            let s = DeviceStatus {
                key: format!("ajazzaj:{}:{}", hex4(vid), hex4(pid)),
                name,
                kind: DeviceKind::Mouse,
                via: "2.4 GHz receiver".to_string(),
                connected: pct > 0,
                percent: if pct > 0 { pct } else { -1 },
                ..Default::default()
            };
            ctx.add(s, vid, pid);
            break;
        }
    }
}

pub fn poll(ctx: &mut PollContext) {
    poll_motospeed(ctx);
    poll_xenta(ctx);
    poll_ajazz(ctx);
    poll_ajazz_aj_series(ctx);
}
