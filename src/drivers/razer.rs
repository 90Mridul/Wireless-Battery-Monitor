use std::thread::sleep;
use std::time::Duration;

use crate::drivers::PollContext;
use crate::hid::{clamp100, guess_kind, hex4, hid_product, kind_from_collections, HidColl, HidDev};
use crate::types::{DeviceKind, DeviceStatus};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Rz {
    Ok,
    Offline,
    Unsupported,
    NoReply,
}

fn command(d: &HidDev, tid: u8, cls: u8, id: u8, size: u8) -> (Rz, Vec<u8>) {
    let mut rep = vec![0u8; 91];
    {
        let r = &mut rep[1..];
        r[1] = tid;
        r[5] = size;
        r[6] = cls;
        r[7] = id;
        let crc = r[2..88].iter().fold(0u8, |a, &x| a ^ x);
        r[88] = crc;
    }
    if !d.set_feature(&rep) {
        return (Rz::NoReply, Vec::new());
    }
    for attempt in 0..8 {
        sleep(Duration::from_millis(if attempt == 0 { 15 } else { 40 }));
        let Some(resp) = d.get_feature(0) else {
            return (Rz::NoReply, Vec::new());
        };
        if resp.len() < 91 {
            return (Rz::NoReply, Vec::new());
        }
        let a = &resp[1..];
        if a[0] == 0x01 {
            continue;
        }
        if a[6] != cls || a[7] != id {
            return (Rz::NoReply, Vec::new());
        }
        return match a[0] {
            0x02 => (Rz::Ok, a[8..88].to_vec()),
            0x04 => (Rz::Offline, Vec::new()),
            0x05 | 0x03 => (Rz::Unsupported, Vec::new()),
            _ => (Rz::NoReply, Vec::new()),
        };
    }
    (Rz::NoReply, Vec::new())
}

fn clean_name(mut n: String) -> String {
    for suffix in [
        " Dongle",
        " (Wired)",
        " (Wireless)",
        " Wireless Receiver",
        " Receiver",
        " HyperSpeed Dongle",
    ] {
        if n.len() > suffix.len() && n.ends_with(suffix) {
            n.truncate(n.len() - suffix.len());
        }
    }
    if n.is_empty() {
        "Razer device".to_string()
    } else {
        n
    }
}

const KEYBOARD_PIDS: &[u16] = &[
    0x010D, 0x010E, 0x010F, 0x0111, 0x0113, 0x0118, 0x011A, 0x011B, 0x011C, 0x0201, 0x0202, 0x0203,
    0x0204, 0x0205, 0x0207, 0x0208, 0x0209, 0x020F, 0x0210, 0x0211, 0x0214, 0x0216, 0x0217, 0x021A,
    0x021E, 0x021F, 0x0220, 0x0221, 0x0224, 0x0225, 0x0226, 0x0227, 0x0228, 0x022A, 0x022B, 0x022C,
    0x022D, 0x022F, 0x0232, 0x0233, 0x0234, 0x0235, 0x0237, 0x0239, 0x023A, 0x023B, 0x023F, 0x0240,
    0x0241, 0x0243, 0x0244, 0x0245, 0x0246, 0x024A, 0x024B, 0x024C, 0x024D, 0x024E, 0x0252, 0x0253,
    0x0255, 0x0256, 0x0257, 0x0258, 0x0259, 0x025A, 0x025C, 0x025D, 0x025E, 0x0266, 0x0268, 0x0269,
    0x026A, 0x026B, 0x026C, 0x026D, 0x026E, 0x026F, 0x0270, 0x0271, 0x0276, 0x0279, 0x027A, 0x0282,
    0x0287, 0x028A, 0x028B, 0x028C, 0x028D, 0x028F, 0x0290, 0x0292, 0x0293, 0x0294, 0x0295, 0x0296,
    0x0298, 0x029D, 0x029E, 0x029F, 0x02A0, 0x02A1, 0x02A2, 0x02A3, 0x02A5, 0x02A6, 0x02A7, 0x02B0,
    0x02B6, 0x02B8, 0x02B9, 0x02BA, 0x02C5, 0x02C6, 0x02C7, 0x02CD, 0x02CF, 0x02D2, 0x02D4, 0x02D5,
    0x02D7, 0x02E0, 0x02E1, 0x02EA, 0x0A24,
];

