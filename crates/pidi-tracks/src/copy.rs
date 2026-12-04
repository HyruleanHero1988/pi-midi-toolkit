//! USB → library copies. Every copy goes to a hidden temp file and is renamed
//! only once complete, so a failed or cancelled copy never leaves a truncated
//! track behind. A reserve keeps the SD card from ever filling completely.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;

/// Free space a copy must leave behind on the library filesystem.
pub const COPY_RESERVE_BYTES: u64 = 200 * 1024 * 1024;
/// Suffix of in-progress copies (not an audio extension, so never listed).
const PART_SUFFIX: &str = ".pidi-part";
const CHUNK: usize = 64 * 1024;
/// Progress is reported at most this often (bytes).
const PROGRESS_EVERY: u64 = 1024 * 1024;
#[cfg(target_os = "linux")]
const ENOSPC: i32 = libc::ENOSPC;
#[cfg(not(target_os = "linux"))]
const ENOSPC: i32 = 28;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaceError {
    /// Size of the file that did not fit.
    pub needed: u64,
    /// Space a copy may use: free space minus [`COPY_RESERVE_BYTES`].
    pub available: u64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CopyProgress {
    pub bytes_done: u64,
    pub bytes_total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CopyResult {
    Ok(PathBuf),
    /// Same name and size already in the library; nothing copied.
    AlreadyThere(PathBuf),
    Space(SpaceError),
    Cancelled,
    Io(String),
}

/// Bytes free on the filesystem holding `dir`.
pub fn available_bytes(dir: &Path) -> Option<u64> {
    free_space(dir)
}

/// Where the copy settings come from; tests swap in a fake disk size.
pub struct CopyOptions<'a> {
    pub reserve: u64,
    pub free: &'a dyn Fn(&Path) -> Option<u64>,
    pub cancel: Option<&'a AtomicBool>,
}

impl Default for CopyOptions<'_> {
    fn default() -> Self {
        Self {
            reserve: COPY_RESERVE_BYTES,
            free: &available_bytes,
            cancel: None,
        }
    }
}

/// The library copy of `src` if one with the same name and size exists.
pub fn existing_copy(src: &Path, dest_dir: &Path) -> Option<PathBuf> {
    let name = src.file_name()?.to_str()?;
    let size = fs::metadata(src).ok()?.len();
    let found = find_copy(name, size, |n| {
        fs::metadata(dest_dir.join(n))
            .ok()
            .filter(|m| m.is_file())
            .map(|m| m.len())
    })?;
    Some(dest_dir.join(found))
}

/// The library file holding a copy of `name` (`size` bytes): `name` itself or
/// the `stem-N.ext` a clash was renamed to. `size_of` looks a name up.
pub fn find_copy(
    name: &str,
    size: u64,
    mut size_of: impl FnMut(&str) -> Option<u64>,
) -> Option<String> {
    let p = Path::new(name);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("track");
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("wav");
    for n in 0..10_000 {
        let candidate = if n == 0 {
            name.to_string()
        } else {
            format!("{stem}-{n}.{ext}")
        };
        // Copies take the first free name, so a gap ends the search.
        match size_of(&candidate) {
            Some(len) if len == size => return Some(candidate),
            Some(_) => {}
            None => return None,
        }
    }
    None
}

/// Whether `size` bytes fit on `dest_dir` and still leave the reserve.
/// Unknown free space (non-Linux) never blocks.
pub fn check_space(size: u64, dest_dir: &Path, opts: &CopyOptions) -> Result<(), SpaceError> {
    let Some(free) = (opts.free)(dest_dir) else {
        return Ok(());
    };
    let usable = free.saturating_sub(opts.reserve);
    if size > usable {
        Err(SpaceError {
            needed: size,
            available: usable,
        })
    } else {
        Ok(())
    }
}

