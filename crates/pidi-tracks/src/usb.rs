//! Linux USB sticks on headless Pi kiosks: detect block devices and mount via udisks2.
//!
//! Desktop sessions auto-mount under `/media/<user>/…`; without a file manager,
//! PiDI must call `udisksctl mount` (D-Bus) itself after seeing a removable device.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::scan::list_audio_files;

pub const MEDIA_SCAN_INTERVAL: Duration = Duration::from_secs(2);
const MOUNT_RETRY_INTERVAL: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsbVolumeState {
    /// No removable USB mass-storage block device in sysfs.
    NoRemovableDevice,
    /// Stick/partition seen but udisks2 refused or failed to mount.
    MountFailed { device: String, reason: String },
    /// `udisks2` / `udisksctl` not installed or D-Bus unreachable.
    UdisksUnavailable(String),
    /// Mounted under udisks media paths; `has_audio` is true if the volume root has audio files.
    Present {
        mount: PathBuf,
        label: String,
        read_only: bool,
        has_audio: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsbVolume {
    pub mount: PathBuf,
    pub label: String,
    pub read_only: bool,
    pub has_audio: bool,
}

/// User-visible status for Library mode (status line / toggle feedback).
pub fn usb_status_line(state: &UsbVolumeState) -> Option<String> {
    match state {
        UsbVolumeState::NoRemovableDevice => Some("USB: no stick detected".into()),
        UsbVolumeState::MountFailed { device, reason } => {
            Some(format!("USB mount failed ({device}): {reason}"))
        }
        UsbVolumeState::UdisksUnavailable(msg) => Some(format!("USB: {msg}")),
        UsbVolumeState::Present {
            has_audio: false,
            label,
            ..
        } => Some(format!("USB mounted ({label}): no audio files")),
        UsbVolumeState::Present { .. } => None,
    }
}

pub fn usb_is_mounted(state: &UsbVolumeState) -> bool {
    matches!(state, UsbVolumeState::Present { .. })
}

/// Poll once: existing udisks mount, else enumerate removable media and mount read-only.
pub fn poll_usb_volumes() -> UsbVolumeState {
    poll_usb_volumes_with_log(None)
}

pub fn poll_usb_volumes_with_log(mut log: Option<&mut dyn FnMut(&str)>) -> UsbVolumeState {
    usb_log(&mut log, "usb: poll start");

    if let Some(vol) = find_udisks_mount() {
        usb_log(
            &mut log,
            &format!("usb: using existing mount {}", vol.mount.display()),
        );
        return UsbVolumeState::Present {
            mount: vol.mount,
            label: vol.label,
            read_only: vol.read_only,
            has_audio: vol.has_audio,
        };
    }

    #[cfg(target_os = "linux")]
    {
        return poll_usb_volumes_linux(log);
    }

    #[cfg(not(target_os = "linux"))]
    {
        usb_log(&mut log, "usb: non-linux build — no device scan");
        UsbVolumeState::NoRemovableDevice
    }
}

fn usb_log(log: &mut Option<&mut dyn FnMut(&str)>, line: &str) {
    if let Some(f) = log.as_mut() {
        f(line);
    }
}

#[cfg(target_os = "linux")]
fn poll_usb_volumes_linux(mut log: Option<&mut dyn FnMut(&str)>) -> UsbVolumeState {
    if !udisksctl_available() {
        let msg = "install udisks2 (apt install udisks2)".into();
        usb_log(&mut log, &format!("usb: {msg}"));
        return UsbVolumeState::UdisksUnavailable(msg);
    }

    let parts = list_removable_partition_devices();
    if parts.is_empty() {
        usb_log(&mut log, "usb: no removable block device");
        clear_mount_backoff();
        return UsbVolumeState::NoRemovableDevice;
    }

    usb_log(
        &mut log,
        &format!("usb: removable partition(s): {}", parts.join(", ")),
    );

    if let Some(reason) = mount_backoff_active() {
        usb_log(&mut log, &format!("usb: mount backoff — {reason}"));
        let device = parts.first().cloned().unwrap_or_else(|| "?".into());
        return UsbVolumeState::MountFailed {
            device,
            reason,
        };
    }

    for dev in &parts {
        let fstype = probe_filesystem_type(dev);
        usb_log(
            &mut log,
            &format!(
                "usb: {dev} fstype={}",
                fstype.as_deref().unwrap_or("unknown")
            ),
        );
        if let Some(ty) = &fstype {
            if !filesystem_supported(ty) {
                usb_log(&mut log, &format!("usb: skip {dev} — unsupported fstype {ty}"));
                continue;
            }
        }

        usb_log(&mut log, &format!("usb: udisksctl mount -b {dev} -o ro"));
        match udisks_mount_readonly(dev) {
            Ok(mount) => {
                clear_mount_backoff();
                let label = mount
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| dev.clone());
                let ro = mount_is_ro(&mount);
                let has_audio = !list_audio_files(&mount).is_empty();
                usb_log(
                    &mut log,
                    &format!(
                        "usb: mounted at {} (ro={ro} audio={has_audio})",
                        mount.display()
                    ),
                );
                if let Some(vol) = find_udisks_mount() {
                    return UsbVolumeState::Present {
                        mount: vol.mount,
                        label: vol.label,
                        read_only: vol.read_only,
                        has_audio: vol.has_audio,
                    };
                }
                return UsbVolumeState::Present {
                    mount,
                    label,
                    read_only: ro,
                    has_audio,
                };
            }
            Err(reason) => {
                usb_log(&mut log, &format!("usb: mount {dev} failed: {reason}"));
                note_mount_failure(&reason);
                return UsbVolumeState::MountFailed {
                    device: dev.clone(),
                    reason,
                };
            }
        }
    }

    let reason = "no mountable partition (wrong filesystem or empty disk)".into();
    usb_log(&mut log, &format!("usb: {reason}"));
    UsbVolumeState::MountFailed {
        device: parts.first().cloned().unwrap_or_else(|| "?".into()),
        reason,
    }
}

/// No-op — sticks stay mounted for other sessions; udisks cleans up on eject.
pub fn try_unmount(_state: &UsbVolumeState) -> Result<(), String> {
    Ok(())
}

/// Flush, unmount the stick at `mount` and power it off so it can be pulled.
///
/// The stick is left alone by [`poll_usb_volumes`] until it is unplugged, even
/// when power-off is not supported and the block device stays visible.
pub fn eject_usb(mount: &Path) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        eject_usb_linux(mount)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = mount;
        Err("eject needs Linux".into())
    }
}

