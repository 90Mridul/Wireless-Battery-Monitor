use crate::drivers::{tick_ms, PollContext};
use crate::hid::{clamp100, hex4, map_to_100, HidColl, HidDev};
use crate::types::{DeviceKind, DeviceStatus};

fn write_read(d: &HidDev, req: &[u8], timeout_ms: u32) -> Option<Vec<u8>> {
    d.flush();
    if !d.write(req, 500) {
        return None;
    }
    d.read(timeout_ms)
}

fn headset(pid: u16, name: &str) -> DeviceStatus {
    DeviceStatus {
        key: format!("steelseries:{}", hex4(pid)),
        name: name.to_string(),
        kind: DeviceKind::Headset,
        via: "2.4 GHz receiver".to_string(),
        ..Default::default()
    }
}

fn arctis1(d: &HidDev, pid: u16) -> Option<DeviceStatus> {
    let r = write_read(d, &[0x06, 0x12], 1000)?;
    if r.len() < 4 {
        return None;
    }
    let mut s = headset(pid, "SteelSeries Arctis 1 Wireless");
    s.connected = r[2] != 0x01;
    if s.connected {
        s.percent = clamp100(r[3] as i32);
    }
    Some(s)
}

fn arctis7(d: &HidDev, pid: u16) -> Option<DeviceStatus> {
    let r = write_read(d, &[0x06, 0x18], 1000)?;
    if r.len() < 3 {
        return None;
    }
    let name = if pid == 0x1252 {
        "SteelSeries Arctis Pro"
    } else {
        "SteelSeries Arctis 7"
    };
    let mut s = headset(pid, name);
    s.percent = clamp100(r[2] as i32);
    s.connected = r[2] != 0;
    Some(s)
}

fn arctis9(d: &HidDev, pid: u16) -> Option<DeviceStatus> {
    let r = write_read(d, &[0x00, 0x20], 1000)?;
    if r.len() < 5 {
        return None;
    }
    let mut s = headset(pid, "SteelSeries Arctis 9");
    s.percent = map_to_100(r[3] as i32, 0x64, 0x9A);
    s.charging = r[4] == 0x01;
    Some(s)
}

fn arctis_pro_wireless(d: &HidDev, pid: u16) -> Option<DeviceStatus> {
    let r = write_read(d, &[0x41, 0xAA], 1000)?;
    if r.is_empty() {
        return None;
    }
    let mut s = headset(pid, "SteelSeries Arctis Pro Wireless");
    s.connected = r[0] != 0x02;
    if s.connected {
        if let Some(r2) = write_read(d, &[0x40, 0xAA], 1000) {
            if !r2.is_empty() {
                s.percent = map_to_100(r2[0] as i32, 0, 4);
            }
        }
    }
    Some(s)
}

fn nova_pro_wireless(d: &HidDev, pid: u16) -> Option<DeviceStatus> {
    let r = write_read(d, &[0x06, 0xB0], 1000)?;
    if r.len() < 16 {
        return None;
    }
    let mut s = headset(pid, "SteelSeries Arctis Nova Pro Wireless");
    s.connected = r[15] != 0x01;
    s.charging = r[15] == 0x02;
    if s.connected {
        s.percent = map_to_100(r[6] as i32, 0, 8);
    }
    Some(s)
}

fn nova_family(d: &HidDev, pid: u16) -> Option<DeviceStatus> {
    let r = write_read(d, &[0x00, 0xB0], 1000)?;
    if r.len() < 7 {
        return None;
    }
    let mut s = if matches!(pid, 0x220E | 0x2212 | 0x2216 | 0x2236) {
        let mut s = headset(pid, "SteelSeries Arctis 7+");
        s.connected = r[1] != 0x01;
        s.percent = map_to_100(r[2] as i32, 0, 4);
        s.charging = r[3] == 0x01;
        s
    } else if matches!(pid, 0x2269 | 0x226D | 0x2232 | 0x2253) {
        let name = if matches!(pid, 0x2232 | 0x2253) {
            "SteelSeries Arctis Nova 5"
        } else {
            "SteelSeries Arctis Nova 3P Wireless"
        };
        let mut s = headset(pid, name);
        s.connected = r[1] != 0x02;
        s.percent = clamp100(r[3] as i32);
        s.charging = r[4] == 0x01;
        s
    } else if pid == 0x230A {
        let mut s = headset(pid, "SteelSeries Arctis GameBuds");
        let mut lvl = -1i32;
        if r[3] == 0x03 {
            lvl = r[5] as i32;
        }
        if r[4] == 0x03 {
            lvl = if lvl < 0 {
                r[6] as i32
            } else {
                lvl.min(r[6] as i32)
            };
        }
        s.connected = lvl >= 0;
        s.percent = if lvl >= 0 { clamp100(lvl) } else { -1 };
        s
    } else {
        let discrete = matches!(pid, 0x2202 | 0x2206 | 0x220A | 0x223A | 0x227A | 0x22A4);
        let mut s = headset(pid, "SteelSeries Arctis Nova 7");
        s.connected = r[3] != 0x00;
        s.charging = r[3] == 0x01 || r[3] == 0x02;
        s.percent = if discrete {
            map_to_100(r[2] as i32, 0, 4)
        } else {
            clamp100(r[2] as i32)
        };
        s
    };
    if !s.connected {
        s.percent = -1;
    }
    Some(s)
}

fn mouse(pid: u16, name: &str, wired: bool) -> DeviceStatus {
    DeviceStatus {
        key: format!("steelseries:{}", hex4(pid)),
        name: name.to_string(),
        kind: DeviceKind::Mouse,
        via: if wired {
            "USB cable".to_string()
        } else {
            "2.4 GHz receiver".to_string()
        },
        ..Default::default()
    }
}

