use std::thread::sleep;
use std::time::Duration;

use crate::drivers::PollContext;
use crate::hid::{hex4, hid_product, HidDev};
use crate::types::{DeviceKind, DeviceStatus};

const RECEIVERS: &[u32] = &[
    0x0DB0197E, 0x0DB08E9A, 0x145F0376, 0x145F038D, 0x14A5C045, 0x25AA2008, 0x25AA4008, 0x25AA4018,
    0x31514011, 0x31514014, 0x31514017, 0x31514021, 0x31514027, 0x3151402D, 0x31514038, 0x31515006,
    0x31515007, 0x31515008, 0x31515020, 0x31515026, 0x3151502B, 0x31515031, 0x31515037, 0x31515038,
    0x3151503D, 0x3151503F, 0x31515040, 0x31515042, 0x31515045, 0x3151504B, 0x3151504E, 0x31515050,
    0x31515052, 0x31515055, 0x3151505A, 0x342DE3E0, 0x342DE3E1, 0x342DE3E2, 0x342DE3E6, 0x342DE3E7,
    0x342DE3E8, 0x342DE3F5, 0x342DE3F6, 0x342DE3F7, 0x342DE3FB, 0x342DE3FC, 0x342DE3FD, 0x347AA302,
    0x347AA305, 0x374AA205, 0x374AA217, 0x374AA220, 0x374AA223, 0x374AA226, 0x374AA229, 0x374AA234,
    0x374AA237, 0x374AA251, 0x374AA263, 0x374AA268, 0x374AA311, 0x374AA314, 0x374AA319, 0x374AA322,
    0x374AA329, 0x374AA355, 0x379A1804, 0x379A1807, 0x38A90002, 0x38EE0000, 0x38EE0002, 0x38EE0039,
    0x391D1A04, 0x391D1A08, 0x391D1A0E, 0x391D1A13, 0x391D1A25, 0x391D1A2B, 0x391D1A34, 0x391D2017,
    0x391D2A05,
];

fn is_receiver(vid: u16, pid: u16) -> bool {
    let key = ((vid as u32) << 16) | (pid as u32);
    RECEIVERS.contains(&key)
}

fn query_status(d: &HidDev) -> Option<Vec<u8>> {
    for attempt in 0..3 {
        if attempt > 0 {
            sleep(Duration::from_millis(100));
        }
        let mut cmd = vec![0u8; d.coll().feat_len as usize];
        if cmd.len() < 2 {
            return None;
        }
        cmd[1] = 0xF7;
        if !d.set_feature(&cmd) {
            return None;
        }
        sleep(Duration::from_millis(20));
        if let Some(reply) = d.get_feature(0) {
            if reply.len() >= 7 && (reply[2] | reply[3] | reply[4] | reply[5] | reply[6]) != 0 {
                return Some(reply);
            }
        }
    }
    None
}

pub fn poll(ctx: &mut PollContext) {
    let mut products = Vec::new();
    for c in &ctx.colls {
        if is_receiver(c.vid, c.pid)
            && !ctx.is_claimed(c.vid, c.pid)
            && !products.contains(&(c.vid, c.pid))
        {
            products.push((c.vid, c.pid));
        }
    }

    for (vid, pid) in products {
        for c in ctx.find(vid, pid, |c| {
            c.iface == 2 && c.usage_page == 0xFFFF && c.usage == 0x0002 && c.feat_len >= 7
        }) {
            let Some(d) = HidDev::open_feature_only(&c) else {
                continue;
            };
            let Some(r) = query_status(&d) else {
                continue;
            };
            let product = hid_product(&c);
            let generic =
                product.is_empty() || product.contains("Receiver") || product.contains("2.4G");
            for slot in 0..2 {
                let keyboard = slot == 0;
                if r[if keyboard { 4 } else { 5 }] != 0 {
                    continue;
                }
                let level = r[if keyboard { 2 } else { 3 }];
                let name = if vid == 0x3151 && pid == 0x402D && !keyboard {
                    "Attack Shark R3".to_string()
                } else if generic {
                    if keyboard {
                        "Wireless keyboard".to_string()
                    } else {
                        "Wireless mouse".to_string()
                    }
                } else {
                    product.clone()
                };
                ctx.out.push(DeviceStatus {
                    key: format!(
                        "rongyuan:{}:{}:{}",
                        hex4(vid),
                        hex4(pid),
                        if keyboard { "kb" } else { "ms" }
                    ),
                    name,
                    kind: if keyboard {
                        DeviceKind::Keyboard
                    } else {
                        DeviceKind::Mouse
                    },
                    via: "2.4 GHz receiver".to_string(),
                    percent: if (1..=100).contains(&level) {
                        level as i32
                    } else {
                        -1
                    },
                    ..Default::default()
                });
            }
            ctx.claim(vid, pid);
            break;
        }
    }
}
