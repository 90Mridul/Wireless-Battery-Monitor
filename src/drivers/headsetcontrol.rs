use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::drivers::{tick_ms, PollContext};
use crate::hid::{clamp100, hex4};
use crate::types::{DeviceKind, DeviceStatus};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone)]
struct HscDevice {
    vid: u16,
    pid: u16,
    status: DeviceStatus,
}

#[derive(Default)]
struct CacheState {
    devices: Vec<HscDevice>,
    updated: u64,
}

static CACHE: OnceLock<Mutex<CacheState>> = OnceLock::new();
static RUNNING: AtomicBool = AtomicBool::new(false);

fn find_exe() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let local = dir.join("headsetcontrol.exe");
            if local.exists() {
                return Some(local);
            }
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("headsetcontrol.exe");
            if candidate.exists() {
                return Some(candidate);
            }
        }
    }
    None
}

// Tiny zero-dependency JSON value parser for headsetcontrol -o json
#[derive(Debug)]
enum JVal {
    Null,
    Bool(#[allow(dead_code)] bool),
    Num(f64),
    Str(String),
    Arr(Vec<JVal>),
    Obj(HashMap<String, JVal>),
}

impl JVal {
    fn get(&self, k: &str) -> Option<&JVal> {
        match self {
            JVal::Obj(m) => m.get(k),
            _ => None,
        }
    }
    fn as_str(&self) -> Option<&str> {
        match self {
            JVal::Str(s) => Some(s),
            _ => None,
        }
    }
    fn as_f64(&self) -> Option<f64> {
        match self {
            JVal::Num(n) => Some(*n),
            _ => None,
        }
    }
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Parser<'a> {
    fn ws(&mut self) {
        while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn parse(&mut self, depth: usize) -> Option<JVal> {
        if depth > 32 {
            return None;
        }
        self.ws();
        let ch = *self.b.get(self.i)?;
        match ch {
            b'{' => {
                self.i += 1;
                self.ws();
                let mut m = HashMap::new();
                if self.b.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Some(JVal::Obj(m));
                }
                loop {
                    self.ws();
                    let k = self.parse_str()?;
                    self.ws();
                    if self.b.get(self.i) != Some(&b':') {
                        return None;
                    }
                    self.i += 1;
                    let v = self.parse(depth + 1)?;
                    m.insert(k, v);
                    self.ws();
                    match self.b.get(self.i) {
                        Some(&b',') => self.i += 1,
                        Some(&b'}') => {
                            self.i += 1;
                            return Some(JVal::Obj(m));
                        }
                        _ => return None,
                    }
                }
            }
            b'[' => {
                self.i += 1;
                self.ws();
                let mut a = Vec::new();
                if self.b.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Some(JVal::Arr(a));
                }
                loop {
                    a.push(self.parse(depth + 1)?);
                    self.ws();
                    match self.b.get(self.i) {
                        Some(&b',') => self.i += 1,
                        Some(&b']') => {
                            self.i += 1;
                            return Some(JVal::Arr(a));
                        }
                        _ => return None,
                    }
                }
            }
            b'"' => Some(JVal::Str(self.parse_str()?)),
            b't' | b'f' | b'n' => {
                let start = self.i;
                while self.i < self.b.len() && self.b[self.i].is_ascii_alphabetic() {
                    self.i += 1;
                }
                match &self.b[start..self.i] {
                    b"true" => Some(JVal::Bool(true)),
                    b"false" => Some(JVal::Bool(false)),
                    b"null" => Some(JVal::Null),
                    _ => None,
                }
            }
            _ => {
                let start = self.i;
                while self.i < self.b.len()
                    && (self.b[self.i].is_ascii_digit()
                        || matches!(self.b[self.i], b'-' | b'+' | b'.' | b'e' | b'E'))
                {
                    self.i += 1;
                }
                let s = std::str::from_utf8(&self.b[start..self.i]).ok()?;
                let n = s.parse::<f64>().ok()?;
                Some(JVal::Num(n))
            }
        }
    }

