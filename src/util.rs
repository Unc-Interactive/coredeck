use chrono::{DateTime, Local, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Tz;
use std::env;
use std::fs;
use std::io::Write;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::str::FromStr;
use std::thread;
use std::time::{Duration, Instant};

#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Smart human-readable capacity formatting for 8 GB laptops, 128 GB Apple M5 / NVIDIA GB10 rigs,
/// and 1–4 TB AI workstations.
pub fn format_gb(gb: f32) -> String {
    if gb >= 1024.0 {
        format!("{:.2} TB", gb / 1024.0)
    } else if gb >= 100.0 {
        format!("{:.0} GB", gb)
    } else {
        format!("{:.1} GB", gb)
    }
}

pub fn format_mem_pair(used_gb: f32, total_gb: f32) -> String {
    if total_gb >= 1024.0 {
        format!("{:.2} / {:.2} TB", used_gb / 1024.0, total_gb / 1024.0)
    } else if total_gb >= 100.0 {
        format!("{:.1} / {:.0} GB", used_gb, total_gb)
    } else {
        format!("{:.1} / {:.1} GB", used_gb, total_gb)
    }
}

pub fn home_dir() -> Option<PathBuf> {
    env::var("HOME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| env::var("USERPROFILE").ok().filter(|s| !s.trim().is_empty()))
        .map(PathBuf::from)
}

pub fn now_formatted(tz_name: &str, include_seconds: bool) -> String {
    let now_utc = Utc::now();
    format_utc_dt(now_utc, tz_name, include_seconds)
}

pub fn format_epoch(epoch: i64, tz_name: &str, include_seconds: bool) -> String {
    if epoch <= 0 {
        return String::new();
    }
    match Utc.timestamp_opt(epoch, 0).single() {
        Some(dt_utc) => format_utc_dt(dt_utc, tz_name, include_seconds),
        None => String::new(),
    }
}

fn format_utc_dt(dt_utc: DateTime<Utc>, tz_name: &str, include_seconds: bool) -> String {
    let trimmed = tz_name.trim();
    if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("local") {
        if let Ok(tz) = Tz::from_str(trimmed) {
            let dt = dt_utc.with_timezone(&tz);
            let zone = dt.format("%Z").to_string();
            return format_parts(
                &dt.format("%b").to_string(),
                &dt.format("%e").to_string(),
                &dt.format("%I").to_string(),
                &dt.format("%M").to_string(),
                &dt.format("%S").to_string(),
                &dt.format("%p").to_string(),
                &zone,
                include_seconds,
            );
        }
    }
    let dt = dt_utc.with_timezone(&Local);
    format_parts(
        &dt.format("%b").to_string(),
        &dt.format("%e").to_string(),
        &dt.format("%I").to_string(),
        &dt.format("%M").to_string(),
        &dt.format("%S").to_string(),
        &dt.format("%p").to_string(),
        "LOCAL",
        include_seconds,
    )
}

#[allow(clippy::too_many_arguments)]
fn format_parts(
    mon: &str,
    day: &str,
    hour_raw: &str,
    min: &str,
    sec: &str,
    ampm: &str,
    zone: &str,
    include_seconds: bool,
) -> String {
    let hour = hour_raw.trim_start_matches('0');
    let hour = if hour.is_empty() { "12" } else { hour };
    let day = day.trim();
    if include_seconds {
        format!("{mon} {day}, {hour}:{min}:{sec} {ampm} {zone}")
    } else {
        format!("{mon} {day}, {hour}:{min} {ampm} {zone}")
    }
}

pub fn parse_to_epoch(raw: &str) -> Option<i64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if s.chars().all(|c| c.is_ascii_digit()) {
        if let Ok(v) = s.parse::<i64>() {
            return Some(v);
        }
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.timestamp());
    }
    let cleaned = s
        .trim_end_matches(|c: char| c.is_ascii_uppercase() || c == ' ')
        .trim();
    for fmt in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %I:%M %p",
        "%Y-%m-%d %I:%M:%S %p",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
    ] {
        if let Ok(naive) = NaiveDateTime::parse_from_str(cleaned, fmt) {
            if let Some(local) = Local.from_local_datetime(&naive).earliest() {
                return Some(local.timestamp());
            }
        }
    }
    None
}

pub fn age_text(epoch: i64, now_epoch: i64) -> String {
    if epoch <= 0 || now_epoch <= 0 {
        return String::new();
    }
    let delta = (now_epoch - epoch).max(0);
    if delta < 60 {
        format!("{delta}s")
    } else if delta < 3600 {
        format!("{}m", delta / 60)
    } else if delta < 86400 {
        format!("{}h", delta / 3600)
    } else {
        format!("{}d", delta / 86400)
    }
}

pub fn hours_since(epoch: i64, now_epoch: i64) -> Option<f64> {
    if epoch <= 0 || now_epoch <= 0 {
        return None;
    }
    Some(((now_epoch - epoch).max(0) as f64) / 3600.0)
}