/// Delete in-progress copies left by a crash or power cut.
pub fn remove_stale_partials(dest_dir: &Path) {
    let Ok(rd) = fs::read_dir(dest_dir) else {
        return;
    };
    for entry in rd.flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().ends_with(PART_SUFFIX) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

pub fn copy_track(
    src: &Path,
    dest_dir: &Path,
    on_progress: Option<&mut dyn FnMut(CopyProgress)>,
) -> CopyResult {
    copy_track_with(src, dest_dir, &CopyOptions::default(), on_progress)
}

pub fn copy_track_with(
    src: &Path,
    dest_dir: &Path,
    opts: &CopyOptions,
    on_progress: Option<&mut dyn FnMut(CopyProgress)>,
) -> CopyResult {
    let _ = fs::create_dir_all(dest_dir);
    let file_size = match fs::metadata(src) {
        Ok(m) => m.len(),
        Err(e) => return CopyResult::Io(e.to_string()),
    };
    if let Some(dest) = existing_copy(src, dest_dir) {
        return CopyResult::AlreadyThere(dest);
    }
    if let Err(e) = check_space(file_size, dest_dir, opts) {
        return CopyResult::Space(e);
    }
    let dest = unique_dest(src, dest_dir);
    let part = part_path(&dest);
    match copy_file_inner(src, &part, file_size, opts.cancel, on_progress) {
        Ok(()) => match fs::rename(&part, &dest) {
            // Only a file that is really there, whole, counts as copied.
            Ok(()) => match fs::metadata(&dest) {
                Ok(m) if m.len() == file_size => CopyResult::Ok(dest),
                _ => {
                    let _ = fs::remove_file(&dest);
                    CopyResult::Io("copy did not verify".into())
                }
            },
            Err(e) => {
                let _ = fs::remove_file(&part);
                CopyResult::Io(e.to_string())
            }
        },
        Err(e) => {
            let _ = fs::remove_file(&part);
            match e {
                CopyError::Cancelled => CopyResult::Cancelled,
                CopyError::Io(e) if e.raw_os_error() == Some(ENOSPC) => {
                    CopyResult::Space(SpaceError {
                        needed: file_size,
                        available: (opts.free)(dest_dir)
                            .map(|f| f.saturating_sub(opts.reserve))
                            .unwrap_or(0),
                    })
                }
                CopyError::Io(e) => CopyResult::Io(e.to_string()),
            }
        }
    }
}

fn unique_dest(src: &Path, dest_dir: &Path) -> PathBuf {
    let name = src.file_name().and_then(|s| s.to_str()).unwrap_or("track");
    let mut dest = dest_dir.join(name);
    if dest.exists() {
        let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("track");
        let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("wav");
        for n in 1..10_000 {
            dest = dest_dir.join(format!("{stem}-{n}")).with_extension(ext);
            if !dest.exists() {
                break;
            }
        }
    }
    dest
}

fn part_path(dest: &Path) -> PathBuf {
    let name = dest.file_name().and_then(|s| s.to_str()).unwrap_or("track");
    dest.with_file_name(format!(".{name}{PART_SUFFIX}"))
}

enum CopyError {
    Cancelled,
    Io(std::io::Error),
}

impl From<std::io::Error> for CopyError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

fn copy_file_inner(
    src: &Path,
    dest: &Path,
    total: u64,
    cancel: Option<&AtomicBool>,
    mut on_progress: Option<&mut dyn FnMut(CopyProgress)>,
) -> Result<(), CopyError> {
    let mut inp = fs::File::open(src)?;
    let mut out = fs::File::create(dest)?;
    let mut buf = vec![0u8; CHUNK];
    let mut done = 0u64;
    let mut reported = 0u64;
    loop {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Err(CopyError::Cancelled);
        }
        let n = inp.read(&mut buf)?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
        done += n as u64;
        if done - reported >= PROGRESS_EVERY || done == total {
            reported = done;
            if let Some(cb) = on_progress.as_deref_mut() {
                cb(CopyProgress {
                    bytes_done: done,
                    bytes_total: total,
                });
            }
        }
    }
    // On the SD card before the rename makes the track visible.
    out.sync_all()?;
    Ok(())
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CopyAllSummary {
    pub total: usize,
    pub copied: usize,
    /// Same name and size already in the library.
    pub already: usize,
    /// Did not fit (after the reserve).
    pub no_space: usize,
    pub failed: usize,
    pub cancelled: bool,
    pub last_error: Option<String>,
}

/// How one file of a batch ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileOutcome {
    Copied,
    Already,
    NoSpace,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CopyAllEvent<'a> {
    /// Starting file `index` (0-based) of `total`.
    File {
        index: usize,
        total: usize,
        name: &'a str,
    },
    Bytes(CopyProgress),
    /// File `index` is finished.
    Done { index: usize, outcome: FileOutcome },
}

