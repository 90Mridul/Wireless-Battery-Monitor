use crate::drivers::{tick_ms, PollContext};
use crate::hid::{clamp100, hex4, HidColl, HidDev};
use crate::types::{DeviceKind, DeviceStatus};

fn query<F>(d: &HidDev, req: &[u8], timeout_ms: u64, mut pred: F) -> Option<Vec<u8>>
where
    F: FnMut(&[u8]) -> bool,
{
    if !d.write(req, 500) {
        return None;
    }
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

fn base(pid: u16, name: &str) -> DeviceStatus {
    DeviceStatus {
        key: format!("hyperx:{}", hex4(pid)),
        name: name.to_string(),
        kind: DeviceKind::Headset,
        via: "2.4 GHz receiver".to_string(),
        ..Default::default()
    }
}

fn cloud3(c: &HidColl) -> Option<DeviceStatus> {
    let d = HidDev::open(c)?;
    let r = query(&d, &[0x66, 0x82], 800, |r| {
        r.len() >= 5 && r[0] == 0x66 && r[1] == 0x82
    })?;
    let name = if c.pid == 0x069F || c.pid == 0x0995 {
        "HyperX Cloud II Core Wireless"
    } else {
        "HyperX Cloud III Wireless"
    };
    let mut s = base(c.pid, name);
    s.connected = r[2] != 0;
    if s.connected {
        if let Some(r) = query(&d, &[0x66, 0x8A], 800, |r| {
            r.len() >= 5 && r[0] == 0x66 && r[1] == 0x8A
        }) {
            s.charging = r[2] == 1;
        }
        if let Some(r) = query(&d, &[0x66, 0x89], 800, |r| {
            r.len() >= 5 && r[0] == 0x66 && r[1] == 0x89
        }) {
            if r[4] <= 100 {
                s.percent = r[4] as i32;
                s.millivolts = ((r[2] as i32) << 8) | (r[3] as i32);
            }
        }
    }
    Some(s)
}

fn cloud2(c: &HidColl) -> Option<DeviceStatus> {
    let d = HidDev::open(c)?;
    let r = query(&d, &[0x06, 0xFF, 0xBB, 0x02], 1000, |r| {
        r.len() >= 8 && r[0] == 0x06 && r[1] == 0xFF && r[2] == 0xBB && r[3] == 0x02
    })?;
    if r[7] > 100 {
        return None;
    }
    let mut s = base(c.pid, "HyperX Cloud II Wireless");
    s.percent = r[7] as i32;
    s.millivolts = ((r[5] as i32) << 8) | (r[6] as i32);
    if let Some(r) = query(&d, &[0x06, 0xFF, 0xBB, 0x03], 1000, |r| {
        r.len() >= 8 && r[0] == 0x06 && r[1] == 0xFF && r[2] == 0xBB && r[3] == 0x03
    }) {
        s.charging = r[4] == 1;
    }
    Some(s)
}

fn cloud2_kingston(c: &HidColl) -> Option<DeviceStatus> {
    let d = HidDev::open(c)?;
    let mut req = [
        0x06, 0x00, 0x02, 0x00, 0x9A, 0x00, 0x00, 0x68, 0x4A, 0x8E, 0x0A, 0x00, 0x00, 0x00, 0xBB,
        0x02, 0x00,
    ];
    let r = query(&d, &req, 1000, |r| {
        r.len() >= 8 && r[0] == 0x0B && r[2] == 0xBB && r[3] == 0x02
    })?;
    if r[7] > 100 {
        return None;
    }
    let mut s = base(c.pid, "HyperX Cloud II Wireless");
    s.percent = r[7] as i32;
    req[15] = 0x03;
    if let Some(r) = query(&d, &req, 1000, |r| {
        r.len() >= 8 && r[0] == 0x0B && r[2] == 0xBB && r[3] == 0x03
    }) {
        s.charging = r[4] == 1;
    }
    Some(s)
}

fn cloud_alpha(c: &HidColl) -> Option<DeviceStatus> {
    let d = HidDev::open(c)?;
    let r = query(&d, &[0x21, 0xBB, 0x03], 1000, |r| {
        r.len() >= 4 && r[0] == 0x21 && r[2] == 0x03
    })?;
    let mut s = base(c.pid, "HyperX Cloud Alpha Wireless");
    s.connected = r[3] != 0x01;
    if !s.connected {
        return Some(s);
    }
    if let Some(r) = query(&d, &[0x21, 0xBB, 0x0C], 1000, |r| {
        r.len() >= 4 && r[0] == 0x21 && r[2] == 0x0C
    }) {
        s.charging = r[3] == 0x01;
    }
    if let Some(r) = query(&d, &[0x21, 0xBB, 0x0B], 1000, |r| {
        r.len() >= 4 && r[0] == 0x21 && r[2] == 0x0B
    }) {
        if r[3] <= 100 {
            s.percent = r[3] as i32;
        }
    }
    Some(s)
}

fn cloud_alpha2(c: &HidColl) -> Option<DeviceStatus> {
    let d = HidDev::open(c)?;
    let r = query(&d, &[0x52, 0x01], 1000, |r| {
        r.len() >= 8 && r[0] == 0x53 && r[1] == 0x01
    })?;
    let mut s = base(c.pid, "HyperX Cloud Alpha 2 Wireless");
    s.connected = r[2] != 0;
    if s.connected {
        if let Some(r) = query(&d, &[0x50, 0x02], 1000, |r| {
            r.len() >= 8 && r[0] == 0x51 && r[1] == 0x02
        }) {
            if r[2] <= 100 {
                s.percent = r[2] as i32;
                s.charging = r[3] == 0x01;
                s.millivolts = (r[6] as i32) | ((r[7] as i32) << 8);
            }
        }
    }
    Some(s)
}

fn cloud_flight(c: &HidColl) -> Option<DeviceStatus> {
    let d = HidDev::open(c)?;
    let r = query(&d, &[0x21, 0xFF, 0x05], 1000, |r| r.len() >= 5)?;
    let mv = ((r[3] as i32) << 8) | (r[4] as i32);
    let mut s = base(c.pid, "HyperX Cloud Flight");
    s.millivolts = mv;
    if mv > 0x100B {
        s.charging = true;
    } else if mv <= 3648 {
        s.percent = clamp100((0.00125 * mv as f64) as i32);
    } else if mv > 3975 {
        s.percent = 100;
    } else {
        let v = mv as f64;
        let pct = 0.00000002547505 * v.powi(4) - 0.0003900299 * v.powi(3) + 2.238321 * v * v
            - 5706.256 * v
            + 5452299.0;
        s.percent = clamp100(pct.round() as i32);
    }
    Some(s)
}

fn cloud3s(c: &HidColl) -> Option<DeviceStatus> {
    let d = HidDev::open(c)?;
    let r = query(&d, &[0x0C, 0x02, 0x03, 0x01, 0x00, 0x02], 1000, |r| {
        r.len() >= 7 && r[0] == 0x0C && r[5] == 0x02 && r[6] != 0xFF
    })?;
    let mut s = base(c.pid, "HyperX Cloud III S Wireless");
    s.connected = r[6] == 2;
    if !s.connected {
        return Some(s);
    }
    if let Some(r) = query(&d, &[0x0C, 0x02, 0x03, 0x01, 0x00, 0x06], 1000, |r| {
        r.len() >= 7 && r[0] == 0x0C && r[5] == 0x06 && r[6] != 0xFF
    }) {
        if r[6] <= 100 {
            s.percent = r[6] as i32;
        }
    }
    if let Some(r) = query(&d, &[0x0C, 0x02, 0x03, 0x01, 0x00, 0x48], 1000, |r| {
        r.len() >= 7 && r[0] == 0x0C && r[5] == 0x48 && r[6] != 0xFF
    }) {
        s.charging = r[6] == 1 || r[6] == 2;
    }
    Some(s)
}

struct Model {
    vid: u16,
    pids: &'static [u16],
    accept: fn(&HidColl) -> bool,
    poll_fn: fn(&HidColl) -> Option<DeviceStatus>,
}

const MODELS: &[Model] = &[
    Model {
        vid: 0x03F0,
        pids: &[0x05B7, 0x0C9D],
        accept: |c| c.out_len == 62 && c.in_len == 62,
        poll_fn: cloud3,
    },
    Model {
        vid: 0x03F0,
        pids: &[0x069F, 0x0995],
        accept: |c| c.usage_page >= 0xFF00 && c.out_len >= 62 && c.in_len >= 62,
        poll_fn: cloud3,
    },
    Model {
        vid: 0x03F0,
        pids: &[0x06BE, 0x02CC],
        accept: |c| c.usage_page >= 0xFF00 && c.out_len >= 7,
        poll_fn: cloud3s,
    },
    Model {
        vid: 0x03F0,
        pids: &[0x0696, 0x018B, 0x0D93],
        accept: |c| c.usage_page == 0xFF90 && c.usage == 0x0303,
        poll_fn: cloud2,
    },
    Model {
        vid: 0x0951,
        pids: &[0x1718],
        accept: |c| c.out_len == 62,
        poll_fn: cloud2_kingston,
    },
    Model {
        vid: 0x03F0,
        pids: &[0x098D],
        accept: |c| c.usage_page >= 0xFF00 && c.out_len >= 3,
        poll_fn: cloud_alpha,
    },
    Model {
        vid: 0x03F0,
        pids: &[0x08BE],
        accept: |c| c.usage_page == 0xFF13 && c.usage == 0xFF00,
        poll_fn: cloud_alpha2,
    },
    Model {
        vid: 0x0951,
        pids: &[0x16C4, 0x1723, 0x1749],
        accept: |c| c.usage_page >= 0xFF00 && c.out_len >= 3,
        poll_fn: cloud_flight,
    },
    Model {
        vid: 0x03F0,
        pids: &[0x0E90],
        accept: |c| c.usage_page >= 0xFF00 && c.out_len >= 3,
        poll_fn: cloud_flight,
    },
];

pub fn poll(ctx: &mut PollContext) {
    for m in MODELS {
        for &pid in m.pids {
            if ctx.is_claimed(m.vid, pid) {
                continue;
            }
            for c in ctx.find(m.vid, pid, m.accept) {
                if let Some(s) = (m.poll_fn)(&c) {
                    ctx.add(s, m.vid, pid);
                    break;
                }
            }
        }
    }
}
