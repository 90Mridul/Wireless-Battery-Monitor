use crate::drivers::{tick_ms, PollContext};
use crate::hid::{clamp100, guess_kind, hex4, hid_product, kind_from_collections, HidColl, HidDev};
use crate::types::{DeviceKind, DeviceStatus};

const VOID_PIDS: &[u16] = &[
    0x1B1C, 0x1B27, 0x0A14, 0x0A16, 0x0A17, 0x0A1D, 0x0A1A, 0x1B2A, 0x1B23, 0x1B29, 0x0A55, 0x0A51,
    0x0A52, 0x0A38, 0x0A4F, 0x0A2B, 0x0A75, 0x0A56,
];

const BRAGI_PIDS: &[u16] = &[0x2A08, 0x2A02, 0x0A97, 0x0A64, 0x0A62, 0x0A3E, 0x0A3D];

fn poll_void(c: &HidColl) -> Option<DeviceStatus> {
    let d = HidDev::open(c)?;
    d.flush();
    if !d.write(&[0xC9, 0x64], 500) {
        return None;
    }
    let r = d.read(1000)?;
    if r.len() < 5 {
        return None;
    }
    let st = r[4];
    let mut name = hid_product(c);
    if name.is_empty() {
        name = "Corsair wireless headset".to_string();
    }
    let charging = st == 4 || st == 5;
    let percent = if st == 1 || st == 2 || charging {
        clamp100((r[2] & 0x7F) as i32)
    } else {
        -1
    };
    Some(DeviceStatus {
        key: format!("corsair:{}", hex4(c.pid)),
        name,
        kind: DeviceKind::Headset,
        via: "2.4 GHz receiver".to_string(),
        connected: st != 0,
        charging,
        percent,
        ..Default::default()
    })
}

struct Bragi {
    d: HidDev,
    numbered: bool,
}

impl Bragi {
    fn open(c: &HidColl) -> Option<Self> {
        Some(Self {
            numbered: c.out_len == 64,
            d: HidDev::open(c)?,
        })
    }

    fn get(&self, target: u8, prop: u8) -> Option<u32> {
        let req: Vec<u8> = if self.numbered {
            vec![0x02, target, 0x02, prop]
        } else {
            vec![0x00, 0x02, target, 0x02, prop]
        };
        self.d.flush();
        if !self.d.write(&req, 500) {
            return None;
        }
        let source = if target == 0x08 { 0x00 } else { 0x01 };
        let end = tick_ms() + 300;
        while tick_ms() < end {
            let left = (end - tick_ms()) as u32;
            let r = self.d.read(left)?;
            if r.len() < 8 {
                return None;
            }
            if r[2] != 0x02 || r[1] != source {
                continue;
            }
            if r[3] != 0x00 {
                return None;
            }
            let val = (r[4] as u32)
                | ((r[5] as u32) << 8)
                | ((r[6] as u32) << 16)
                | ((r[7] as u32) << 24);
            return Some(val);
        }
        None
    }
}

pub fn poll(ctx: &mut PollContext) {
    for (vid, pid) in ctx.products(0x1B1C) {
        if VOID_PIDS.contains(&pid) {
            for c in ctx.find(vid, pid, |c| {
                (c.usage_page == 0xFFC5 || c.usage_page == 0xFF00) && c.out_len > 0
            }) {
                if let Some(s) = poll_void(&c) {
                    ctx.add(s, vid, pid);
                    break;
                }
            }
            continue;
        }
        let known_bragi = BRAGI_PIDS.contains(&pid);
        let colls = ctx.find(vid, pid, |c| {
            let sizes = (c.out_len == 64 || c.out_len == 65) && (c.in_len == 64 || c.in_len == 65);
            sizes
                && (c.usage_page == 0xFF42
                    || (known_bragi && c.usage_page >= 0xFF00)
                    || (known_bragi && c.iface == 4))
        });
        for c in colls {
            let Some(b) = Bragi::open(&c) else {
                continue;
            };
            let mut any = false;
            let product = hid_product(&c);
            for target in [0x09u8, 0x0A, 0x0B, 0x08] {
                if target == 0x08 && any {
                    break;
                }
                let Some(mut level) = b.get(target, 0x0F) else {
                    continue;
                };
                for _ in 0..2 {
                    if level != 0 && level <= 1000 {
                        break;
                    }
                    let Some(next) = b.get(target, 0x0F) else {
                        break;
                    };
                    level = next;
                }
                if level > 1000 {
                    continue;
                }
                let name = if product.is_empty() {
                    "Corsair wireless device".to_string()
                } else {
                    product.clone()
                };
                let mut kind = guess_kind(&name);
                if kind == DeviceKind::Other {
                    kind = kind_from_collections(&ctx.colls, vid, pid);
                }
                let charging = b.get(target, 0x10).map_or(false, |ch| ch == 1 || ch == 3);
                ctx.out.push(DeviceStatus {
                    key: format!("corsair:{}:{}", hex4(pid), target),
                    name,
                    kind,
                    via: if target == 0x08 {
                        "USB / Bluetooth".to_string()
                    } else {
                        "Corsair receiver".to_string()
                    },
                    percent: clamp100(((level + 5) / 10) as i32),
                    charging,
                    ..Default::default()
                });
                any = true;
            }
            if any {
                ctx.claim(vid, pid);
                break;
            }
        }
    }
}