#[cfg(target_os = "linux")]
fn eject_usb_linux(mount: &Path) -> Result<(), String> {
    let data = fs::read_to_string("/proc/mounts").map_err(|e| format!("read mounts: {e}"))?;
    let dev = mount_device(&data, mount).ok_or_else(|| "USB is not mounted".to_string())?;
    // SAFETY: sync(2) takes no arguments and cannot fail.
    unsafe { libc::sync() };
    let unmounted = if udisksctl_available() {
        run_tool("udisksctl", &["unmount", "-b", &dev, "--no-user-interaction"])
    } else {
        run_tool("umount", &[&mount.to_string_lossy()])
    };
    unmounted.map_err(|e| {
        if e.to_ascii_lowercase().contains("busy") {
            "USB busy (a file is still open)".to_string()
        } else {
            e
        }
    })?;
    let disk = parent_disk(&dev);
    if let Ok(mut g) = ejected_disks().lock() {
        g.insert(disk.clone());
    }
    if udisksctl_available() {
        let _ = run_tool(
            "udisksctl",
            &["power-off", "-b", &format!("/dev/{disk}"), "--no-user-interaction"],
        );
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn run_tool(cmd: &str, args: &[&str]) -> Result<(), String> {
    let out = std::process::Command::new(cmd)
        .args(args)
        .output()
        .map_err(|e| format!("spawn {cmd}: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Err(if err.is_empty() {
        format!("{cmd} exit {}", out.status)
    } else {
        err
    })
}

/// `/dev/sda1` → `sda`; a whole-disk device names itself.
#[cfg(target_os = "linux")]
fn parent_disk(dev: &str) -> String {
    let name = dev.trim_start_matches("/dev/").to_string();
    let sys = PathBuf::from("/sys/class/block").join(&name);
    if sys.join("partition").exists() {
        if let Some(parent) = fs::canonicalize(&sys)
            .ok()
            .and_then(|p| p.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()))
        {
            return parent;
        }
    }
    name
}

/// Disks ejected by PiDI that are still plugged in.
#[cfg(target_os = "linux")]
fn ejected_disks() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    use std::sync::{Mutex, OnceLock};
    static CELL: OnceLock<Mutex<std::collections::HashSet<String>>> = OnceLock::new();
    CELL.get_or_init(|| Mutex::new(Default::default()))
}