    fn parse_str(&mut self) -> Option<String> {
        if self.b.get(self.i) != Some(&b'"') {
            return None;
        }
        self.i += 1;
        let mut out = String::new();
        while self.i < self.b.len() && self.b[self.i] != b'"' {
            if self.b[self.i] == b'\\' {
                self.i += 1;
                let c = *self.b.get(self.i)?;
                self.i += 1;
                match c {
                    b'n' => out.push('\n'),
                    b't' => out.push('\t'),
                    b'u' => {
                        self.i = (self.i + 4).min(self.b.len());
                        out.push('?');
                    }
                    _ => out.push(c as char),
                }
            } else {
                out.push(self.b[self.i] as char);
                self.i += 1;
            }
        }
        if self.b.get(self.i) != Some(&b'"') {
            return None;
        }
        self.i += 1;
        Some(out)
    }
}

fn parse_json(text: &str) -> Vec<HscDevice> {
    let mut out = Vec::new();
    let Some(start) = text.find('{') else {
        return out;
    };
    let mut p = Parser {
        b: &text.as_bytes()[start..],
        i: 0,
    };
    let Some(root) = p.parse(0) else {
        return out;
    };
    let Some(JVal::Arr(devices)) = root.get("devices") else {
        return out;
    };
    for d in devices {
        let Some(vid_s) = d.get("id_vendor").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(pid_s) = d.get("id_product").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(bat) = d.get("battery") else {
            continue;
        };
        let vid = u16::from_str_radix(vid_s.trim_start_matches("0x"), 16).unwrap_or(0);
        let pid = u16::from_str_radix(pid_s.trim_start_matches("0x"), 16).unwrap_or(0);
        let st = bat.get("status").and_then(|v| v.as_str()).unwrap_or("");
        let level = bat.get("level").and_then(|v| v.as_f64());
        let name = d
            .get("device")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("Headset")
            .to_string();
        let charging = st == "BATTERY_CHARGING";
        let connected = st == "BATTERY_AVAILABLE" || charging;
        let percent = if connected {
            level
                .filter(|&l| l >= 0.0)
                .map(|l| clamp100(l as i32))
                .unwrap_or(-1)
        } else {
            -1
        };
        out.push(HscDevice {
            vid,
            pid,
            status: DeviceStatus {
                key: format!("hsc:{}:{}", hex4(vid), hex4(pid)),
                name,
                kind: DeviceKind::Headset,
                via: "HeadsetControl".to_string(),
                charging,
                connected,
                percent,
                ..Default::default()
            },
        });
    }
    out
}

fn refresh(exe: &PathBuf) {
    let mut cmd = Command::new(exe);
    cmd.args(["-b", "-o", "json", "--timeout", "1500"])
        .creation_flags(CREATE_NO_WINDOW);
    if std::env::var_os("WB_HSC_TEST_DEVICE").is_some() {
        cmd.arg("--test-device");
    }
    let found = match cmd.output() {
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout);
            parse_json(&text)
        }
        Err(_) => Vec::new(),
    };
    let cache = CACHE.get_or_init(|| Mutex::new(CacheState::default()));
    if let Ok(mut g) = cache.lock() {
        g.devices = found;
        g.updated = tick_ms();
    }
}

pub fn poll(ctx: &mut PollContext) {
    let Some(exe) = find_exe() else {
        return;
    };
    let cache = CACHE.get_or_init(|| Mutex::new(CacheState::default()));
    let updated = cache.lock().map(|g| g.updated).unwrap_or(0);
    let now = tick_ms();
    if updated == 0 {
        refresh(&exe);
    } else if now.saturating_sub(updated) > 50_000
        && RUNNING
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    {
        std::thread::spawn(move || {
            let _ = std::panic::catch_unwind(|| refresh(&exe));
            RUNNING.store(false, Ordering::SeqCst);
        });
    }

    let devices = cache.lock().map(|g| g.devices.clone()).unwrap_or_default();
    for h in devices {
        if !ctx.is_claimed(h.vid, h.pid) {
            ctx.add(h.status, h.vid, h.pid);
        }
    }
}
