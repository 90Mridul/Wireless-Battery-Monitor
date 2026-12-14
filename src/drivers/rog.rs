use crate::drivers::{tick_ms, PollContext};
use crate::hid::{hex4, HidDev};
use crate::types::{DeviceKind, DeviceStatus};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Keyboard,
    Mouse,
}

struct Model {
    pid: u16,
    name: &'static str,
    kind: Kind,
    report_id: u8,
    iface: i32,
    col: Option<&'static str>,
    offset: usize,
    scale: i32,
}

const KB: Kind = Kind::Keyboard;
const MS: Kind = Kind::Mouse;

const MODELS: &[Model] = &[
    Model {
        pid: 0x1A85,
        name: "ROG Azoth",
        kind: KB,
        report_id: 2,
        iface: 2,
        col: Some("col02"),
        offset: 6,
        scale: 1,
    },
    Model {
        pid: 0x1A85,
        name: "ROG Azoth",
        kind: KB,
        report_id: 0,
        iface: 1,
        col: None,
        offset: 6,
        scale: 1,
    },
    Model {
        pid: 0x1A83,
        name: "ROG Azoth",
        kind: KB,
        report_id: 0,
        iface: 1,
        col: None,
        offset: 6,
        scale: 1,
    },
    Model {
        pid: 0x1B42,
        name: "ROG Azoth Extreme",
        kind: KB,
        report_id: 2,
        iface: 2,
        col: Some("col02"),
        offset: 6,
        scale: 1,
    },
    Model {
        pid: 0x1B3F,
        name: "ROG Azoth Extreme",
        kind: KB,
        report_id: 0,
        iface: 1,
        col: None,
        offset: 6,
        scale: 1,
    },
    Model {
        pid: 0x1CF1,
        name: "ROG Azoth Extreme SE",
        kind: KB,
        report_id: 2,
        iface: 2,
        col: Some("col02"),
        offset: 6,
        scale: 1,
    },
    Model {
        pid: 0x1CEF,
        name: "ROG Azoth Extreme SE",
        kind: KB,
        report_id: 0,
        iface: 1,
        col: None,
        offset: 6,
        scale: 1,
    },
    Model {
        pid: 0x1C25,
        name: "ROG Azoth X",
        kind: KB,
        report_id: 0,
        iface: 1,
        col: None,
        offset: 6,
        scale: 1,
    },
    Model {
        pid: 0x1C24,
        name: "ROG Azoth X",
        kind: KB,
        report_id: 0,
        iface: 1,
        col: None,
        offset: 6,
        scale: 1,
    },
    Model {
        pid: 0x193E,
        name: "ROG Falchion",
        kind: KB,
        report_id: 0,
        iface: 1,
        col: None,
        offset: 11,
        scale: 1,
    },
    Model {
        pid: 0x193C,
        name: "ROG Falchion",
        kind: KB,
        report_id: 0,
        iface: 1,
        col: None,
        offset: 11,
        scale: 1,
    },
    Model {
        pid: 0x1B04,
        name: "ROG Falchion RX",
        kind: KB,
        report_id: 0,
        iface: -1,
        col: None,
        offset: 11,
        scale: 1,
    },
    Model {
        pid: 0x1B06,
        name: "ROG Falchion RX Low Profile",
        kind: KB,
        report_id: 2,
        iface: 2,
        col: Some("col02"),
        offset: 11,
        scale: 1,
    },
    Model {
        pid: 0x1AB0,
        name: "ROG Strix Scope II 96",
        kind: KB,
        report_id: 2,
        iface: 2,
        col: Some("col02"),
        offset: 6,
        scale: 1,
    },
    Model {
        pid: 0x1AAE,
        name: "ROG Strix Scope II 96",
        kind: KB,
        report_id: 0,
        iface: 1,
        col: None,
        offset: 6,
        scale: 1,
    },
    Model {
        pid: 0x1B7A,
        name: "ROG Strix Scope II 96 RX",
        kind: KB,
        report_id: 2,
        iface: 2,
        col: Some("col02"),
        offset: 6,
        scale: 1,
    },
    Model {
        pid: 0x1B78,
        name: "ROG Strix Scope II 96 RX",
        kind: KB,
        report_id: 0,
        iface: 1,
        col: None,
        offset: 6,
        scale: 1,
    },
    Model {
        pid: 0x1A07,
        name: "ROG Strix Scope RX TKL",
        kind: KB,
        report_id: 0,
        iface: -1,
        col: None,
        offset: 6,
        scale: 1,
    },
    Model {
        pid: 0x18E5,
        name: "ROG Chakram",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 25,
    },
    Model {
        pid: 0x18E3,
        name: "ROG Chakram",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 25,
    },
    Model {
        pid: 0x1A1A,
        name: "ROG Chakram X",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1A18,
        name: "ROG Chakram X",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x18A0,
        name: "ROG Gladius II Wireless",
        kind: MS,
        report_id: 0,
        iface: 2,
        col: None,
        offset: 5,
        scale: 25,
    },
    Model {
        pid: 0x197F,
        name: "ROG Gladius III Wireless",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x197D,
        name: "ROG Gladius III Wireless",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1A72,
        name: "ROG Gladius III Aimpoint",
        kind: MS,
        report_id: 3,
        iface: 2,
        col: Some("col03"),
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1A72,
        name: "ROG Gladius III Aimpoint",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1A70,
        name: "ROG Gladius III Aimpoint",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1B0C,
        name: "ROG Gladius III Aimpoint EVA-02",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1B0A,
        name: "ROG Gladius III Aimpoint EVA-02",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1A94,
        name: "ROG Harpe Ace Aim Lab Edition",
        kind: MS,
        report_id: 3,
        iface: 2,
        col: Some("col03"),
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1A94,
        name: "ROG Harpe Ace Aim Lab Edition",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1A92,
        name: "ROG Harpe Ace Aim Lab Edition",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1B68,
        name: "ROG Harpe Ace Extreme",
        kind: MS,
        report_id: 3,
        iface: 2,
        col: Some("col03"),
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1B69,
        name: "ROG Harpe Ace Extreme",
        kind: MS,
        report_id: 3,
        iface: 2,
        col: Some("col03"),
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1B67,
        name: "ROG Harpe Ace Extreme",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1B65,
        name: "ROG Harpe Ace Mini",
        kind: MS,
        report_id: 3,
        iface: 2,
        col: Some("col03"),
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1B63,
        name: "ROG Harpe Ace Mini",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1AD0,
        name: "ROG Harpe II Ace",
        kind: MS,
        report_id: 3,
        iface: 2,
        col: Some("col03"),
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1C69,
        name: "ROG Harpe II Ace",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1960,
        name: "ROG Keris Wireless",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 25,
    },
    Model {
        pid: 0x195E,
        name: "ROG Keris Wireless",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 25,
    },
    Model {
        pid: 0x1A59,
        name: "ROG Keris Wireless EVA Edition",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 25,
    },
    Model {
        pid: 0x1A57,
        name: "ROG Keris Wireless EVA Edition",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 25,
    },
    Model {
        pid: 0x1A68,
        name: "ROG Keris Wireless Aimpoint",
        kind: MS,
        report_id: 3,
        iface: 2,
        col: Some("col03"),
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1A6A,
        name: "ROG Keris Wireless Aimpoint",
        kind: MS,
        report_id: 3,
        iface: 2,
        col: Some("col03"),
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1A68,
        name: "ROG Keris Wireless Aimpoint",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1A66,
        name: "ROG Keris Wireless Aimpoint",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1B1A,
        name: "ROG Keris II Ace",
        kind: MS,
        report_id: 3,
        iface: 2,
        col: Some("col03"),
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1B18,
        name: "ROG Keris II Ace",
        kind: MS,
        report_id: 3,
        iface: 2,
        col: Some("col03"),
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1B16,
        name: "ROG Keris II Ace",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1C0E,
        name: "ROG Keris II Origin",
        kind: MS,
        report_id: 3,
        iface: 2,
        col: Some("col03"),
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1C0C,
        name: "ROG Keris II Origin",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1D4E,
        name: "ROG Keris II Origin KJP",
        kind: MS,
        report_id: 3,
        iface: 2,
        col: Some("col03"),
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1D4C,
        name: "ROG Keris II Origin KJP",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1908,
        name: "ROG Pugio II",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 25,
    },
    Model {
        pid: 0x1906,
        name: "ROG Pugio II",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 25,
    },
    Model {
        pid: 0x1979,
        name: "ROG Spatha X",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1977,
        name: "ROG Spatha X",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x18B4,
        name: "ROG Strix Carry",
        kind: MS,
        report_id: 0,
        iface: 1,
        col: None,
        offset: 7,
        scale: 25,
    },
    Model {
        pid: 0x1949,
        name: "ROG Strix Impact II Wireless",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 25,
    },
    Model {
        pid: 0x1947,
        name: "ROG Strix Impact II Wireless",
        kind: MS,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 25,
    },
    Model {
        pid: 0x1AD7,
        name: "ROG Strix Impact III Wireless",
        kind: MS,
        report_id: 3,
        iface: 2,
        col: Some("col03"),
        offset: 5,
        scale: 1,
    },
];

