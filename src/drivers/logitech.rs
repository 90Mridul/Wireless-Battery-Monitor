use crate::drivers::{tick_ms, PollContext};
use crate::hid::{guess_kind, hex4, hid_product, interpolate, HidDev};
use crate::types::{DeviceKind, DeviceStatus};

const SW_ID: u8 = 0x0D;

struct Hidpp {
    s: Option<HidDev>,
    l: Option<HidDev>,
}

enum ReqRes {
    Reply(Vec<u8>),
    Error(u8),
    NoAnswer,
}

impl Hidpp {
    fn open(
        short_c: Option<&crate::hid::HidColl>,
        long_c: Option<&crate::hid::HidColl>,
    ) -> Option<Self> {
        let s = short_c.and_then(HidDev::open);
        let l = long_c.and_then(HidDev::open);
        if s.is_none() && l.is_none() {
            return None;
        }
        Some(Self { s, l })
    }

    fn request(
        &self,
        idx: u8,
        b2: u8,
        b3: u8,
        params: &[u8],
        force_short: bool,
        timeout_ms: u64,
    ) -> ReqRes {
        let use_long = self.l.is_some() && !force_short;
        let dev = if use_long {
            self.l.as_ref()
        } else {
            self.s.as_ref()
        };
        let Some(dev) = dev else {
            return ReqRes::NoAnswer;
        };
        let mut msg = vec![0u8; if use_long { 20 } else { 7 }];
        msg[0] = if use_long { 0x11 } else { 0x10 };
        msg[1] = idx;
        msg[2] = b2;
        msg[3] = b3;
        for (i, &v) in params.iter().enumerate() {
            if 4 + i < msg.len() {
                msg[4 + i] = v;
            }
        }
        if !dev.write(&msg, 500) {
            return ReqRes::NoAnswer;
        }
        let end = tick_ms() + timeout_ms;
        while tick_ms() < end {
            for d in [&self.l, &self.s].into_iter().flatten() {
                let Some(r) = d.read(15) else {
                    continue;
                };
                if r.len() < 7 || (r[0] != 0x10 && r[0] != 0x11) || r[1] != idx {
                    continue;
                }
                if r[2] == b2 && r[3] == b3 {
                    return ReqRes::Reply(r[4..].to_vec());
                }
                if (r[2] == 0xFF || r[2] == 0x8F) && r[3] == b2 && r[4] == b3 {
                    return ReqRes::Error(r[5]);
                }
            }
        }
        ReqRes::NoAnswer
    }

    fn call(&self, idx: u8, feature: u8, func: u8, params: &[u8]) -> Option<Vec<u8>> {
        match self.request(idx, feature, (func << 4) | SW_ID, params, false, 500) {
            ReqRes::Reply(p) => Some(p),
            _ => None,
        }
    }

    fn feature_index(&self, idx: u8, feature_id: u16) -> u8 {
        self.call(idx, 0x00, 0, &[(feature_id >> 8) as u8, feature_id as u8])
            .and_then(|p| p.first().copied())
            .unwrap_or(0)
    }
}

fn li_ion_percent(mv: i32) -> i32 {
    const V: &[i32] = &[
        4186, 4067, 3989, 3922, 3859, 3811, 3778, 3751, 3717, 3671, 3646, 3579, 3500,
    ];
    const P: &[i32] = &[100, 90, 80, 70, 60, 50, 40, 30, 20, 10, 5, 2, 0];
    interpolate(mv, V, P)
}

fn headset_percent(pid: u16, mv: i32) -> i32 {
    const G533_V: &[i32] = &[4200, 3850, 3790, 3750, 3680, 3330];
    const G533_P: &[i32] = &[100, 50, 30, 20, 5, 0];
    const G535_V: &[i32] = &[4175, 3817, 3766, 3730, 3664, 3310];
    const G633_V: &[i32] = &[4100, 3950, 3850, 3750, 3650, 3500, 3300, 3150];
    const G633_P: &[i32] = &[100, 80, 60, 40, 20, 10, 5, 0];
    const GPRO_V: &[i32] = &[4150, 3830, 3780, 3740, 3670, 3320];
    const DEF_V: &[i32] = &[4100, 3850, 3780, 3730, 3650, 3300];
    match pid {
        0x0A66 => interpolate(mv, G533_V, G533_P),
        0x0AC4 => interpolate(mv, G535_V, G533_P),
        0x0A5C | 0x0A89 | 0x0A5B | 0x0A87 | 0x0AB5 | 0x0AFE => interpolate(mv, G633_V, G633_P),
        0x0AA7 | 0x0AAA | 0x0ABA | 0x0AFB => interpolate(mv, GPRO_V, G533_P),
        _ => interpolate(mv, DEF_V, G533_P),
    }
}

