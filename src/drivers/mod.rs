use std::collections::HashSet;

use crate::hid::{enum_hid, hid_product, HidColl};
use crate::types::DeviceStatus;

pub mod atk_serial;
pub mod aula;
pub mod bluetooth;
pub mod coolermaster;
pub mod corsair;
pub mod gamesir;
pub mod generic;
pub mod glorious;
pub mod headsetcontrol;
pub mod hyperx;
pub mod keychron;
pub mod kysona;
pub mod lamzu;
pub mod logitech;
pub mod misc_mice;
pub mod playstation;
pub mod rapoo;
pub mod razer;
pub mod razer_headset;
pub mod rog;
pub mod rongyuan;
pub mod sony_inzone;
pub mod steelseries;
pub mod xinput;
pub mod zowie;

pub struct PollContext {
    pub colls: Vec<HidColl>,
    pub claimed: HashSet<(u16, u16)>,
    pub out: Vec<DeviceStatus>,
}

impl PollContext {
    pub fn new(colls: Vec<HidColl>) -> Self {
        Self {
            colls,
            claimed: HashSet::new(),
            out: Vec::new(),
        }
    }

    pub fn is_claimed(&self, vid: u16, pid: u16) -> bool {
        self.claimed.contains(&(vid, pid))
    }

    pub fn claim(&mut self, vid: u16, pid: u16) {
        self.claimed.insert((vid, pid));
    }

    pub fn add(&mut self, s: DeviceStatus, vid: u16, pid: u16) {
        self.out.push(s);
        self.claim(vid, pid);
    }

    pub fn products(&self, vid: u16) -> Vec<(u16, u16)> {
        let mut seen = HashSet::new();
        let mut res = Vec::new();
        for c in &self.colls {
            if c.vid == vid && !self.is_claimed(c.vid, c.pid) && seen.insert((c.vid, c.pid)) {
                res.push((c.vid, c.pid));
            }
        }
        res
    }

    pub fn find<F>(&self, vid: u16, pid: u16, mut pred: F) -> Vec<HidColl>
    where
        F: FnMut(&HidColl) -> bool,
    {
        self.colls
            .iter()
            .filter(|c| c.vid == vid && c.pid == pid && pred(c))
            .cloned()
            .collect()
    }
}

pub fn tick_ms() -> u64 {
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() }
}

pub fn poll_all_devices() -> Vec<DeviceStatus> {
    let mut ctx = PollContext::new(enum_hid());
    glorious::poll(&mut ctx);
    aula::poll(&mut ctx);
    atk_serial::poll(&mut ctx);
    kysona::poll(&mut ctx);
    keychron::poll(&mut ctx);
    lamzu::poll(&mut ctx);
    rongyuan::poll(&mut ctx);
    sony_inzone::poll(&mut ctx);
    rog::poll(&mut ctx);
    zowie::poll(&mut ctx);
    rapoo::poll(&mut ctx);
    misc_mice::poll(&mut ctx);
    razer_headset::poll(&mut ctx);
    hyperx::poll(&mut ctx);
    logitech::poll(&mut ctx);
    razer::poll(&mut ctx);
    steelseries::poll(&mut ctx);
    corsair::poll(&mut ctx);
    coolermaster::poll(&mut ctx);
    playstation::poll(&mut ctx);
    gamesir::poll(&mut ctx);
    headsetcontrol::poll(&mut ctx);
    generic::poll(&mut ctx);
    bluetooth::poll(&mut ctx);
    xinput::poll(&mut ctx);
    ctx.out
}

pub fn dump_hid_collections() -> String {
    let mut out = String::from("VID:PID    IF  UsagePg:Usage  In  Out Feat  Product\n");
    for c in enum_hid() {
        out.push_str(&format!(
            "{:04X}:{:04X}  {:2}  {:04X}:{:04X}    {:3} {:3} {:3}   {}\n",
            c.vid,
            c.pid,
            c.iface,
            c.usage_page,
            c.usage,
            c.in_len,
            c.out_len,
            c.feat_len,
            hid_product(&c)
        ));
    }
    out
}