/// Drops ejected disks that were unplugged, then hides the ones still present.
fn skip_ejected(
    disks: Vec<String>,
    ejected: &mut std::collections::HashSet<String>,
) -> Vec<String> {
    ejected.retain(|d| disks.contains(d));
    disks.into_iter().filter(|d| !ejected.contains(d)).collect()
}

/// Block device mounted at `mount`, from `/proc/mounts` text.
fn mount_device(proc_mounts: &str, mount: &Path) -> Option<String> {
    proc_mounts.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let dev = parts.next()?;
        let at = parts.next()?;
        (Path::new(&unescape_proc_mount_path(at)) == mount).then(|| dev.to_string())
    })
}

/// True when the mountpoint still exists (empty sticks count as present).
pub fn volume_still_mounted(mount: &Path) -> bool {
    mount.is_dir()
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
        .unwrap_or_else(|_| "pi".into())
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
                let has_audio = !list_audio_files(&path).is_empty();
                return Some(UsbVolume {
                    mount: path,
                    label,
                    read_only: ro,
                    has_audio,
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
        .map(|(_, opts)| opts.split(',').any(|o| o == "ro"))
        .unwrap_or(false)
}

fn mounts() -> Vec<(PathBuf, String)> {
    let Ok(data) = fs::read_to_string("/proc/mounts") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in data.lines() {
        // device mountpoint fstype options dump pass — mountpoint uses \040 etc.
        let mut parts = line.split_whitespace();
        let Some(_dev) = parts.next() else {
            continue;
        };
        let Some(mount) = parts.next() else {
            continue;
        };
        let Some(_fstype) = parts.next() else {
            continue;
        };
        let Some(opts) = parts.next() else {
            continue;
        };
        // Without unescaping, labels like "SCHOOL DATA" never match read_dir paths,
        // so find_udisks_mount misses the stick and we re-hit udisksctl (lag + false unplug).
        out.push((PathBuf::from(unescape_proc_mount_path(mount)), opts.to_string()));
    }
    out
}

/// Decode octal escapes used in `/proc/mounts` and `/etc/mtab` path fields.
fn unescape_proc_mount_path(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 3 < bytes.len() {
            let b1 = bytes[i + 1];
            let b2 = bytes[i + 2];
            let b3 = bytes[i + 3];
            if (b1 as char).is_ascii_digit()
                && (b2 as char).is_ascii_digit()
                && (b3 as char).is_ascii_digit()
            {
                let oct = ((b1 - b'0') as u32) * 64
                    + ((b2 - b'0') as u32) * 8
                    + ((b3 - b'0') as u32);
                if let Some(ch) = char::from_u32(oct) {
                    out.push(ch);
                    i += 4;
                    continue;
                }
            }
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

#[cfg(target_os = "linux")]
fn list_removable_partition_devices() -> Vec<String> {
    let Ok(block) = fs::read_dir("/sys/block") else {
        return Vec::new();
    };
    let mut disks = Vec::new();
    for ent in block.flatten() {
        let name = ent.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with("loop") || name_str.starts_with("mmcblk") {
            continue;
        }
        let rem_path = format!("/sys/block/{name_str}/removable");
        let removable = fs::read_to_string(&rem_path)
            .map(|s| s.trim() == "1")
            .unwrap_or(false);
        if removable {
            disks.push(name_str.into_owned());
        }
    }
    if let Ok(mut ejected) = ejected_disks().lock() {
        disks = skip_ejected(disks, &mut ejected);
    }

    let mut parts = Vec::new();
    for disk in disks {
        let disk_sysfs = PathBuf::from("/sys/block").join(&disk);
        let mut child_parts: Vec<String> = Vec::new();
        if let Ok(rd) = fs::read_dir(&disk_sysfs) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                if n.starts_with(&disk) && n.len() > disk.len() {
                    child_parts.push(format!("/dev/{n}"));
                }
            }
        }
        if child_parts.is_empty() {
            parts.push(format!("/dev/{disk}"));
        } else {
            child_parts.sort();
            parts.extend(child_parts);
        }
    }
    parts
}

#[cfg(target_os = "linux")]
fn probe_filesystem_type(dev: &str) -> Option<String> {
    use std::process::Command;
    let out = Command::new("blkid")
        .args(["-p", "-o", "value", "-s", "TYPE", dev])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let ty = String::from_utf8_lossy(&out.stdout).trim().to_ascii_lowercase();
    if ty.is_empty() {
        None
    } else {
        Some(ty)
    }
}

pub fn filesystem_supported(fstype: &str) -> bool {
    matches!(
        fstype,
        "vfat"
            | "fat"
            | "fat32"
            | "msdos"
            | "exfat"
            | "ntfs"
            | "ntfs-3g"
            | "ext4"
            | "ext3"
            | "ext2"
    )
}

#[cfg(target_os = "linux")]
fn udisksctl_available() -> bool {
    which_udisksctl().is_some()
}

fn which_udisksctl() -> Option<PathBuf> {
  const CANDIDATES: &[&str] = &["/usr/bin/udisksctl", "/bin/udisksctl"];
    for p in CANDIDATES {
        if Path::new(p).is_file() {
            return Some(PathBuf::from(p));
        }
    }
    None
}

#[cfg(not(target_os = "linux"))]
fn udisksctl_available() -> bool {
    false
}

#[cfg(target_os = "linux")]
fn udisks_mount_readonly(dev: &str) -> Result<PathBuf, String> {
    use std::process::Command;
    let out = Command::new("udisksctl")
        .args([
            "mount",
            "-b",
            dev,
            "--no-user-interaction",
            "-o",
            "ro",
        ])
        .output()
        .map_err(|e| format!("spawn udisksctl: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    if out.status.success() {
        parse_udisks_mount_stdout(&stdout)
    } else {
        let detail = if stderr.trim().is_empty() {
            stdout.trim().to_string()
        } else {
            stderr.trim().to_string()
        };
        // Stick already mounted (e.g. by a prior poll or the desktop): treat as success.
        if let Some(path) = parse_udisks_already_mounted(&detail) {
            return Ok(path);
        }
        Err(if detail.is_empty() {
            format!("udisksctl exit {}", out.status)
        } else {
            detail
        })
    }
}

/// `AlreadyMounted: … at \`/media/user/LABEL\`.` (backticks optional).
pub fn parse_udisks_already_mounted(text: &str) -> Option<PathBuf> {
    let lower = text.to_ascii_lowercase();
    if !lower.contains("already mounted") {
        return None;
    }
    // Prefer " at `/path`." / " at /path."
    if let Some(idx) = text.find(" at ") {
        let rest = text[idx + 4..].trim();
        let rest = rest.trim_start_matches('`').trim_end_matches(|c| {
            c == '`' || c == '.' || c == '\n' || c == '\r'
        });
        let path = rest.trim();
        if path.starts_with('/') {
            return Some(PathBuf::from(path));
        }
    }
    None
}

pub fn parse_udisks_mount_stdout(stdout: &str) -> Result<PathBuf, String> {
    for line in stdout.lines() {
        if let Some(idx) = line.find(" at ") {
            let rest = line[idx + 4..].trim_end_matches('.').trim();
            if !rest.is_empty() {
                return Ok(PathBuf::from(rest));
            }
        }
    }
    Err(format!("could not parse udisksctl mount path from: {stdout}"))
}

#[derive(Debug)]
struct MountBackoff {
    until: Instant,
    reason: String,
}

#[cfg(target_os = "linux")]
fn mount_backoff_state() -> &'static std::sync::Mutex<Option<MountBackoff>> {
    use std::sync::{Mutex, OnceLock};
    static CELL: OnceLock<Mutex<Option<MountBackoff>>> = OnceLock::new();
    CELL.get_or_init(|| Mutex::new(None))
}

#[cfg(target_os = "linux")]
fn note_mount_failure(reason: &str) {
    if let Ok(mut g) = mount_backoff_state().lock() {
        *g = Some(MountBackoff {
            until: Instant::now() + MOUNT_RETRY_INTERVAL,
            reason: reason.to_string(),
        });
    }
}

#[cfg(target_os = "linux")]
fn mount_backoff_active() -> Option<String> {
    let mut guard = mount_backoff_state().lock().ok()?;
    let Some(b) = guard.as_ref() else {
        return None;
    };
    if Instant::now() < b.until {
        Some(b.reason.clone())
    } else {
        *guard = None;
        None
    }
}

#[cfg(target_os = "linux")]
fn clear_mount_backoff() {
    if let Ok(mut g) = mount_backoff_state().lock() {
        *g = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_udisks_mount_line() {
        let out = "Mounted /dev/sda1 at /media/pi/MYSTICK.\n";
        assert_eq!(
            parse_udisks_mount_stdout(out).unwrap(),
            PathBuf::from("/media/pi/MYSTICK")
        );
    }

    #[test]
    fn unescape_proc_mount_path_spaces() {
        assert_eq!(
            unescape_proc_mount_path(r"/media/ray/SCHOOL\040DATA"),
            "/media/ray/SCHOOL DATA"
        );
        assert_eq!(
            unescape_proc_mount_path(r"/media/ray/plain"),
            "/media/ray/plain"
        );
    }

    #[test]
    fn parse_udisks_already_mounted_path() {
        let err = "Error mounting /dev/sda1: GDBus.Error:org.freedesktop.UDisks2.Error.AlreadyMounted: Device is already mounted at `/media/ray/SCHOOL DATA`.";
        assert_eq!(
            parse_udisks_already_mounted(err),
            Some(PathBuf::from("/media/ray/SCHOOL DATA"))
        );
        assert!(parse_udisks_already_mounted("permission denied").is_none());
    }

    #[test]
    fn filesystem_supported_common_types() {
        assert!(filesystem_supported("vfat"));
        assert!(filesystem_supported("exfat"));
        assert!(filesystem_supported("ntfs"));
        assert!(!filesystem_supported("swap"));
    }

    #[test]
    fn poll_returns_known_states() {
        let state = poll_usb_volumes();
        assert!(matches!(
            state,
            UsbVolumeState::NoRemovableDevice
                | UsbVolumeState::Present { .. }
                | UsbVolumeState::MountFailed { .. }
                | UsbVolumeState::UdisksUnavailable(_)
        ));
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
    }

    #[test]
    fn udisks_media_prefix_recognizes_both_roots() {
        assert!(is_udisks_media_prefix(Path::new("/media/pi/USB_STICK")));
        assert!(is_udisks_media_prefix(Path::new("/run/media/pi/LABEL")));
        assert!(!is_udisks_media_prefix(Path::new("/home/pi/media/LABEL")));
    }

    #[test]
    fn mount_device_matches_escaped_mountpoints() {
        let mounts = "/dev/mmcblk0p2 / ext4 rw 0 0\n\
                      /dev/sda1 /media/ray/SCHOOL\\040DATA vfat ro,nosuid 0 0\n";
        assert_eq!(
            mount_device(mounts, Path::new("/media/ray/SCHOOL DATA")).as_deref(),
            Some("/dev/sda1")
        );
        assert!(mount_device(mounts, Path::new("/media/ray/OTHER")).is_none());
    }

    #[test]
    fn ejected_stick_stays_unmounted_until_it_is_unplugged() {
        let mut ejected: std::collections::HashSet<String> = ["sda".to_string()].into();
        let disks = vec!["sda".to_string(), "sdb".to_string()];
        assert_eq!(skip_ejected(disks, &mut ejected), vec!["sdb".to_string()]);
        assert!(skip_ejected(vec!["sdb".into()], &mut ejected) == vec!["sdb".to_string()]);
        assert!(ejected.is_empty(), "unplugged disk is forgotten");
        assert_eq!(skip_ejected(vec!["sda".into()], &mut ejected), vec!["sda".to_string()]);
    }

    #[test]
    fn usb_status_line_no_device() {
        assert_eq!(
            usb_status_line(&UsbVolumeState::NoRemovableDevice).as_deref(),
            Some("USB: no stick detected")
        );
    }
}