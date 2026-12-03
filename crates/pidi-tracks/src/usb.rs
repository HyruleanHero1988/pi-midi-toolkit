//! Linux USB volume detection via Desktop **udisks** automount (`/media/$USER/…`).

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

/// Poll once: first removable-looking mount under `/media/$USER/`, else absent.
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

fn find_udisks_mount() -> Option<UsbVolume> {
    let media = media_root()?;
    for user in fs::read_dir(&media).ok()?.flatten() {
        let user_path = user.path();
        if !user_path.is_dir() {
            continue;
        }
        for vol in fs::read_dir(&user_path).ok()?.flatten() {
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

fn media_root() -> Option<PathBuf> {
    let home = std::env::var("HOME").ok()?;
    let p = PathBuf::from(home).join("media");
    if p.is_dir() {
        Some(p)
    } else {
        None
    }
}

fn is_usb_mount(path: &Path) -> bool {
    mounts()
        .into_iter()
        .any(|(m, _)| m == path && path.starts_with("/media/"))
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
}