/// Copy `sources` in order. Files that don't fit are skipped so later smaller
/// ones can still go in; cancel stops after removing the partial file.
pub fn copy_all(
    sources: &[PathBuf],
    dest_dir: &Path,
    opts: &CopyOptions,
    on_event: &mut dyn FnMut(CopyAllEvent),
) -> CopyAllSummary {
    let mut sum = CopyAllSummary {
        total: sources.len(),
        ..CopyAllSummary::default()
    };
    for (index, src) in sources.iter().enumerate() {
        if opts.cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            sum.cancelled = true;
            break;
        }
        let name = src.file_name().and_then(|s| s.to_str()).unwrap_or("?");
        on_event(CopyAllEvent::File {
            index,
            total: sources.len(),
            name,
        });
        let mut bytes = |p: CopyProgress| on_event(CopyAllEvent::Bytes(p));
        let outcome = match copy_track_with(src, dest_dir, opts, Some(&mut bytes)) {
            CopyResult::Ok(_) => {
                sum.copied += 1;
                FileOutcome::Copied
            }
            CopyResult::AlreadyThere(_) => {
                sum.already += 1;
                FileOutcome::Already
            }
            CopyResult::Space(_) => {
                sum.no_space += 1;
                FileOutcome::NoSpace
            }
            CopyResult::Cancelled => {
                sum.cancelled = true;
                FileOutcome::Cancelled
            }
            CopyResult::Io(e) => {
                sum.failed += 1;
                sum.last_error = Some(e);
                FileOutcome::Failed
            }
        };
        on_event(CopyAllEvent::Done { index, outcome });
        if outcome == FileOutcome::Cancelled {
            break;
        }
    }
    sum
}

/// Live state of a background [`CopyJob`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CopyJobProgress {
    /// 1-based file being copied.
    pub index: usize,
    pub total: usize,
    pub name: String,
    pub bytes_done: u64,
    pub bytes_total: u64,
}

#[derive(Debug)]
enum JobMsg {
    File {
        index: usize,
        total: usize,
        name: String,
    },
    Bytes(CopyProgress),
    FileDone(usize, FileOutcome),
    Done(CopyAllSummary),
}

/// [`copy_all`] on its own thread so the UI keeps drawing.
#[derive(Debug)]
pub struct CopyJob {
    rx: Receiver<JobMsg>,
    cancel: Arc<AtomicBool>,
    progress: CopyJobProgress,
    sources: Vec<PathBuf>,
    /// 0-based index of the file being copied (`sources.len()` once done).
    cursor: usize,
    finished: Vec<(PathBuf, FileOutcome)>,
}

impl CopyJob {
    pub fn spawn(sources: Vec<PathBuf>, dest_dir: PathBuf) -> Self {
        Self::spawn_with(sources, dest_dir, COPY_RESERVE_BYTES)
    }

    pub fn spawn_with(sources: Vec<PathBuf>, dest_dir: PathBuf, reserve: u64) -> Self {
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        let total = sources.len();
        let list = sources.clone();
        std::thread::Builder::new()
            .name("pidi-copy".into())
            .spawn(move || {
                let opts = CopyOptions {
                    reserve,
                    free: &available_bytes,
                    cancel: Some(&flag),
                };
                let sum = copy_all(&sources, &dest_dir, &opts, &mut |ev| {
                    let _ = tx.send(match ev {
                        CopyAllEvent::File { index, total, name } => JobMsg::File {
                            index,
                            total,
                            name: name.to_string(),
                        },
                        CopyAllEvent::Bytes(p) => JobMsg::Bytes(p),
                        CopyAllEvent::Done { index, outcome } => JobMsg::FileDone(index, outcome),
                    });
                });
                let _ = tx.send(JobMsg::Done(sum));
            })
            .expect("spawn copy thread");
        Self {
            rx,
            cancel,
            progress: CopyJobProgress {
                total,
                ..CopyJobProgress::default()
            },
            sources: list,
            cursor: 0,
            finished: Vec::new(),
        }
    }

    /// File being copied right now.
    pub fn current(&self) -> Option<&Path> {
        self.sources.get(self.cursor).map(PathBuf::as_path)
    }

    /// Still waiting its turn in this job.
    pub fn is_queued(&self, path: &Path) -> bool {
        self.sources
            .get(self.cursor + 1..)
            .is_some_and(|rest| rest.iter().any(|p| p == path))
    }

