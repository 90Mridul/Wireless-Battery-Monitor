use crate::config::app_data_dir;
use std::{
    fs,
    io::Write,
    time::{SystemTime, UNIX_EPOCH},
};

const DAY: u64 = 86_400;

fn path() -> std::path::PathBuf {
    app_data_dir().join("history.tsv")
}

pub fn record(key: &str, percent: i32) {
    if !(0..=100).contains(&percent) {
        return;
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let safe_key = key.replace(['\t', '\r', '\n'], "_");
    let p = path();
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(&p) {
        let _ = writeln!(file, "{now}\t{safe_key}\t{percent}");
    }
    if fs::metadata(&p).is_ok_and(|m| m.len() > 8 * 1024 * 1024) {
        let cutoff = now.saturating_sub(30 * DAY);
        let rows: Vec<String> = fs::read_to_string(&p)
            .unwrap_or_default()
            .lines()
            .filter(|line| {
                line.split_once('\t')
                    .and_then(|(t, _)| t.parse::<u64>().ok())
                    .is_some_and(|t| t >= cutoff)
            })
            .map(str::to_owned)
            .collect();
        let _ = fs::write(p, rows.join("\n") + "\n");
    }
}

pub fn points(key: &str, span: u64) -> Vec<(u64, i32)> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let cutoff = now.saturating_sub(span);
    let mut points: Vec<_> = fs::read_to_string(path())
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let mut fields = line.split('\t');
            let time = fields.next()?.parse::<u64>().ok()?;
            let device = fields.next()?;
            let percent = fields.next()?.parse::<i32>().ok()?;
            (device == key && time >= cutoff && time <= now && (0..=100).contains(&percent))
                .then_some((time, percent))
        })
        .collect();
    points.sort_unstable_by_key(|(time, _)| *time);
    points
}
