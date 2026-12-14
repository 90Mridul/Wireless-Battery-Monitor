use crate::drivers::{tick_ms, PollContext};
use crate::hid::{hex4, hid_product, HidDev};
use crate::types::{DeviceKind, DeviceStatus};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Connection {
    Unknown,
    Receiver,
    Bluetooth,
    Cable,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Profile {
    Nordic54L,
    LegacyVT3Pro,
}

struct Battery {
    percent: i32,
    charging: bool,
    connection: Connection,
    mouse_pid: u16,
}

fn decode_battery(data: &[u8], profile: Profile) -> Option<Battery> {
    if data.is_empty() {
        return None;
    }
    let mut res = Battery {
        percent: -1,
        charging: false,
        connection: Connection::Unknown,
        mouse_pid: 0,
    };
    let (state, percent);
    if profile == Profile::Nordic54L && data[0] == 0x07 {
        if data.len() < 9 || (data[1] & 0x0F) > 2 {
            return None;
        }
        res.connection = match data[1] & 0x0F {
            0 => Connection::Receiver,
            1 => Connection::Bluetooth,
            2 => Connection::Cable,
            _ => Connection::Unknown,
        };
        state = data[7];
        percent = data[8];
        if data.len() >= 15 {
            res.mouse_pid = (data[13] as u16) | ((data[14] as u16) << 8);
        }
    } else if profile == Profile::LegacyVT3Pro && data[0] == 0xBB {
        if data.len() < 7 || data[1] != 0xB0 {
            return None;
        }
        state = data[5];
        percent = data[6];
    } else {
        return None;
    }

    if state != 1 && state != 2 {
        return None;
    }
    if percent > 100 && !(profile == Profile::LegacyVT3Pro && state == 2 && percent == 0x7F) {
        return None;
    }
    res.charging = state == 2;
    if percent <= 100 {
        res.percent = percent as i32;
    }
    Some(res)
}

struct Model {
    cable: u16,
    receiver: u16,
    name: &'static str,
}

const MODELS: &[Model] = &[
    Model {
        cable: 0x4610,
        receiver: 0x1410,
        name: "Rapoo VT0",
    },
    Model {
        cable: 0x4620,
        receiver: 0x1420,
        name: "Rapoo VT0 Max",
    },
    Model {
        cable: 0x4615,
        receiver: 0x1415,
        name: "Rapoo VT1",
    },
    Model {
        cable: 0x4644,
        receiver: 0x1444,
        name: "Rapoo VT1 Max",
    },
    Model {
        cable: 0x4622,
        receiver: 0x1422,
        name: "Rapoo VT2",
    },
    Model {
        cable: 0x4623,
        receiver: 0x1423,
        name: "Rapoo VT2 Max",
    },
    Model {
        cable: 0x4612,
        receiver: 0x1412,
        name: "Rapoo VT3",
    },
    Model {
        cable: 0x4617,
        receiver: 0x1417,
        name: "Rapoo VT3 Max (Gen 2)",
    },
    Model {
        cable: 0x4B06,
        receiver: 0x1B06,
        name: "Rapoo VT3 Max V2",
    },
    Model {
        cable: 0x4611,
        receiver: 0x1411,
        name: "Rapoo VT3S",
    },
    Model {
        cable: 0x4621,
        receiver: 0x1421,
        name: "Rapoo VT3S Max",
    },
    Model {
        cable: 0x4613,
        receiver: 0x1413,
        name: "Rapoo VT7",
    },
    Model {
        cable: 0x4616,
        receiver: 0x1416,
        name: "Rapoo VT7 Max",
    },
    Model {
        cable: 0x4614,
        receiver: 0x1414,
        name: "Rapoo VT9",
    },
    Model {
        cable: 0x4618,
        receiver: 0x1418,
        name: "Rapoo VT9 Max",
    },
    Model {
        cable: 0x4415,
        receiver: 0x1215,
        name: "Rapoo VT3 Pro",
    },
];

fn find_model(pid: u16) -> Option<&'static Model> {
    MODELS.iter().find(|m| pid == m.cable || pid == m.receiver)
}

fn is_legacy_vt3_pro(pid: u16) -> bool {
    pid == 0x1215 || pid == 0x4415
}

fn read_battery(d: &HidDev, profile: Profile) -> Option<Battery> {
    let end = tick_ms() + 4000;
    loop {
        let now = tick_ms();
        if now >= end {
            return None;
        }
        let left = (end - now) as u32;
        let r = d.read(left)?;
        if let Some(b) = decode_battery(&r, profile) {
            return Some(b);
        }
    }
}

pub fn poll(ctx: &mut PollContext) {
    for (vid, pid) in ctx.products(0x24AE) {
        for c in ctx.find(vid, pid, |c| {
            c.usage_page == 0xFF00
                && c.usage == 0x0002
                && (c.in_len == 19 || (c.in_len == 7 && is_legacy_vt3_pro(pid)))
        }) {
            let Some(d) = HidDev::open(&c) else {
                continue;
            };
            let profile = if c.in_len == 7 {
                Profile::LegacyVT3Pro
            } else {
                Profile::Nordic54L
            };
            let Some(battery) = read_battery(&d, profile) else {
                continue;
            };
            let model = find_model(if battery.mouse_pid != 0 {
                battery.mouse_pid
            } else {
                pid
            });
            let identity = if let Some(m) = model {
                m.cable
            } else if battery.mouse_pid != 0 {
                battery.mouse_pid
            } else {
                pid
            };
            let mut name = if let Some(m) = model {
                m.name.to_string()
            } else {
                hid_product(&c)
            };
            if name.is_empty() || name == "Rapoo Gaming Device" {
                name = "Rapoo wireless mouse".to_string();
            }
            let via = if battery.connection == Connection::Cable
                || (battery.connection == Connection::Unknown
                    && model.map_or(false, |m| pid == m.cable))
            {
                "USB cable"
            } else if battery.connection == Connection::Bluetooth {
                "Bluetooth"
            } else {
                "2.4 GHz receiver"
            };
            let s = DeviceStatus {
                key: format!("rapoo:{}", hex4(identity)),
                name,
                kind: DeviceKind::Mouse,
                via: via.to_string(),
                percent: battery.percent,
                charging: battery.charging,
                grace_sec: 1800,
                ..Default::default()
            };
            if let Some(existing) = ctx.out.iter_mut().find(|o| o.key == s.key) {
                if s.via == "USB cable" {
                    let prev_pct = existing.percent;
                    *existing = s;
                    if existing.percent < 0 {
                        existing.percent = prev_pct;
                    }
                } else if existing.percent < 0 && s.percent >= 0 {
                    existing.percent = s.percent;
                }
                ctx.claim(vid, pid);
            } else {
                ctx.add(s, vid, pid);
            }
            break;
        }
    }
}
