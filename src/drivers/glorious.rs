use std::thread::sleep;
use std::time::Duration;

use crate::drivers::PollContext;
use crate::hid::{clamp100, guess_kind, hex4, hid_product, kind_from_collections, HidColl, HidDev};
use crate::types::{DeviceKind, DeviceStatus};

pub fn gwolves_model_name(pid: u16) -> &'static str {
    match pid {
        0x3808 | 0x3817 => "G-Wolves HTM Plus",
        0x6808 | 0x6817 => "G-Wolves HSK Pro 2.0",
        0x5608 | 0x5617 | 0x5618 | 0x5619 => "G-Wolves HTXU",
        0x3608 | 0x3617 | 0x3619 => "G-Wolves Fenrir Pro",
        0x3908 | 0x3917 => "G-Wolves VUK",
        0x7904 | 0x7913 => "G-Wolves HT-S2",
        0x3708 | 0x3717 => "G-Wolves Fenrir Max",
        0x5308 | 0x5317 => "G-Wolves HTS Ultra",
        0x7704 | 0x7713 => "G-Wolves HTR",
        0x3508 | 0x3517 => "G-Wolves Fenrir",
        0x7908 | 0x7917 => "G-Wolves HT-S2 Pro",
        0x5808 | 0x5817 => "G-Wolves HSK Pro",
        0x2708 | 0x2717 | 0x2719 => "G-Wolves HTX Mini",
        0x5408 | 0x5417 | 0x5418 | 0x5419 => "G-Wolves HTS Plus",
        0x5708 | 0x5717 => "G-Wolves HTX",
        0x5908 | 0x5917 => "G-Wolves HSK Plus",
        0x7204 | 0x7203 => "G-Wolves HSK Lite",
        0x7708 | 0x7717 => "G-Wolves HTR Pro",
        0x5804 | 0x5803 => "G-Wolves HSK Pro ACE",
        0x5404 | 0x5403 => "G-Wolves HTS Plus ACE",
        0x5704 | 0x5703 => "G-Wolves HTX ACE",
        0x5904 | 0x5903 => "G-Wolves HSK Plus ACE",
        0x4718 | 0x4719 => "G-Wolves Lycan",
        0x4219 => "G-Wolves WARG",
        0x5219 => "G-Wolves HTS Plus Pro",
        0x3519 => "G-Wolves Fenrir Asym",
        0x2619 => "G-Wolves HTX Mini Asym",
        0x1619 => "G-Wolves Fenrir Max Asym",
        0x2119 => "G-Wolves VUK Mini",
        _ => "G-Wolves wireless mouse",
    }
}

pub fn gwolves_is_cable(pid: u16) -> bool {
    matches!(
        pid,
        0x1619
            | 0x2119
            | 0x2619
            | 0x2708
            | 0x2719
            | 0x3508
            | 0x3519
            | 0x3608
            | 0x3619
            | 0x3708
            | 0x3808
            | 0x3908
            | 0x4219
            | 0x4718
            | 0x4719
            | 0x5219
            | 0x5308
            | 0x5404
            | 0x5408
            | 0x5418
            | 0x5419
            | 0x5608
            | 0x5618
            | 0x5619
            | 0x5704
            | 0x5708
            | 0x5804
            | 0x5808
            | 0x5904
            | 0x5908
            | 0x6808
            | 0x7204
            | 0x7704
            | 0x7708
            | 0x7904
            | 0x7908
    )
}

fn glorious_name(pid: u16) -> Option<&'static str> {
    match pid {
        0x2022 | 0x2011 => Some("Glorious Model O Wireless"),
        0x2023 | 0x2012 => Some("Glorious Model D Wireless"),
        0x2024 | 0x2013 => Some("Glorious Model O- Wireless"),
        0x2025 | 0x2014 => Some("Glorious Model D- Wireless"),
        0x2033 => Some("Glorious Model O 2 Wireless"),
        0x2034 | 0x2036 | 0x201A => Some("Glorious Model D 2 PRO"),
        _ => None,
    }
}

