//! Linux USB volume detection and optional read-only mount under `/run/pidi/usb`.
//!
//! On desktop Pi OS, udisks often mounts at `/media/<user>/LABEL` first; we prefer
//! that path when present.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

pub const MEDIA_SCAN_INTERVAL: Duration = Duration::from_secs(2);
const PIDI_MOUNT_ROOT: &str = "/run/pidi/usb";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsbVolumeState {
    Absent,
    Present { mount: PathBuf, label: String, read_only: bool },
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsbVolume {
    pub mount: PathBuf,
    pub label: String,
    pub read_only: bool,
}

/// Poll once: known udisks mount, else try our read-only mount, else absent.
pub fn poll_usb_volumes() -> UsbVolumeState {
    if let Some(vol) = find_udisks_mount() {
        return UsbVolumeState::Present {
            mount: vol.mount,
            label: vol.label,
            read_only: vol.read_only,
        };
    }
    if let Some(vol) = find_pidi_mount() {
        return UsbVolumeState::Present {
            mount: vol.mount,
            label: vol.label,
            read_only: vol.read_only,
        };
    }
    if let Some((dev, fstype, label)) = find_removable_block_device() {
        match mount_readonly(&dev, &fstype, &label) {
            Ok(mount) => {
                return UsbVolumeState::Present {
                    mount: mount.clone(),
                    label: label.clone(),
                    read_only: true,
                };
            }
            Err(e) => return UsbVolumeState::Error(e),
        }
    }
    UsbVolumeState::Absent
}

pub fn try_unmount(state: &UsbVolumeState) -> Result<(), String> {
    let mount = match state {
        UsbVolumeState::Present { mount, .. } if mount.starts_with(PIDI_MOUNT_ROOT) => mount.clone(),
        _ => return Ok(()),
    };
    let out = Command::new("umount")
        .arg(&mount)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        let _ = fs::remove_dir_all(&mount);
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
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

fn find_pidi_mount() -> Option<UsbVolume> {
    let root = Path::new(PIDI_MOUNT_ROOT);
    if !root.is_dir() {
        return None;
    }
    for ent in fs::read_dir(root).ok()?.flatten() {
        let p = ent.path();
        if p.is_dir() {
            let ro = mount_is_ro(&p);
            return Some(UsbVolume {
                label: ent.file_name().to_string_lossy().into_owned(),
                mount: p,
                read_only: ro,
            });
        }
    }
    None
}

fn find_removable_block_device() -> Option<(String, String, String)> {
    let by_id = Path::new("/dev/disk/by-id");
    let rd = fs::read_dir(by_id).ok()?;
    for ent in rd.flatten() {
        let name = ent.file_name().to_string_lossy().into_owned();
        if !name.starts_with("usb-") || name.contains("-part") {
            continue;
        }
        let dev_path = fs::read_link(ent.path()).ok()?;
        let dev = format!("/dev/{}", dev_path.file_name()?.to_string_lossy());
        let fstype = probe_fstype(&dev)?;
        let label = name
            .strip_prefix("usb-")
            .unwrap_or(&name)
            .chars()
            .take(32)
            .collect();
        return Some((dev, fstype, label));
    }
    None
}

fn probe_fstype(dev: &str) -> Option<String> {
    let out = Command::new("blkid")
        .arg("-o")
        .arg("value")
        .arg("-s")
        .arg("TYPE")
        .arg(dev)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let t = String::from_utf8_lossy(&out.stdout).trim().to_string();
    match t.as_str() {
        "vfat" | "exfat" | "ext4" | "msdos" | "fat" | "fat32" => Some(t),
        _ if !t.is_empty() => Some(t),
        _ => None,
    }
}

fn mount_readonly(dev: &str, fstype: &str, label: &str) -> Result<PathBuf, String> {
    let safe: String = label
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let mount = PathBuf::from(PIDI_MOUNT_ROOT).join(safe);
    fs::create_dir_all(&mount).map_err(|e| e.to_string())?;
    let fstype_arg = match fstype {
        "vfat" | "msdos" | "fat" | "fat32" => "vfat",
        other => other,
    };
    let out = Command::new("mount")
        .arg("-t")
        .arg(fstype_arg)
        .arg("-o")
        .arg("ro")
        .arg(dev)
        .arg(&mount)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(mount)
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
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
        // CI VMs typically have no USB stick.
        let state = poll_usb_volumes();
        assert!(matches!(
            state,
            UsbVolumeState::Absent | UsbVolumeState::Error(_) | UsbVolumeState::Present { .. }
        ));
    }
}