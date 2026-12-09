//! Cheap local probe log for audio-choke diagnosis.
//!
//! One line every couple of seconds while SET→PROBE is on. No network, no
//! extra threads, no allocations on the audio path.
//!
//! # How to tell dropout modes apart
//!
//! Each line ends with `mode=…`. Read that first, then the counters:
//!
//! | `mode`     | Meaning | What climbs |
//! |------------|---------|-------------|
//! | `ok`       | Healthy sample | — |
//! | `link`     | UI↔engine socket down | `recon=` (IPC reconnects) |
//! | `reopen`   | Output PCM supervisor tore down the stream (stall / POLLERR) | `sreopen=` |
//! | `cpu`      | Callback missed its period (overload / deadline) | `xrun=` and/or `cb=…/…us` over period |
//! | `power`    | Pi under-voltage / throttle *now* | `thr=0x…` bits 0 or 2 |
//!
//! **CPU vs reconnect:** `recon=` is only the kiosk↔`jambox-engine` socket.
//! Periodic silence with `link=up` and rising `sreopen=` is an ALSA reopen
//! storm, not IPC. Rising `xrun=` with flat `sreopen=` / `recon=` is callback
//! overload. Both can coexist after a bad reopen (CPU spike during device scan).

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::paths;
use crate::throttle::{THROTTLED_NOW, UV_NOW};

/// Seconds between file samples while probe is enabled.
pub const INTERVAL_SEC: f32 = 2.0;

/// Rotate (truncate) when the log grows past this size.
const MAX_BYTES: u64 = 256 * 1024;

/// Assumed rate for period estimates when classifying `mode=cpu`.
const ASSUMED_RATE_HZ: u64 = 48_000;

pub fn log_path() -> PathBuf {
    if let Ok(p) = std::env::var("PIDI_PROBE_LOG") {
        let p = p.trim();
        if !p.is_empty() {
            return PathBuf::from(p);
        }
    }
    paths::data_root().join("probe.log")
}

/// First field of `/proc/loadavg` when present (Pi). Host tests get `None`.
pub fn load_avg() -> Option<f32> {
    let raw = fs::read_to_string("/proc/loadavg").ok()?;
    raw.split_whitespace().next()?.parse().ok()
}

/// Classify one probe sample so SET→PROBE lines name the failure mode.
pub fn classify_mode(
    connected: bool,
    throttle_flags: u32,
    stream_reopen_delta: u64,
    xrun_delta: u64,
    callback_frames: u32,
    callback_micros: u32,
) -> &'static str {
    if !connected {
        return "link";
    }
    if throttle_flags & (UV_NOW | THROTTLED_NOW) != 0 {
        return "power";
    }
    if stream_reopen_delta > 0 {
        return "reopen";
    }
    if callback_frames > 0 {
        let period_us =
            (u64::from(callback_frames).saturating_mul(1_000_000)) / ASSUMED_RATE_HZ.max(1);
        if period_us > 0 && u64::from(callback_micros) > period_us {
            return "cpu";
        }
    }
    if xrun_delta > 0 {
        return "cpu";
    }
    "ok"
}

pub fn format_line(
    connected: bool,
    reconnects: u64,
    stream_reopens: u64,
    callback_frames: u32,
    callback_micros: u32,
    callback_peak_micros: u32,
    xruns: u64,
    command_drops: u64,
    emergency_releases: u64,
    active_voices: u16,
    active_drums: u16,
    playing_clips: u16,
    peak: f32,
    mode: &str,
    throttle: &str,
) -> String {
    let load = load_avg()
        .map(|v| format!("{v:.2}"))
        .unwrap_or_else(|| "-".into());
    format!(
        "{} load={load} link={} recon={reconnects} sreopen={stream_reopens} cb={callback_frames}/{callback_micros}us peakus={callback_peak_micros} xrun={xruns} drop={command_drops} rel={emergency_releases} vo={active_voices} drm={active_drums} clip={playing_clips} pk={peak:.3} mode={mode} {throttle}",
        unix_stamp(),
        if connected { "up" } else { "down" },
    )
}

/// Append one line. Rotates by truncating if the file is already large.
pub fn append(line: &str) -> bool {
    let path = log_path();
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    let too_big = fs::metadata(&path)
        .map(|m| m.len() >= MAX_BYTES)
        .unwrap_or(false);
    let mut opts = OpenOptions::new();
    opts.create(true).write(true);
    if too_big {
        opts.truncate(true);
    } else {
        opts.append(true);
    }
    let Ok(mut file) = opts.open(&path) else {
        return false;
    };
    if too_big {
        let _ = writeln!(file, "{} rotated (was >{MAX_BYTES} bytes)", unix_stamp());
    }
    writeln!(file, "{line}").is_ok()
}

fn unix_stamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
pub(crate) static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;
    use crate::throttle::{THROTTLED_NOW, UV_NOW};

    #[test]
    fn format_line_includes_mode_sreopen_and_xrun() {
        let line = format_line(
            true, 2, 5, 512, 180, 210, 3, 1, 0, 4, 1, 2, 0.25, "cpu", "thr=0x0",
        );
        assert!(line.contains("link=up"));
        assert!(line.contains("recon=2"));
        assert!(line.contains("sreopen=5"));
        assert!(line.contains("xrun=3"));
        assert!(line.contains("drop=1"));
        assert!(line.contains("cb=512/180us"));
        assert!(line.contains("mode=cpu"));
        assert!(line.contains("thr=0x0"));
    }

    #[test]
    fn classify_prefers_link_then_power_then_reopen_then_cpu() {
        assert_eq!(
            classify_mode(false, 0, 0, 0, 512, 100),
            "link"
        );
        assert_eq!(
            classify_mode(true, UV_NOW, 1, 1, 512, 20_000),
            "power"
        );
        assert_eq!(
            classify_mode(true, 0, 1, 0, 512, 100),
            "reopen"
        );
        assert_eq!(
            classify_mode(true, 0, 0, 0, 512, 20_000),
            "cpu"
        );
        assert_eq!(
            classify_mode(true, 0, 0, 2, 512, 100),
            "cpu"
        );
        assert_eq!(
            classify_mode(true, THROTTLED_NOW, 0, 0, 512, 100),
            "power"
        );
        assert_eq!(classify_mode(true, 0, 0, 0, 512, 100), "ok");
    }

    #[test]
    fn append_writes_and_survives_missing_parent() {
        let _g = crate::probe::ENV_LOCK.lock().unwrap();
        let dir = std::env::temp_dir().join(format!(
            "pidi-probe-{}-{}",
            std::process::id(),
            unix_stamp()
        ));
        let path = dir.join("nested").join("probe.log");
        std::env::set_var("PIDI_PROBE_LOG", &path);
        assert!(append("hello probe"));
        let body = fs::read_to_string(&path).unwrap();
        assert!(body.contains("hello probe"));
        let _ = fs::remove_dir_all(&dir);
        std::env::remove_var("PIDI_PROBE_LOG");
    }
}