pub struct CmdResult {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

pub fn run_cmd(
    program: &str,
    args: &[&str],
    cwd: Option<&Path>,
    timeout: Duration,
    stdin_text: Option<&str>,
) -> CmdResult {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if stdin_text.is_some() {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return CmdResult {
                code: 127,
                stdout: String::new(),
                stderr: e.to_string(),
            };
        }
    };

    if let Some(text) = stdin_text {
        if let Some(mut sin) = child.stdin.take() {
            let _ = sin.write_all(text.as_bytes());
        }
    }

    let mut out_pipe = child.stdout.take();
    let mut err_pipe = child.stderr.take();
    let out_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut r) = out_pipe {
            let _ = std::io::Read::read_to_end(r, &mut buf);
        }
        String::from_utf8_lossy(&buf).into_owned()
    });
    let err_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut r) = err_pipe {
            let _ = std::io::Read::read_to_end(r, &mut buf);
        }
        String::from_utf8_lossy(&buf).into_owned()
    });

    let start = Instant::now();
    let code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code().unwrap_or(-1),
            Ok(None) => {
                if start.elapsed() >= timeout {
                    kill_tree(child.id());
                    let _ = child.kill();
                    let _ = child.wait();
                    let stdout = out_handle.join().unwrap_or_default();
                    return CmdResult {
                        code: 124,
                        stdout,
                        stderr: format!("timed out after {:.1}s", timeout.as_secs_f32()),
                    };
                }
                thread::sleep(Duration::from_millis(25));
            }
            Err(e) => {
                let _ = child.kill();
                return CmdResult {
                    code: -1,
                    stdout: String::new(),
                    stderr: e.to_string(),
                };
            }
        }
    };

    CmdResult {
        code,
        stdout: out_handle.join().unwrap_or_default(),
        stderr: err_handle.join().unwrap_or_default(),
    }
}

pub fn kill_tree(pid: u32) {
    if pid == 0 {
        return;
    }
    #[cfg(windows)]
    {
        let mut cmd = Command::new("taskkill");
        cmd.args(["/T", "/F", "/PID", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW);
        let _ = cmd.status();
    }
    #[cfg(not(windows))]
    {
        let pid_s = pid.to_string();
        let _ = Command::new("pkill")
            .args(["-TERM", "-P", &pid_s])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = Command::new("kill")
            .args(["-TERM", &pid_s])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

pub fn read_text_utf8_bom(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    let slice = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        &bytes[3..]
    } else {
        &bytes[..]
    };
    Some(String::from_utf8_lossy(slice).into_owned())
}

pub fn read_json_value(path: &Path) -> Option<serde_json::Value> {
    let txt = read_text_utf8_bom(path)?;
    let trimmed = txt.trim();
    if trimmed.is_empty() {
        return None;
    }
    serde_json::from_str(trimmed).ok()
}

pub fn ensure_json_array(val: serde_json::Value) -> Vec<serde_json::Value> {
    match val {
        serde_json::Value::Null => Vec::new(),
        serde_json::Value::Array(mut arr) => {
            if arr.len() == 1 && arr[0].is_array() {
                if let serde_json::Value::Array(inner) = arr.remove(0) {
                    return inner;
                }
            }
            arr
        }
        other => vec![other],
    }
}

pub fn parse_github_slug(remote_url: &str) -> Option<String> {
    let mut s = remote_url.trim().trim_end_matches('/');
    if s.is_empty() {
        return None;
    }
    if let Some(rest) = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
    {
        let host_path = match rest.find('@') {
            Some(idx) => &rest[idx + 1..],
            None => rest,
        };
        let lower = host_path.to_ascii_lowercase();
        if !lower.starts_with("github.com/") && !lower.starts_with("github.com:") {
            return None;
        }
        s = &host_path["github.com/".len()..];
    } else {
        s = s
            .strip_prefix("ssh://git@github.com/")
            .or_else(|| s.strip_prefix("git@github.com:"))
            .or_else(|| s.strip_prefix("git@github.com/"))?;
    }
    if let Some(stripped) = s.strip_suffix(".git") {
        s = stripped;
    }
    let parts: Vec<&str> = s.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() == 2 {
        Some(format!("{}/{}", parts[0], parts[1]))
    } else {
        None
    }
}

pub fn redact_secrets(input: &str) -> String {
    let prefixes = [
        "sk-ant-",
        "sk-",
        "ghp_",
        "github_pat_",
        "xoxb-",
        "xoxp-",
        "xoxa-",
        "AKIA",
    ];
    let mut out = input.to_string();
    for pref in prefixes {
        while let Some(idx) = out.find(pref) {
            let end = out[idx..]
                .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ')' | ']'))
                .map(|off| idx + off)
                .unwrap_or(out.len());
            if end - idx >= pref.len() + 6 {
                out.replace_range(idx..end, "<redacted>");
            } else {
                break;
            }
        }
    }
    out
}

pub fn open_external(target: &str) {
    if target.is_empty() {
        return;
    }
    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("explorer.exe");
        cmd.arg(target)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW);
        let _ = cmd.spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open")
            .arg(target)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = Command::new("xdg-open")
            .arg(target)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}