    /// Files finished since the last call, in order.
    pub fn take_finished(&mut self) -> Vec<(PathBuf, FileOutcome)> {
        std::mem::take(&mut self.finished)
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn cancelling(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    pub fn progress(&self) -> &CopyJobProgress {
        &self.progress
    }

    /// Drain updates; `Some` once, when the job has finished.
    pub fn poll(&mut self) -> Option<CopyAllSummary> {
        loop {
            match self.rx.try_recv() {
                Ok(JobMsg::File { index, total, name }) => {
                    self.cursor = index;
                    self.progress = CopyJobProgress {
                        index: index + 1,
                        total,
                        name,
                        bytes_done: 0,
                        bytes_total: 0,
                    };
                }
                Ok(JobMsg::Bytes(p)) => {
                    self.progress.bytes_done = p.bytes_done;
                    self.progress.bytes_total = p.bytes_total;
                }
                Ok(JobMsg::FileDone(index, outcome)) => {
                    if let Some(p) = self.sources.get(index) {
                        self.finished.push((p.clone(), outcome));
                    }
                    self.cursor = index + 1;
                }
                Ok(JobMsg::Done(sum)) => {
                    self.cursor = self.sources.len();
                    return Some(sum);
                }
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {
                    return Some(CopyAllSummary {
                        total: self.progress.total,
                        failed: 1,
                        last_error: Some("copy thread stopped".into()),
                        ..CopyAllSummary::default()
                    })
                }
            }
        }
    }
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
    Some(stat.f_bavail as u64 * bsize)
}

#[cfg(not(target_os = "linux"))]
fn free_space(_path: &Path) -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts<'a>(free: &'a dyn Fn(&Path) -> Option<u64>) -> CopyOptions<'a> {
        CopyOptions {
            reserve: 100,
            free,
            cancel: None,
        }
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn copy_roundtrip() {
        let root = crate::test_util::test_temp_dir("copy");
        let src = root.join("a.mp3");
        fs::write(&src, b"fake-mp3-bytes-12345").unwrap();
        let dest_dir = root.join("lib");
        let mut last = CopyProgress::default();
        match copy_track(&src, &dest_dir, Some(&mut |p| last = p)) {
            CopyResult::Ok(p) => {
                assert!(p.exists());
                assert_eq!(fs::read(&p).unwrap(), b"fake-mp3-bytes-12345");
                assert_eq!(last.bytes_done, last.bytes_total);
            }
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(names(&dest_dir), ["a.mp3"], "no temp file left behind");
    }

    #[test]
    fn same_name_and_size_is_skipped_but_a_different_file_gets_a_new_name() {
        let root = crate::test_util::test_temp_dir("copy-dupe");
        let usb = root.join("usb");
        let lib = root.join("lib");
        fs::create_dir_all(&usb).unwrap();
        fs::create_dir_all(&lib).unwrap();
        fs::write(usb.join("a.mp3"), b"12345").unwrap();
        fs::write(lib.join("a.mp3"), b"abcde").unwrap();
        assert!(matches!(
            copy_track(&usb.join("a.mp3"), &lib, None),
            CopyResult::AlreadyThere(_)
        ));
        fs::write(usb.join("a.mp3"), b"123456").unwrap();
        assert!(matches!(copy_track(&usb.join("a.mp3"), &lib, None), CopyResult::Ok(p) if p.ends_with("a-1.mp3")));
        // A renamed copy is still recognised, so a second COPY ALL skips it.
        assert!(matches!(
            copy_track(&usb.join("a.mp3"), &lib, None),
            CopyResult::AlreadyThere(p) if p.ends_with("a-1.mp3")
        ));
        assert_eq!(
            find_copy("a.mp3", 6, |n| fs::metadata(lib.join(n)).ok().map(|m| m.len())),
            Some("a-1.mp3".into())
        );
        assert_eq!(find_copy("a.mp3", 7, |n| fs::metadata(lib.join(n)).ok().map(|m| m.len())), None);
    }

    #[test]
    fn a_single_copy_that_does_not_fit_is_refused_up_front() {
        let root = crate::test_util::test_temp_dir("copy-space");
        let src = root.join("big.mp3");
        fs::write(&src, vec![7u8; 1_000]).unwrap();
        let lib = root.join("lib");
        let free = |_: &Path| Some(1_050u64); // 950 usable after the reserve
        match copy_track_with(&src, &lib, &opts(&free), None) {
            CopyResult::Space(e) => assert_eq!((e.needed, e.available), (1_000, 950)),
            other => panic!("{other:?}"),
        }
        assert!(names(&lib).is_empty(), "nothing written");
    }

    #[test]
    fn copy_all_fills_in_list_order_and_counts_what_did_not_fit() {
        let root = crate::test_util::test_temp_dir("copy-all");
        let usb = root.join("usb");
        let lib = root.join("lib");
        fs::create_dir_all(&usb).unwrap();
        fs::create_dir_all(&lib).unwrap();
        let sizes = [400usize, 300, 500, 200, 100];
        let sources: Vec<PathBuf> = sizes
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let p = usb.join(format!("{i}.mp3"));
                fs::write(&p, vec![i as u8; *n]).unwrap();
                p
            })
            .collect();
        fs::write(lib.join("3.mp3"), vec![3u8; 200]).unwrap(); // already there
        // A disk of 1 100 bytes with a 100-byte reserve, minus what is on it.
        let lib_dir = lib.clone();
        let free = move |_: &Path| {
            let used: u64 = fs::read_dir(&lib_dir)
                .unwrap()
                .flatten()
                .map(|e| e.metadata().unwrap().len())
                .sum();
            Some(1_100 - used)
        };
        let mut seen = Vec::new();
        let sum = copy_all(&sources, &lib, &opts(&free), &mut |ev| {
            if let CopyAllEvent::File { index, total, .. } = ev {
                seen.push((index, total));
            }
        });
        assert_eq!(seen, (0..5).map(|i| (i, 5)).collect::<Vec<_>>());
        // 200 used → 800 usable: 400 ✓ (400 left), 300 ✓ (100), 500 ✗, 3 already, 100 ✓.
        assert_eq!(
            (sum.copied, sum.already, sum.no_space, sum.failed),
            (3, 1, 1, 0)
        );
        assert_eq!(names(&lib), ["0.mp3", "1.mp3", "3.mp3", "4.mp3"]);
    }

    #[test]
    fn cancel_or_error_never_leaves_a_partial_track() {
        let root = crate::test_util::test_temp_dir("copy-cancel");
        let src = root.join("long.mp3");
        fs::write(&src, vec![1u8; 5 * CHUNK]).unwrap();
        let lib = root.join("lib");
        let cancel = AtomicBool::new(false);
        let free = |_: &Path| None;
        let o = CopyOptions {
            reserve: 0,
            free: &free,
            cancel: Some(&cancel),
        };
        let mut calls = 0;
        let mut cb = |_p: CopyProgress| {
            calls += 1;
        };
        cancel.store(true, Ordering::Relaxed);
        assert_eq!(copy_track_with(&src, &lib, &o, Some(&mut cb)), CopyResult::Cancelled);
        assert!(names(&lib).is_empty(), "partial removed: {:?}", names(&lib));
        // A source that vanishes mid-batch fails cleanly too.
        let sum = copy_all(&[root.join("gone.mp3")], &lib, &opts(&free), &mut |_| {});
        assert_eq!(sum.failed, 1);
        assert!(names(&lib).is_empty());
        // Leftovers from a power cut are swept.
        fs::write(lib.join(".x.mp3.pidi-part"), b"half").unwrap();
        remove_stale_partials(&lib);
        assert!(names(&lib).is_empty());
    }

    #[test]
    fn background_job_reports_progress_and_can_be_cancelled() {
        let root = crate::test_util::test_temp_dir("copy-job");
        let usb = root.join("usb");
        let lib = root.join("lib");
        fs::create_dir_all(&usb).unwrap();
        let sources: Vec<PathBuf> = (0..3)
            .map(|i| {
                let p = usb.join(format!("{i}.mp3"));
                fs::write(&p, vec![i as u8; 3 * CHUNK]).unwrap();
                p
            })
            .collect();
        let mut job = CopyJob::spawn_with(sources.clone(), lib.clone(), 0);
        let sum = loop {
            if let Some(sum) = job.poll() {
                break sum;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        };
        assert_eq!((sum.copied, sum.total), (3, 3));
        assert_eq!(job.progress().index, 3);
        assert_eq!(
            job.take_finished(),
            sources
                .iter()
                .map(|p| (p.clone(), FileOutcome::Copied))
                .collect::<Vec<_>>()
        );
        assert!(job.current().is_none());
        assert_eq!(names(&lib), ["0.mp3", "1.mp3", "2.mp3"]);
        // Again: all already there. Cancelled before it starts: nothing done.
        let mut job = CopyJob::spawn_with(sources, lib.clone(), 0);
        job.cancel();
        let sum = loop {
            if let Some(sum) = job.poll() {
                break sum;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        };
        assert!(sum.cancelled || sum.already == 3);
        assert_eq!(sum.copied, 0);
    }
}