fn kind_from_type(t: u8) -> DeviceKind {
    match t {
        0x00 | 0x02 => DeviceKind::Keyboard,
        0x03 | 0x04 | 0x05 => DeviceKind::Mouse,
        0x08 => DeviceKind::Headset,
        0x0B | 0x0C => DeviceKind::Gamepad,
        _ => DeviceKind::Other,
    }
}

fn read_battery_20(h: &Hidpp, idx: u8, pid: u16, s: &mut DeviceStatus) -> bool {
    let f = h.feature_index(idx, 0x1004);
    if f != 0 {
        if let Some(p) = h.call(idx, f, 1, &[]) {
            if p.len() >= 3 {
                let soc = p[0] as i32;
                let level = p[1];
                let st = p[2];
                if (1..=100).contains(&soc) {
                    s.percent = soc;
                } else if level != 0 {
                    s.percent = if (level & 8) != 0 {
                        100
                    } else if (level & 4) != 0 {
                        60
                    } else if (level & 2) != 0 {
                        20
                    } else {
                        5
                    };
                    s.level_text = if (level & 8) != 0 {
                        "Full"
                    } else if (level & 4) != 0 {
                        "Good"
                    } else if (level & 2) != 0 {
                        "Low"
                    } else {
                        "Critical"
                    }
                    .to_string();
                }
                s.charging = matches!(st, 1..=3);
                return true;
            }
        }
    }

    let f = h.feature_index(idx, 0x1000);
    if f != 0 {
        if let Some(p) = h.call(idx, f, 0, &[]) {
            if p.len() >= 3 {
                let st = p[2];
                s.charging = (1..=4).contains(&st);
                s.percent = if p[0] <= 100 { p[0] as i32 } else { -1 };
                if s.percent == 0 && st == 3 {
                    s.percent = 100;
                }
                return true;
            }
        }
    }

    let f = h.feature_index(idx, 0x1001);
    if f != 0 {
        if let Some(p) = h.call(idx, f, 0, &[]) {
            if p.len() >= 3 {
                s.millivolts = ((p[0] as i32) << 8) | (p[1] as i32);
                s.charging = (p[2] & 0x80) != 0;
                if s.millivolts != 0 {
                    s.percent = li_ion_percent(s.millivolts);
                }
                return true;
            }
        }
    }

    let f = h.feature_index(idx, 0x1F20);
    if f != 0 {
        if let Some(p) = h.call(idx, f, 0, &[]) {
            if p.len() >= 3 {
                s.millivolts = ((p[0] as i32) << 8) | (p[1] as i32);
                s.charging = p[2] == 0x03;
                if s.millivolts != 0 {
                    s.percent = headset_percent(pid, s.millivolts);
                }
                return true;
            }
        }
    }
    false
}

fn read_name_and_type_20(h: &Hidpp, idx: u8, s: &mut DeviceStatus) {
    let f = h.feature_index(idx, 0x0005);
    if f == 0 {
        return;
    }
    if let Some(p) = h.call(idx, f, 0, &[]) {
        if !p.is_empty() {
            let len = p[0] as usize;
            let mut name = Vec::new();
            while name.len() < len {
                let Some(chunk) = h.call(idx, f, 1, &[name.len() as u8]) else {
                    break;
                };
                if chunk.is_empty() {
                    break;
                }
                let before = name.len();
                for ch in chunk {
                    if name.len() >= len || ch == 0 {
                        break;
                    }
                    name.push(ch);
                }
                if name.len() == before {
                    break;
                }
            }
            if !name.is_empty() {
                let w =
                    String::from_utf16_lossy(&name.iter().map(|&b| b as u16).collect::<Vec<_>>());
                s.name = if w.starts_with("Logitech") || w.starts_with("G ") || w.starts_with("MX")
                {
                    w
                } else {
                    format!("Logitech {}", w)
                };
            }
        }
    }
    if let Some(p) = h.call(idx, f, 2, &[]) {
        if !p.is_empty() {
            s.kind = kind_from_type(p[0]);
        }
    }
}