fn aerox(d: &HidDev, pid: u16) -> Option<DeviceStatus> {
    let wired = matches!(pid, 0x183A | 0x1854 | 0x185A | 0x1842);
    let r = write_read(d, &[0x00, if wired { 0x92 } else { 0xD2 }], 300)?;
    if r.len() < 2 {
        return None;
    }
    let name = match pid {
        0x1838 | 0x183A => "SteelSeries Aerox 3 Wireless",
        0x1852 | 0x1854 => "SteelSeries Aerox 5 Wireless",
        0x1858 | 0x185A => "SteelSeries Aerox 9 Wireless",
        _ => "SteelSeries Prime Wireless",
    };
    let mut s = mouse(pid, name, wired);
    let raw = (r[1] & 0x7F) as i32;
    s.charging = (r[1] & 0x80) != 0;
    if raw == 0 {
        s.connected = false;
    } else {
        s.percent = clamp100((raw - 1) * 5);
    }
    Some(s)
}

fn rival(d: &HidDev, pid: u16) -> Option<DeviceStatus> {
    let r = write_read(d, &[0x00, 0xAA, 0x01], 300)?;
    if r.len() < 3 {
        return None;
    }
    let name = match pid {
        0x172B => "SteelSeries Rival 650 Wireless",
        0x1872 => "SteelSeries Rival 3 Wireless Gen 2",
        _ => "SteelSeries Rival 3 Wireless",
    };
    let mut s = mouse(pid, name, pid == 0x172B);
    s.percent = clamp100(r[0] as i32);
    s.charging = r[2] != 0;
    Some(s)
}

fn rival_pro(d: &HidDev, pid: u16) -> Option<DeviceStatus> {
    d.flush();
    if !d.write(&[0x00, 0x92], 500) {
        return None;
    }
    let end = tick_ms() + 500;
    let r = loop {
        let now = tick_ms();
        if now >= end {
            return None;
        }
        let left = (end - now) as u32;
        let r = d.read(left)?;
        if r.len() < 3 {
            return None;
        }
        if r[0] == 0x92 && r[1] == 0x00 {
            break r;
        }
    };
    if r[2] > 100 {
        return None;
    }
    let mut s = mouse(pid, "SteelSeries Rival Pro", false);
    s.via = "UWB base station".to_string();
    s.percent = r[2] as i32;
    Some(s)
}

struct Model {
    pids: &'static [u16],
    accept: fn(&HidColl) -> bool,
    poll_fn: fn(&HidDev, u16) -> Option<DeviceStatus>,
}

fn page_ff43(c: &HidColl) -> bool {
    c.usage_page == 0xFF43 && c.usage == 0x0202
}
fn page_ffc0(c: &HidColl) -> bool {
    c.usage_page == 0xFFC0 && c.usage == 0x0001
}
fn iface0(c: &HidColl) -> bool {
    c.iface == 0 && c.out_len > 0
}
fn iface2(c: &HidColl) -> bool {
    c.iface == 2 && c.out_len > 0
}
fn iface3(c: &HidColl) -> bool {
    c.iface == 3 && c.out_len > 0
}
fn iface4(c: &HidColl) -> bool {
    c.iface == 4 && c.out_len > 0
}

const MODELS: &[Model] = &[
    Model {
        pids: &[0x12B3, 0x12B6, 0x12D7],
        accept: page_ff43,
        poll_fn: arctis1,
    },
    Model {
        pids: &[0x1260, 0x12AD, 0x1252],
        accept: page_ff43,
        poll_fn: arctis7,
    },
    Model {
        pids: &[0x12C2],
        accept: iface0,
        poll_fn: arctis9,
    },
    Model {
        pids: &[0x1290],
        accept: iface0,
        poll_fn: arctis_pro_wireless,
    },
    Model {
        pids: &[0x12E0],
        accept: iface4,
        poll_fn: nova_pro_wireless,
    },
    Model {
        pids: &[
            0x220E, 0x2212, 0x2216, 0x2236, 0x2269, 0x226D, 0x2232, 0x2253, 0x230A, 0x2202, 0x22A1,
            0x227E, 0x2206, 0x2258, 0x229E, 0x22AD, 0x223A, 0x22A9, 0x227A, 0x22A4, 0x22A5, 0x220A,
            0x22A7,
        ],
        accept: page_ffc0,
        poll_fn: nova_family,
    },
    Model {
        pids: &[
            0x1838, 0x183A, 0x1852, 0x1854, 0x1858, 0x185A, 0x1840, 0x1842,
        ],
        accept: iface3,
        poll_fn: aerox,
    },
    Model {
        pids: &[0x1830, 0x1872],
        accept: iface3,
        poll_fn: rival,
    },
    Model {
        pids: &[0x172B],
        accept: iface0,
        poll_fn: rival,
    },
    Model {
        pids: &[0x1880],
        accept: iface2,
        poll_fn: rival_pro,
    },
];

pub fn poll(ctx: &mut PollContext) {
    for (vid, pid) in ctx.products(0x1038) {
        for m in MODELS {
            if !m.pids.contains(&pid) {
                continue;
            }
            for c in ctx.find(vid, pid, m.accept) {
                if let Some(d) = HidDev::open(&c) {
                    if let Some(s) = (m.poll_fn)(&d, pid) {
                        ctx.add(s, vid, pid);
                        break;
                    }
                }
            }
            break;
        }
    }
}