fn sinowealth_kind(all: &[HidColl], vid: u16, pid: u16, name: &str) -> DeviceKind {
    let k = guess_kind(name);
    if k != DeviceKind::Other {
        return k;
    }
    let keyboards = all
        .iter()
        .filter(|c| c.vid == vid && c.pid == pid && c.usage_page == 0x01 && c.usage == 0x06)
        .count();
    if keyboards >= 2 {
        return DeviceKind::Keyboard;
    }
    kind_from_collections(all, vid, pid)
}

fn glorious_cable(pid: u16) -> bool {
    matches!(pid, 0x2011 | 0x2012 | 0x2013 | 0x2014 | 0x201A)
}

fn hitscan_name(pid: u16) -> Option<&'static str> {
    Some(match pid {
        0x0136 => "Hitscan Hyperlight X",
        0x0194 => "Hitscan Hyperlight N",
        _ => "Hitscan Hyperlight",
    })
}

fn hitscan_cable(pid: u16) -> bool {
    pid == 0x0136 || pid == 0x0194
}

struct Vendor {
    vid: u16,
    key_prefix: &'static str,
    reply_delay_ms: u64,
    name: fn(u16) -> Option<&'static str>,
    is_cable: fn(u16) -> bool,
}

fn gwolves_name_opt(pid: u16) -> Option<&'static str> {
    Some(gwolves_model_name(pid))
}

const VENDORS: &[Vendor] = &[
    Vendor {
        vid: 0x258A,
        key_prefix: "glorious:",
        reply_delay_ms: 50,
        name: glorious_name,
        is_cable: glorious_cable,
    },
    Vendor {
        vid: 0x3770,
        key_prefix: "hitscan:",
        reply_delay_ms: 200,
        name: hitscan_name,
        is_cable: hitscan_cable,
    },
    Vendor {
        vid: 0x33E4,
        key_prefix: "gwolves:",
        reply_delay_ms: 100,
        name: gwolves_name_opt,
        is_cable: gwolves_is_cable,
    },
];

pub fn poll(ctx: &mut PollContext) {
    for v in VENDORS {
        for (vid, pid) in ctx.products(v.vid) {
            for c in ctx.find(vid, pid, |c| c.feat_len == 65) {
                let Some(d) = HidDev::open_feature_only(&c) else {
                    continue;
                };
                let mut r = Vec::new();
                let mut ok = false;
                for attempt in 0..2 {
                    let mut w = vec![0u8; 65];
                    w[3] = 0x02;
                    w[4] = 0x02;
                    w[6] = 0x83;
                    if !d.set_feature(&w) {
                        break;
                    }
                    sleep(Duration::from_millis(v.reply_delay_ms));
                    let Some(rep) = d.get_feature(0) else {
                        break;
                    };
                    if rep.len() < 9 || rep[6] != 0x83 || (rep[1] & 0xF0) != 0xA0 {
                        break;
                    }
                    r = rep;
                    ok = true;
                    if r[1] == 0xA0 && attempt == 0 {
                        sleep(Duration::from_millis(400));
                        continue;
                    }
                    break;
                }
                if !ok {
                    continue;
                }
                let mut s = DeviceStatus::default();
                s.key = format!("{}{}", v.key_prefix, hex4(pid));
                if let Some(known) = (v.name)(pid) {
                    s.name = known.to_string();
                    s.kind = DeviceKind::Mouse;
                } else {
                    let prod = hid_product(&c);
                    s.name = if prod.is_empty() {
                        "Wireless device".to_string()
                    } else {
                        prod
                    };
                    s.kind = sinowealth_kind(&ctx.colls, vid, pid, &s.name);
                }
                let cable = (v.is_cable)(pid);
                s.via = if cable {
                    "USB cable".to_string()
                } else {
                    "2.4 GHz receiver".to_string()
                };
                s.charging = cable || r[7] == 0x01;
                if r[1] == 0xA1 && r[8] <= 100 {
                    s.percent = clamp100(if r[8] != 0 { r[8] as i32 } else { 1 });
                } else {
                    s.asleep = true;
                }
                ctx.add(s, vid, pid);
                break;
            }
        }
    }
}