fn read_battery_10(h: &Hidpp, idx: u8, s: &mut DeviceStatus) -> bool {
    if let ReqRes::Reply(p) = h.request(idx, 0x81, 0x0D, &[], true, 500) {
        if p.len() >= 3 && p[0] >= 1 && p[0] <= 100 {
            s.percent = p[0] as i32;
            s.charging = (0x21..=0x26).contains(&p[2]);
            return true;
        }
    }
    if let ReqRes::Reply(p) = h.request(idx, 0x81, 0x07, &[], true, 500) {
        if p.len() >= 2 && p[0] != 0 {
            const PCT: &[i32] = &[0, 5, 10, 20, 35, 50, 75, 100];
            let idx_p = (p[0] as usize).min(7);
            s.percent = PCT[idx_p];
            s.level_text = if p[0] >= 7 {
                "Full"
            } else if p[0] >= 5 {
                "Good"
            } else if p[0] >= 3 {
                "Low"
            } else {
                "Critical"
            }
            .to_string();
            s.charging = (0x21..=0x26).contains(&p[1]);
            return true;
        }
    }
    false
}

pub fn poll(ctx: &mut PollContext) {
    for (vid, pid) in ctx.products(0x046D) {
        let shorts = ctx.find(vid, pid, |c| {
            c.usage_page == 0xFF00 && c.usage == 0x0001 && c.out_len == 7
        });
        let longs = ctx.find(vid, pid, |c| {
            ((c.usage_page == 0xFF00 && c.usage == 0x0002)
                || (c.usage_page == 0xFF43 && c.usage == 0x0202))
                && c.out_len == 20
        });
        if shorts.is_empty() && longs.is_empty() {
            continue;
        }
        let Some(h) = Hidpp::open(shorts.first(), longs.first()) else {
            continue;
        };

        let product = longs
            .first()
            .or_else(|| shorts.first())
            .map(hid_product)
            .unwrap_or_default();
        let is_receiver = product.contains("Receiver") || product.contains("USB Receiver");

        let direct = !is_receiver
            && matches!(
                h.request(0xFF, 0x00, 0x10 | SW_ID, &[0, 0, 0x5A], false, 400),
                ReqRes::Reply(ref p) if p.len() >= 3 && p[0] >= 2
            );
        let indices: &[u8] = if direct { &[0xFF] } else { &[1, 2, 3, 4, 5, 6] };

        let mut any = false;
        for &idx in indices {
            let mut s = DeviceStatus {
                key: format!("logi:{}:{}", hex4(pid), idx),
                name: if idx == 0xFF && !product.is_empty() {
                    product.clone()
                } else {
                    "Logitech wireless device".to_string()
                },
                via: if idx == 0xFF {
                    "USB / Bluetooth".to_string()
                } else {
                    "Logitech receiver".to_string()
                },
                grace_sec: if idx == 0xFF { 0 } else { 1800 },
                ..Default::default()
            };
            s.kind = guess_kind(&s.name);

            let mut found = false;
            match h.request(idx, 0x00, 0x10 | SW_ID, &[0, 0, 0x5A], false, 400) {
                ReqRes::Reply(p) if p.len() >= 3 && p[0] >= 2 => {
                    read_name_and_type_20(&h, idx, &mut s);
                    found = read_battery_20(&h, idx, pid, &mut s);
                    if found
                        && s.kind == DeviceKind::Other
                        && longs.first().map_or(false, |c| c.usage_page == 0xFF43)
                    {
                        s.kind = DeviceKind::Headset;
                    }
                }
                ReqRes::Error(0x01) => {
                    found = read_battery_10(&h, idx, &mut s);
                }
                _ => {}
            }
            if found {
                if s.kind == DeviceKind::Other {
                    s.kind = guess_kind(&s.name);
                }
                ctx.out.push(s);
                any = true;
            }
        }
        if any {
            ctx.claim(vid, pid);
        }
    }
}