fn path_has(path: &str, tag: &str) -> bool {
    path.to_ascii_lowercase().contains(tag)
}

enum Reply {
    Ok(Vec<u8>),
    Asleep,
    None,
}

fn query(d: &HidDev, rid: u8, cmd: u8, sub: u8) -> Reply {
    d.flush();
    if !d.write(&[rid, cmd, sub], 500) {
        return Reply::None;
    }
    let end = tick_ms() + 500;
    while tick_ms() < end {
        let left = (end - tick_ms()) as u32;
        let Some(mut r) = d.read(left) else {
            return Reply::None;
        };
        if r.len() < 11 {
            return Reply::None;
        }
        if rid == 0 {
            r.insert(0, 0x00);
        }
        if r.len() < 12 {
            continue;
        }
        if r[1] == 0xFF && r[2] == 0xAA {
            return Reply::Asleep;
        }
        if r[1] == cmd && r[2] == sub {
            return Reply::Ok(r);
        }
    }
    Reply::None
}

fn read_model(d: &HidDev, m: &Model) -> Option<DeviceStatus> {
    let sub = if m.kind == KB { 0x01 } else { 0x07 };
    let res = query(d, m.report_id, 0x12, sub);
    let mut s = DeviceStatus {
        key: format!(
            "rog:{}:{}",
            hex4(m.pid),
            if m.kind == KB { "kb" } else { "ms" }
        ),
        name: m.name.to_string(),
        kind: if m.kind == KB {
            DeviceKind::Keyboard
        } else {
            DeviceKind::Mouse
        },
        via: if m.report_id != 0 {
            "ROG Omni Receiver".to_string()
        } else {
            "2.4 GHz receiver / USB".to_string()
        },
        ..Default::default()
    };
    match res {
        Reply::None => return None,
        Reply::Asleep => s.asleep = true,
        Reply::Ok(r) => {
            if m.kind == KB {
                if let Some(&b) = r.get(m.offset) {
                    if b <= 100 {
                        s.percent = b as i32;
                    }
                }
                s.charging = r.get(9).copied().unwrap_or(0) == 1;
            } else {
                let v = r.get(m.offset).copied().unwrap_or(0) as i32 * m.scale;
                if (1..=100).contains(&v) {
                    s.percent = v;
                } else {
                    s.asleep = true;
                }
                s.charging = r.get(10).copied().unwrap_or(0) != 0;
            }
        }
    }
    Some(s)
}

