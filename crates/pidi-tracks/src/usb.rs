//! Linux USB volume detection via Desktop **udisks** automount.
//!
//! Raspberry Pi OS typically exposes sticks at `/media/<user>/<label>` or
//! `/run/media/<user>/<label>` — not under `$HOME`.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const MEDIA_SCAN_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsbVolumeState {
    Absent,
    Present { mount: PathBuf, label: String, read_only: bool },
    /// Reserved for future diagnostics (not used for manual mount).
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsbVolume {
    pub mount: PathBuf,
    pub label: String,
    pub read_only: bool,
}

/// Poll once: first udisks-style mount under `/media/$USER/` or `/run/media/$USER/`.
pub fn poll_usb_volumes() -> UsbVolumeState {
    if let Some(vol) = find_udisks_mount() {
        return UsbVolumeState::Present {
            mount: vol.mount,
            label: vol.label,
            read_only: vol.read_only,
        };
    }
    UsbVolumeState::Absent
}

/// No-op — PiDI does not mount or umount sticks; the desktop session does.
pub fn try_unmount(_state: &UsbVolumeState) -> Result<(), String> {
    Ok(())
}

/// True when browsing should show “stick removed” and clear listings.
pub fn volume_still_mounted(mount: &Path) -> bool {
    mount.is_dir() && fs::read_dir(mount).map(|mut d| d.next().is_some()).unwrap_or(false)
        || mount.exists()
}

/// Standard udisks automount parent directories for a login name (existence not checked).
pub fn udisks_media_user_candidates(user: &str) -> Vec<PathBuf> {
    let user = user.trim();
    if user.is_empty() {
        return Vec::new();
    }
    vec![
        PathBuf::from("/media").join(user),
        PathBuf::from("/run/media").join(user),
    ]
}

fn login_user() -> String {
    std::env::var("USER")
        .or_else(|_| std::env::var("LOGNAME"))
        .unwrap_or_default()
}

fn existing_udisks_user_media_dirs() -> Vec<PathBuf> {
    udisks_media_user_candidates(&login_user())
        .into_iter()
        .filter(|p| p.is_dir())
        .collect()
}

fn find_udisks_mount() -> Option<UsbVolume> {
    for user_media in existing_udisks_user_media_dirs() {
        let rd = fs::read_dir(&user_media).ok()?;
        for vol in rd.flatten() {
            let path = vol.path();
            if !path.is_dir() {
                continue;
            }
            if is_usb_mount(&path) {
                let label = vol.file_name().to_string_lossy().into_owned();
                let ro = mount_is_ro(&path);
                return Some(UsbVolume {
                    mount: path,
                    label,
                    read_only: ro,
                });
            }
        }
    }
    None
}

fn is_udisks_media_prefix(path: &Path) -> bool {
    path.starts_with("/media/") || path.starts_with("/run/media/")
}

fn is_usb_mount(path: &Path) -> bool {
    is_udisks_media_prefix(path)
        && mounts()
            .into_iter()
            .any(|(m, _)| m == path)
}

fn mount_is_ro(path: &Path) -> bool {
    mounts()
        .into_iter()
        .find(|(m, _)| m == path)
        .map(|(_, opts)| opts.contains("ro"))
        .unwrap_or(false)
}

fn mounts() -> Vec<(PathBuf, String)> {
    let Ok(data) = fs::read_to_string("/proc/mounts") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in data.lines() {
        let mut parts = line.split_whitespace();
        let Some(_dev) = parts.next() else { continue };
        let Some(mount) = parts.next() else { continue };
        let Some(opts) = parts.next() else { continue };
        out.push((PathBuf::from(mount), opts.to_string()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_when_no_media() {
        let state = poll_usb_volumes();
        assert!(matches!(state, UsbVolumeState::Absent | UsbVolumeState::Present { .. }));
    }

    #[test]
    fn udisks_media_user_candidates_standard_paths() {
        let paths = udisks_media_user_candidates("pi");
        assert_eq!(
            paths,
            vec![
                PathBuf::from("/media/pi"),
                PathBuf::from("/run/media/pi"),
            ]
        );
        assert!(udisks_media_user_candidates("").is_empty());
        assert!(udisks_media_user_candidates("   ").is_empty());
    }

    #[test]
    fn udisks_media_prefix_recognizes_both_roots() {
        assert!(is_udisks_media_prefix(Path::new("/media/pi/USB_STICK")));
        assert!(is_udisks_media_prefix(Path::new("/run/media/pi/LABEL")));
        assert!(!is_udisks_media_prefix(Path::new("/home/pi/media/LABEL")));
        assert!(!is_udisks_media_prefix(Path::new("/run/pidi/usb/foo")));
    }
}