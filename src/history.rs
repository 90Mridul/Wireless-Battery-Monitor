use std::{fs, io::Write, time::{SystemTime, UNIX_EPOCH}};
use crate::config::app_data_dir;

const DAY: u64 = 86_400;

fn path() -> std::path::PathBuf { app_data_dir().join("history.tsv") }

pub fn record(key: &str, percent: i32) {
    if !(0..=100).contains(&percent) { return; }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let safe_key = key.replace(['\t', '\r', '\n'], "_");
    let p = path();
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(&p) {
        let _ = writeln!(file, "{now}\t{safe_key}\t{percent}");
    }
    if fs::metadata(&p).is_ok_and(|m| m.len() > 8 * 1024 * 1024) {
        let cutoff = now.saturating_sub(30 * DAY);
        let rows: Vec<String> = fs::read_to_string(&p).unwrap_or_default().lines()
            .filter(|line| line.split_once('\t').and_then(|(t, _)| t.parse::<u64>().ok()).is_some_and(|t| t >= cutoff))
            .map(str::to_owned).collect();
        let _ = fs::write(p, rows.join("\n") + "\n");
    }
}

pub fn report(key: &str, name: &str) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let rows = fs::read_to_string(path()).unwrap_or_default();
    let points: Vec<(u64,i32)> = rows.lines().filter_map(|line| {
        let mut p=line.split('\t'); let t=p.next()?.parse().ok()?; let k=p.next()?; let v=p.next()?.parse().ok()?;
        (k==key && (0..=100).contains(&v)).then_some((t,v))
    }).collect();
    let mut out=format!("{name}\n\nBattery history is stored locally. Each range summarizes recorded readings.\n");
    for (label,span) in [("24 hours",DAY),("7 days",7*DAY),("30 days",30*DAY)] {
        let vals:Vec<i32>=points.iter().filter(|(t,_)| *t+span>=now).map(|(_,v)|*v).collect();
        if vals.is_empty(){out.push_str(&format!("\n{label}: no readings yet"));continue}
        let min=*vals.iter().min().unwrap(); let max=*vals.iter().max().unwrap();
        let glyphs=['.','-','=',':','+','*','#','@'];
        let spark:String=vals.iter().step_by((vals.len()/24).max(1)).take(24).map(|v|glyphs[((v*7)/100) as usize]).collect();
        out.push_str(&format!("\n{label}: {min}%–{max}%  {spark}"));
    }
    out
}
