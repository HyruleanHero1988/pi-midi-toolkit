use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaceError {
    pub needed: u64,
    pub available: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CopyProgress {
    pub bytes_done: u64,
    pub bytes_total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CopyResult {
    Ok(PathBuf),
    Space(SpaceError),
    Io(String),
}

/// Bytes free on the filesystem holding `dir`.
pub fn available_bytes(dir: &Path) -> Option<u64> {
    free_space(dir)
}

pub fn copy_track(
    src: &Path,
    dest_dir: &Path,
    on_progress: Option<&mut dyn FnMut(CopyProgress)>,
) -> CopyResult {
    let _ = fs::create_dir_all(dest_dir);
    let file_size = fs::metadata(src).map(|m| m.len()).unwrap_or(0);
    if file_size > 0 {
        if let Some(free) = available_bytes(dest_dir) {
            if file_size > free {
                return CopyResult::Space(SpaceError {
                    needed: file_size,
                    available: free,
                });
            }
        }
    }
    let stem = src
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("track");
    let mut dest = dest_dir.join(stem);
    if dest.exists() {
        for n in 1..10_000 {
            let candidate = dest_dir.join(format!(
                "{}-{}",
                src.file_stem().and_then(|s| s.to_str()).unwrap_or("track"),
                n
            ));
            let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("wav");
            dest = candidate.with_extension(ext);
            if !dest.exists() {
                break;
            }
        }
    }
    match copy_file_inner(src, &dest, file_size, on_progress) {
        Ok(()) => CopyResult::Ok(dest),
        Err(e) => CopyResult::Io(e),
    }
}

fn copy_file_inner(
    src: &Path,
    dest: &Path,
    total: u64,
    mut on_progress: Option<&mut dyn FnMut(CopyProgress)>,
) -> Result<(), String> {
    let mut inp = fs::File::open(src).map_err(|e| e.to_string())?;
    let mut out = fs::File::create(dest).map_err(|e| e.to_string())?;
    let mut buf = [0u8; 64 * 1024];
    let mut done = 0u64;
    loop {
        let n = inp.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        done += n as u64;
        if let Some(cb) = on_progress.as_deref_mut() {
            cb(CopyProgress {
                bytes_done: done,
                bytes_total: total,
            });
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn free_space(path: &Path) -> Option<u64> {
    use std::ffi::CString;
    use std::mem::MaybeUninit;
    let c_path = CString::new(path.to_string_lossy().as_bytes()).ok()?;
    let mut stat = MaybeUninit::uninit();
    let rc = unsafe { libc::statvfs(c_path.as_ptr(), stat.as_mut_ptr()) };
    if rc != 0 {
        return None;
    }
    let stat = unsafe { stat.assume_init() };
    let bsize = stat.f_frsize as u64;
    Some(stat.f_bavail * bsize)
}

#[cfg(not(target_os = "linux"))]
fn free_space(_path: &Path) -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_roundtrip() {
        let root = crate::test_util::test_temp_dir("copy");
        let src = root.join("a.mp3");
        fs::write(&src, b"fake-mp3-bytes-12345").unwrap();
        let dest_dir = root.join("lib");
        let mut last = CopyProgress {
            bytes_done: 0,
            bytes_total: 0,
        };
        match copy_track(&src, &dest_dir, Some(&mut |p| last = p)) {
            CopyResult::Ok(p) => {
                assert!(p.exists());
                assert_eq!(fs::read(&p).unwrap(), b"fake-mp3-bytes-12345");
                assert_eq!(last.bytes_done, last.bytes_total);
            }
            other => panic!("unexpected {other:?}"),
        }
    }
}