fn add_once(ctx: &mut PollContext, seen: &mut Vec<String>, s: DeviceStatus) {
    if !seen.iter().any(|n| n == &s.name) {
        seen.push(s.name.clone());
        ctx.out.push(s);
    }
}

fn poll_omni(ctx: &mut PollContext, seen: &mut Vec<String>) {
    if ctx.is_claimed(0x0B05, 0x1ACE) {
        return;
    }
    let list = ctx.find(0x0B05, 0x1ACE, |c| {
        c.iface == 2 && c.out_len >= 12 && path_has(&c.path, "col01")
    });
    let Some(first) = list.first() else {
        return;
    };
    let Some(d) = HidDev::open(first) else {
        return;
    };
    let Reply::Ok(r) = query(&d, 0x01, 0xA0, 0x00) else {
        return;
    };
    ctx.claim(0x0B05, 0x1ACE);
    let mut at = 5usize;
    while at + 1 < r.len() {
        let pid = (r[at] as u16) | ((r[at + 1] as u16) << 8);
        if pid == 0 {
            break;
        }
        for m in MODELS {
            if m.pid != pid || m.report_id == 0 {
                continue;
            }
            let Some(col) = m.col else {
                continue;
            };
            for c in ctx.find(0x0B05, 0x1ACE, |c| {
                c.iface == 2 && c.out_len >= 12 && path_has(&c.path, col)
            }) {
                if let Some(dev) = HidDev::open(&c) {
                    if let Some(s) = read_model(&dev, m) {
                        add_once(ctx, seen, s);
                        break;
                    }
                }
            }
            break;
        }
        at += 4;
    }
}

pub fn poll(ctx: &mut PollContext) {
    let mut seen = Vec::new();
    poll_omni(ctx, &mut seen);
    for m in MODELS {
        if ctx.is_claimed(0x0B05, m.pid) {
            continue;
        }
        let colls = ctx.find(0x0B05, m.pid, |c| {
            if c.out_len < 12 || c.usage_page < 0xFF00 {
                return false;
            }
            if m.iface >= 0 && c.iface != m.iface {
                return false;
            }
            m.col.map_or(true, |tag| path_has(&c.path, tag))
        });
        for c in colls {
            if let Some(d) = HidDev::open(&c) {
                if let Some(s) = read_model(&d, m) {
                    add_once(ctx, &mut seen, s);
                    ctx.claim(0x0B05, m.pid);
                    break;
                }
            }
        }
    }
}
