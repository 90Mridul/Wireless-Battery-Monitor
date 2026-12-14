use std::thread::sleep;
use std::time::Duration;

use crate::drivers::PollContext;
use crate::hid::{hex4, HidDev};
use crate::types::{DeviceKind, DeviceStatus};

fn model_name(vid: u16, pid: u16) -> Option<&'static str> {
    const MODELS: &[(u16, &[u16], &str)] = &[
        (0x373E, &[0x001C, 0x001D, 0x001E], "LAMZU Maya X"),
        (0x373E, &[0x0016], "LAMZU Maya X V2"),
        (0x37B0, &[0x001F], "LAMZU Maya X V2"),
        (0x37B0, &[0x0005, 0x000B, 0x000C], "LAMZU Tachi"),
        (0x37B0, &[0x001C, 0x001E], "LAMZU Tachi Lite"),
        (0x37B0, &[0x0009, 0x000F, 0x0010], "LAMZU Inca"),
        (0x37B0, &[0x0011, 0x0013, 0x0015], "LAMZU Maya"),
        (0x37B0, &[0x0007, 0x000D, 0x000E], "LAMZU Paro"),
        (0x37B0, &[0x0017, 0x0019, 0x001B], "LAMZU Thorn"),
        (
            0x37B0,
            &[0x0021, 0x0003, 0x0023, 0x0030, 0x0032, 0x0040],
            "LAMZU Thorn V2",
        ),
        (0x37B0, &[0x0025, 0x0027], "LAMZU Atlantis OG Champion"),
        (
            0x37B0,
            &[0x0028, 0x002B, 0x002A, 0x003E, 0x003F],
            "LAMZU Atlantis Mini",
        ),
        (0x37B0, &[0x002C, 0x0052], "LAMZU Maya M"),
        (0x37B0, &[0x003A, 0x003B, 0x0044], "LAMZU Maya X"),
        (0x37B0, &[0x003C, 0x0050], "LAMZU Maya"),
        (0x37B0, &[0x0042, 0x0056], "LAMZU Orcus"),
        (0x37B0, &[0x0046, 0x0054], "LAMZU Mini"),
    ];
    for &(v, pids, name) in MODELS {
        if v == vid && pids.contains(&pid) {
            return Some(name);
        }
    }
    None
}

fn is_cable(vid: u16, pid: u16) -> bool {
    if vid == 0x373E {
        return pid == 0x001C;
    }
    matches!(
        pid,
        0x0005
            | 0x0007
            | 0x0009
            | 0x0011
            | 0x0017
            | 0x001C
            | 0x001F
            | 0x0021
            | 0x0025
            | 0x0028
            | 0x002C
            | 0x0030
            | 0x0034
            | 0x0038
            | 0x003A
            | 0x003C
            | 0x003E
            | 0x0040
            | 0x0042
            | 0x0044
            | 0x0046
            | 0x0050
            | 0x0052
            | 0x0056
    )
}

pub fn poll(ctx: &mut PollContext) {
    for vendor in [0x373Eu16, 0x37B0] {
        for (vid, pid) in ctx.products(vendor) {
            for c in ctx.find(vid, pid, |c| c.feat_len == 65) {
                let Some(d) = HidDev::open_feature_only(&c) else {
                    continue;
                };
                let mut req = vec![0u8; 65];
                req[3] = 0x02;
                req[4] = 0x02;
                req[6] = 0x83;
                if !d.set_feature(&req) {
                    continue;
                }
                sleep(Duration::from_millis(100));
                let Some(r) = d.get_feature(0x00) else {
                    continue;
                };
                if r.len() < 10 {
                    continue;
                }
                let (chg, pct) = if r[1] == 0xA1 && r[4] == 0x02 && r[6] == 0x83 {
                    (r[7], r[8])
                } else if r[0] == 0xA1 && r[3] == 0x02 && r[5] == 0x83 {
                    (r[6], r[7])
                } else {
                    continue;
                };
                if pct > 100 {
                    continue;
                }
                let cable = is_cable(vid, pid);
                let s = DeviceStatus {
                    key: format!("lamzu:{}:{}", hex4(vid), hex4(pid)),
                    name: model_name(vid, pid)
                        .unwrap_or("LAMZU wireless mouse")
                        .to_string(),
                    kind: DeviceKind::Mouse,
                    via: if cable {
                        "USB cable".to_string()
                    } else {
                        "2.4 GHz receiver".to_string()
                    },
                    connected: pct > 0 || cable,
                    percent: if pct > 0 { pct as i32 } else { -1 },
                    charging: chg == 1,
                    ..Default::default()
                };
                ctx.add(s, vid, pid);
                break;
            }
        }
    }
}