const MOUSE_PIDS: &[u16] = &[
    0x0013, 0x0015, 0x0016, 0x001F, 0x0020, 0x0024, 0x0025, 0x0029, 0x002E, 0x002F, 0x0032, 0x0034,
    0x0036, 0x0037, 0x0038, 0x0039, 0x003E, 0x003F, 0x0040, 0x0041, 0x0042, 0x0043, 0x0044, 0x0045,
    0x0046, 0x0048, 0x004C, 0x004F, 0x0050, 0x0053, 0x0054, 0x0059, 0x005A, 0x005B, 0x005C, 0x005E,
    0x005F, 0x0060, 0x0062, 0x0064, 0x0065, 0x0067, 0x006A, 0x006B, 0x006C, 0x006E, 0x006F, 0x0070,
    0x0071, 0x0072, 0x0073, 0x0077, 0x0078, 0x007A, 0x007B, 0x007C, 0x007D, 0x0080, 0x0083, 0x0084,
    0x0085, 0x0086, 0x0088, 0x008A, 0x008C, 0x008D, 0x008F, 0x0090, 0x0091, 0x0094, 0x0095, 0x0096,
    0x0098, 0x0099, 0x009A, 0x009C, 0x009E, 0x009F, 0x00A1, 0x00A3, 0x00A5, 0x00A6, 0x00A7, 0x00A8,
    0x00AA, 0x00AB, 0x00AF, 0x00B0, 0x00B2, 0x00B3, 0x00B4, 0x00B6, 0x00B7, 0x00B8, 0x00B9, 0x00BE,
    0x00BF, 0x00C0, 0x00C1, 0x00C2, 0x00C3, 0x00C4, 0x00C5, 0x00C7, 0x00C8, 0x00CB, 0x00CC, 0x00CD,
    0x00D0, 0x00D1, 0x00D3, 0x00D4, 0x00D6, 0x00D7, 0x00DA, 0x00DB, 0x00DE, 0x00DF, 0x00E0, 0x00E5,
    0x00E6,
];

fn kind(colls: &[HidColl], vid: u16, pid: u16) -> DeviceKind {
    if vid == 0x1532 {
        if KEYBOARD_PIDS.contains(&pid) {
            return DeviceKind::Keyboard;
        }
        if MOUSE_PIDS.contains(&pid) {
            return DeviceKind::Mouse;
        }
    }
    kind_from_collections(colls, vid, pid)
}

pub fn poll(ctx: &mut PollContext) {
    let mut seen_names: Vec<String> = Vec::new();
    for (vid, pid) in ctx.products(0x1532) {
        for c in ctx.find(vid, pid, |c| c.feat_len == 91) {
            let Some(d) = HidDev::open_feature_only(&c) else {
                continue;
            };
            let mut res = Rz::NoReply;
            let mut tid = 0u8;
            let mut args = Vec::new();
            let mut saw_offline = false;
            for t in [0x1Fu8, 0x3F, 0xFF, 0x08, 0x9F] {
                let (r, a) = command(&d, t, 0x07, 0x80, 0x02);
                if r == Rz::Ok {
                    res = r;
                    tid = t;
                    args = a;
                    break;
                }
                saw_offline |= r == Rz::Offline;
            }
            if res != Rz::Ok && saw_offline {
                res = Rz::Offline;
            }
            if res != Rz::Ok && res != Rz::Offline {
                continue;
            }
            let name = clean_name(hid_product(&c));
            let mut k = kind(&ctx.colls, vid, pid);
            if k == DeviceKind::Other {
                k = guess_kind(&name);
            }
            let mut s = DeviceStatus {
                key: format!("razer:{}", hex4(pid)),
                name,
                kind: k,
                via: "Razer receiver".to_string(),
                ..Default::default()
            };
            if res == Rz::Offline {
                s.connected = false;
            } else {
                s.percent = clamp100((args.get(1).copied().unwrap_or(0) as i32 * 100 + 127) / 255);
                let (cr, ch) = command(&d, tid, 0x07, 0x84, 0x02);
                if cr == Rz::Ok {
                    s.charging = ch.get(1).copied().unwrap_or(0) == 1;
                }
            }
            if seen_names.iter().any(|n| n == &s.name) {
                ctx.claim(vid, pid);
                for o in &mut ctx.out {
                    if o.name == s.name && s.charging {
                        o.charging = true;
                    }
                }
            } else {
                seen_names.push(s.name.clone());
                ctx.add(s, vid, pid);
            }
            break;
        }
    }
}
