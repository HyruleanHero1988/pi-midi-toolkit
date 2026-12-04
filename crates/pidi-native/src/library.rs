//! USB + local audio library browser (PiDI Library mode).
//!
//! Root-directory tracks only (no `[..]`, no folders). Tracks are paged in
//! chunks of [`PAGE_SIZE`]; `[<]` / `[>]` appear only when more than one page.

use std::collections::HashMap;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use pidi_tracks::{
    check_space, existing_copy, list_audio_files, poll_usb_volumes_with_log,
    remove_stale_partials, sorted_entries, usb_is_mounted, usb_status_line, BrowseEntry,
    BrowseKind, CopyAllSummary, CopyJob, CopyOptions, FileOutcome, SortKey, TrackRamLoader,
    UsbVolumeState, MEDIA_SCAN_INTERVAL,
};

use crate::client::Outbox;

/// Songs per library page (knob CC maps 0/2/4… → slots 0..63 on the page).
pub const PAGE_SIZE: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibrarySource {
    Usb,
    Local,
}

/// Per-row copy state in the USB list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowStatus {
    None,
    /// Same name and size is in the library folder.
    InLib,
    /// Being copied now; percent of this file.
    Copying(u8),
    Queued,
    Failed,
    NoSpace,
}

impl RowStatus {
    pub fn label(self) -> String {
        match self {
            RowStatus::None => String::new(),
            RowStatus::InLib => "IN LIB".into(),
            RowStatus::Copying(pct) => format!("{pct}%"),
            RowStatus::Queued => "QUEUED".into(),
            RowStatus::Failed => "FAILED".into(),
            RowStatus::NoSpace => "NO SPACE".into(),
        }
    }
}

#[derive(Debug, Default)]
enum EjectState {
    #[default]
    Idle,
    /// EJECT tapped during a copy; tap again to cancel the copy and eject.
    Armed,
    /// Copy is being cancelled; eject when it has stopped.
    AfterCopy,
    Running(Receiver<Result<(), String>>),
    Safe,
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferKind {
    Copying,
    Cancelling,
    Ejecting,
    Safe,
    Failed,
}

/// What the strip under the list shows while copying or ejecting.
#[derive(Debug, Clone, PartialEq)]
pub struct TransferView {
    pub kind: TransferKind,
    pub headline: String,
    /// This file, 0..1 (copying only).
    pub file: f32,
    /// Whole job, 0..1 (copying only).
    pub overall: f32,
    /// Pulling the stick now would lose data.
    pub keep_usb_in: bool,
}

#[derive(Debug)]
pub struct LibraryState {
    pub source: LibrarySource,
    pub sort: SortKey,
    pub browse_dir: PathBuf,
    pub entries: Vec<BrowseEntry>,
    /// First visible row within the current page (0..PAGE_SIZE).
    pub scroll: usize,
    /// Absolute index into [`Self::entries`].
    pub selected: usize,
    /// Zero-based page of [`PAGE_SIZE`] tracks.
    pub page: usize,
    pub usb: UsbVolumeState,
    pub usb_poll_at: Instant,
    pub last_mount: Option<PathBuf>,
    pub status_line: String,
    pub ram: TrackRamLoader,
    pub delete_armed: bool,
    local_root: PathBuf,
    /// USB → library copy running on its own thread.
    copy_job: Option<CopyJob>,
    /// The running job is COPY ALL (vs. a single COPY).
    copy_all_job: bool,
    /// Engine reports a preview playing.
    engine_previewing: bool,
    /// PREVIEW tapped; STOP shows before the engine has decoded and started.
    preview_requested: Option<Instant>,
    /// STOP tapped; ignore a stale "playing" from status for a moment.
    preview_stopped: Option<Instant>,
    /// Library folder contents (file name → size), re-read after every copy.
    lib_index: HashMap<String, u64>,
    /// USB file sizes for the current list.
    usb_sizes: HashMap<PathBuf, u64>,
    /// Last failed outcome per USB file (cleared when it later copies).
    outcomes: HashMap<PathBuf, FileOutcome>,
    eject: EjectState,
    /// Scene tests: draw this panel / row status without a real copy.
    #[cfg(test)]
    pub test_transfer: Option<(TransferView, RowStatus)>,
}

const PREVIEW_SECS: f32 = 25.0;
/// How long STOP shows after PREVIEW while the engine is still decoding.
const PREVIEW_START_GRACE: Duration = Duration::from_secs(3);
/// Status can lag a STOP by a frame or two.
const PREVIEW_STOP_GRACE: Duration = Duration::from_millis(600);
const MB: u64 = 1024 * 1024;

impl LibraryState {
    pub fn new(local_root: PathBuf) -> Self {
        let _ = fs::create_dir_all(&local_root);
        remove_stale_partials(&local_root);
        let mut s = Self {
            source: LibrarySource::Local,
            sort: SortKey::Name,
            browse_dir: local_root.clone(),
            entries: Vec::new(),
            scroll: 0,
            selected: 0,
            page: 0,
            usb: UsbVolumeState::NoRemovableDevice,
            usb_poll_at: Instant::now() - MEDIA_SCAN_INTERVAL,
            last_mount: None,
            status_line: String::new(),
            ram: TrackRamLoader::with_default_cap(),
            delete_armed: false,
            local_root,
            copy_job: None,
            copy_all_job: false,
            engine_previewing: false,
            preview_requested: None,
            preview_stopped: None,
            lib_index: HashMap::new(),
            usb_sizes: HashMap::new(),
            outcomes: HashMap::new(),
            eject: EjectState::Idle,
            #[cfg(test)]
            test_transfer: None,
        };
        s.rescan();
        s
    }

    pub fn local_library_dir() -> PathBuf {
        crate::paths::track_library_dir()
    }

    pub fn page_count(&self) -> usize {
        if self.entries.is_empty() {
            1
        } else {
            (self.entries.len() + PAGE_SIZE - 1) / PAGE_SIZE
        }
    }

    pub fn page_range(&self) -> Range<usize> {
        let start = self.page.saturating_mul(PAGE_SIZE);
        let end = (start + PAGE_SIZE).min(self.entries.len());
        start..end
    }

    pub fn page_len(&self) -> usize {
        self.page_range().len()
    }

    pub fn tick_usb(&mut self) -> Vec<String> {
        if self.usb_poll_at.elapsed() < MEDIA_SCAN_INTERVAL
            || matches!(self.eject, EjectState::Running(_))
        {
            return Vec::new();
        }
        self.usb_poll_at = Instant::now();
        let prev = self.usb.clone();
        let mut lines = Vec::new();
        self.usb = poll_usb_volumes_with_log(Some(&mut |line| {
            lines.push(line.to_string());
        }));
        if usb_is_mounted(&prev) && !usb_is_mounted(&self.usb) {
            if self.source == LibrarySource::Usb {
                self.source = LibrarySource::Local;
                self.browse_dir = self.local_root.clone();
                self.status_line = "USB removed".into();
                self.rescan();
            }
        }
        if usb_is_mounted(&self.usb) && matches!(self.eject, EjectState::Safe) {
            self.eject = EjectState::Idle;
        }
        let eject_message = matches!(self.eject, EjectState::Safe | EjectState::Failed(_));
        if let Some(line) = usb_status_line(&self.usb).filter(|_| !eject_message) {
            if self.source == LibrarySource::Local
                || !usb_is_mounted(&self.usb)
                || matches!(&self.usb, UsbVolumeState::Present { has_audio: false, .. })
            {
                self.status_line = line;
            }
        }
        if let UsbVolumeState::Present { mount, .. } = self.usb.clone() {
            let mount_changed = self.last_mount.as_ref() != Some(&mount);
            self.last_mount = Some(mount.clone());
            if mount_changed {
                self.outcomes.clear();
            }
            if self.source == LibrarySource::Usb
                && !pidi_tracks::volume_still_mounted(&mount)
            {
                self.handle_unplug();
            } else if self.source == LibrarySource::Usb && mount_changed {
                // Rescan only when the mount path changes — tag reads on large MP3s
                // are expensive and caused multi-second LIB lag every poll.
                self.browse_dir = mount;
                self.rescan();
            }
        }
        lines
    }

    fn handle_unplug(&mut self) {
        self.source = LibrarySource::Local;
        self.browse_dir = self.local_root.clone();
        self.entries.clear();
        self.scroll = 0;
        self.selected = 0;
        self.page = 0;
        self.status_line = "USB removed".into();
    }

    pub fn on_enter(&mut self) -> Vec<String> {
        self.delete_armed = false;
        let lines = self.tick_usb();
        if self.source == LibrarySource::Local {
            self.browse_dir = self.local_root.clone();
        } else if let Some(m) = self.last_mount.clone() {
            self.browse_dir = m;
        }
        self.rescan();
        lines
    }

    pub fn toggle_source(&mut self) {
        self.source = match self.source {
            LibrarySource::Local => {
                // Force a USB poll so a prior false MountFailed (space-in-label
                // miss) doesn't leave the LIB/USB button stuck on Local.
                if !matches!(self.usb, UsbVolumeState::Present { .. }) {
                    self.usb_poll_at = Instant::now() - MEDIA_SCAN_INTERVAL;
                    let _ = self.tick_usb();
                }
                if let UsbVolumeState::Present { mount, .. } = &self.usb {
                    self.browse_dir = mount.clone();
                    LibrarySource::Usb
                } else {
                    self.status_line = usb_status_line(&self.usb).unwrap_or_else(|| {
                        "USB: no stick detected".into()
                    });
                    return;
                }
            }
            LibrarySource::Usb => {
                self.browse_dir = self.local_root.clone();
                LibrarySource::Local
            }
        };
        self.scroll = 0;
        self.selected = 0;
        self.page = 0;
        self.rescan();
        self.status_line = match self.source {
            LibrarySource::Usb => "USB browse".into(),
            LibrarySource::Local => "local library".into(),
        };
    }

    pub fn cycle_sort(&mut self) {
        self.sort = self.sort.cycle();
        self.apply_sort();
        self.page = 0;
        self.scroll = 0;
        self.selected = self.selected.min(self.entries.len().saturating_sub(1));
        self.sync_page_to_selection();
        self.status_line = format!("sort {}", self.sort.label());
    }

    pub fn rescan(&mut self) {
        // Root tracks only — no parent row, no folders (hides System Volume Information).
        let raw = flat_track_entries(&self.browse_dir);
        self.entries = sorted_entries(&raw, self.sort);
        self.usb_sizes = if self.source == LibrarySource::Usb {
            self.entries
                .iter()
                .filter_map(|e| Some((e.path.clone(), fs::metadata(&e.path).ok()?.len())))
                .collect()
        } else {
            HashMap::new()
        };
        self.refresh_lib_index();
        self.clamp_selection();
        self.sync_page_to_selection();
    }

    /// Re-read what is really in the library folder.
    fn refresh_lib_index(&mut self) {
        self.lib_index = fs::read_dir(&self.local_root)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let meta = e.metadata().ok()?;
                let name = e.file_name().to_str()?.to_string();
                (meta.is_file() && !name.starts_with('.')).then_some((name, meta.len()))
            })
            .collect();
    }

    fn in_library(&self, path: &Path) -> bool {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            return false;
        };
        let size = self
            .usb_sizes
            .get(path)
            .copied()
            .or_else(|| fs::metadata(path).ok().map(|m| m.len()));
        size.is_some_and(|size| {
            pidi_tracks::find_copy(name, size, |n| self.lib_index.get(n).copied()).is_some()
        })
    }

    /// STATUS column for entry `index` (USB list only).
    pub fn row_status(&self, index: usize) -> RowStatus {
        if self.source != LibrarySource::Usb {
            return RowStatus::None;
        }
        #[cfg(test)]
        if let Some((_, status)) = &self.test_transfer {
            return *status;
        }
        let Some(e) = self.entries.get(index) else {
            return RowStatus::None;
        };
        if let Some(job) = &self.copy_job {
            if job.current() == Some(e.path.as_path()) {
                let p = job.progress();
                let pct = if p.bytes_total > 0 {
                    (p.bytes_done * 100 / p.bytes_total).min(100) as u8
                } else {
                    0
                };
                return RowStatus::Copying(pct);
            }
        }
        if self.in_library(&e.path) {
            return RowStatus::InLib;
        }
        if self.copy_job.as_ref().is_some_and(|j| j.is_queued(&e.path)) {
            return RowStatus::Queued;
        }
        match self.outcomes.get(&e.path) {
            Some(FileOutcome::NoSpace) => RowStatus::NoSpace,
            Some(FileOutcome::Failed) => RowStatus::Failed,
            _ => RowStatus::None,
        }
    }

    fn apply_sort(&mut self) {
        let tracks: Vec<BrowseEntry> = self
            .entries
            .iter()
            .filter(|e| matches!(e.kind, BrowseKind::Track))
            .cloned()
            .collect();
        self.entries = sorted_entries(&tracks, self.sort);
    }

    fn clamp_selection(&mut self) {
        if self.entries.is_empty() {
            self.selected = 0;
            self.scroll = 0;
            self.page = 0;
            return;
        }
        if self.selected >= self.entries.len() {
            self.selected = self.entries.len().saturating_sub(1);
        }
        let max_page = self.page_count().saturating_sub(1);
        if self.page > max_page {
            self.page = max_page;
        }
    }

    fn sync_page_to_selection(&mut self) {
        if self.entries.is_empty() {
            self.page = 0;
            self.scroll = 0;
            return;
        }
        self.page = self.selected / PAGE_SIZE;
        let local = self.selected - self.page * PAGE_SIZE;
        // Keep local index visible; caller passes visible_rows separately.
        let _ = local;
    }

    pub fn ensure_selection_visible(&mut self, visible_rows: usize) {
        if self.entries.is_empty() {
            return;
        }
        self.sync_page_to_selection();
        let local = self.selected - self.page * PAGE_SIZE;
        let page_len = self.page_len();
        let max_scroll = page_len.saturating_sub(visible_rows.max(1));
        if local < self.scroll {
            self.scroll = local;
        } else if local >= self.scroll + visible_rows {
            self.scroll = local.saturating_sub(visible_rows.saturating_sub(1));
        }
        self.scroll = self.scroll.min(max_scroll);
    }

    pub fn nudge_selection(&mut self, delta: isize, visible_rows: usize) {
        if self.entries.is_empty() || delta == 0 {
            return;
        }
        let len = self.entries.len();
        let next = (self.selected as isize + delta).clamp(0, len as isize - 1) as usize;
        if next != self.selected {
            self.selected = next;
            self.ensure_selection_visible(visible_rows);
            self.update_status_for_selection();
        }
    }

    /// Absolute knob: CC 0→song 1, 2→song 2, 4→song 3… on the current page.
    pub fn select_from_knob_cc(&mut self, cc_value: u8, visible_rows: usize) {
        if self.entries.is_empty() {
            return;
        }
        let slot = (cc_value as usize) / 2;
        let start = self.page * PAGE_SIZE;
        let page_len = self.page_len().max(1);
        let local = slot.min(page_len - 1).min(PAGE_SIZE - 1);
        let idx = (start + local).min(self.entries.len() - 1);
        if idx != self.selected {
            self.selected = idx;
            self.ensure_selection_visible(visible_rows);
            self.update_status_for_selection();
        }
    }

    fn update_status_for_selection(&mut self) {
        if let Some(e) = self.entries.get(self.selected) {
            self.status_line = match e.kind {
                BrowseKind::Track => e
                    .meta
                    .as_ref()
                    .map(|m| m.list_line())
                    .unwrap_or_else(|| e.name.clone()),
                BrowseKind::Directory => format!("[ {} ]", e.name),
                BrowseKind::Parent => "[ .. ]".into(),
            };
        }
    }

    pub fn selection_is_openable(&self) -> bool {
        false
    }

    pub fn apply_button(&mut self, index: usize, outbox: &mut Outbox) {
        if index != 7 {
            self.delete_armed = false;
        }
        if index != 3 {
            if matches!(self.eject, EjectState::Armed | EjectState::Failed(_)) {
                self.eject = EjectState::Idle;
            }
        }
        match index {
            0 => {
                if self.previewing() {
                    self.stop_preview(outbox);
                } else {
                    self.preview_selected(outbox);
                }
            }
            1 => {
                if self.copy_job.is_some() {
                    self.cancel_copy();
                } else {
                    self.copy_all();
                }
            }
            2 => self.cycle_sort(),
            3 => self.eject_pressed(),
            4 => self.toggle_source(),
            5 => self.copy_selected(),
            6 => self.load_selected_to_ram(),
            7 => {
                if self.source != LibrarySource::Local {
                    self.delete_armed = false;
                    self.status_line = "delete: local only".into();
                    return;
                }
                if self.delete_armed {
                    self.delete_armed = false;
                    self.delete_selected();
                } else {
                    self.delete_armed = true;
                    self.status_line = "DEL? press again".into();
                }
            }
            _ => {}
        }
    }

    pub fn page_prev(&mut self) {
        if self.page == 0 {
            self.status_line = format!("page 1/{}", self.page_count());
            return;
        }
        self.page -= 1;
        self.scroll = 0;
        self.selected = self.page * PAGE_SIZE;
        self.update_status_for_selection();
        self.status_line = format!("page {}/{}", self.page + 1, self.page_count());
    }

    pub fn page_next(&mut self) {
        let max_page = self.page_count().saturating_sub(1);
        if self.page >= max_page {
            self.status_line = format!("page {}/{}", self.page + 1, self.page_count());
            return;
        }
        self.page += 1;
        self.scroll = 0;
        self.selected = self.page * PAGE_SIZE;
        self.update_status_for_selection();
        self.status_line = format!("page {}/{}", self.page + 1, self.page_count());
    }

    pub fn activate_selection(&mut self) {
        if let Some(meta) = self.selected_track().and_then(|e| e.meta.as_ref()) {
            self.status_line = meta.list_line();
        }
    }

    pub fn select_row(&mut self, row: usize) {
        let idx = self.page * PAGE_SIZE + self.scroll + row;
        if idx >= self.entries.len() || idx >= self.page * PAGE_SIZE + self.page_len() {
            return;
        }
        self.selected = idx;
        self.update_status_for_selection();
    }

    pub fn selected_track(&self) -> Option<&BrowseEntry> {
        self.entries
            .get(self.selected)
            .filter(|e| e.kind == BrowseKind::Track)
    }

    pub fn preview_selected(&mut self, outbox: &mut Outbox) {
        let Some(entry) = self.selected_track() else {
            self.status_line = "select a track".into();
            return;
        };
        outbox.track_preview(&entry.path, PREVIEW_SECS);
        self.status_line = format!("preview {}", entry.name);
        self.preview_requested = Some(Instant::now());
        self.preview_stopped = None;
    }

    pub fn stop_preview(&mut self, outbox: &mut Outbox) {
        outbox.track_preview_stop();
        self.status_line = "preview stop".into();
        self.preview_requested = None;
        self.preview_stopped = Some(Instant::now());
    }

    /// From engine status, every frame.
    pub fn set_engine_previewing(&mut self, playing: bool) {
        self.engine_previewing = playing;
        if playing {
            self.preview_requested = None;
        }
    }

    /// Slot 0 shows STOP while this is true.
    pub fn previewing(&self) -> bool {
        if self
            .preview_stopped
            .is_some_and(|at| at.elapsed() < PREVIEW_STOP_GRACE)
        {
            return false;
        }
        self.engine_previewing
            || self
                .preview_requested
                .is_some_and(|at| at.elapsed() < PREVIEW_START_GRACE)
    }

    pub fn copy_running(&self) -> bool {
        self.copy_job.is_some()
    }

    pub fn copy_cancelling(&self) -> bool {
        self.copy_job.as_ref().is_some_and(|j| j.cancelling())
    }

    /// 0..1 across the whole job, for the progress bar.
    pub fn copy_fraction(&self) -> Option<f32> {
        let p = self.copy_job.as_ref()?.progress();
        if p.total == 0 {
            return Some(0.0);
        }
        let file = if p.bytes_total > 0 {
            p.bytes_done as f32 / p.bytes_total as f32
        } else {
            0.0
        };
        Some(((p.index.max(1) - 1) as f32 + file) / p.total as f32)
    }

    pub fn copy_selected(&mut self) {
        if self.ejecting() {
            self.status_line = "ejecting USB".into();
            return;
        }
        if self.source != LibrarySource::Usb {
            self.status_line = "COPY needs USB".into();
            return;
        }
        if self.copy_job.is_some() {
            self.status_line = "copy already running".into();
            return;
        }
        let Some(entry) = self.selected_track() else {
            self.status_line = "select a track".into();
            return;
        };
        let src = entry.path.clone();
        let name = entry.name.clone();
        if existing_copy(&src, &self.local_root).is_some() {
            self.refresh_lib_index();
            self.status_line = format!("already in library: {name}");
            return;
        }
        // Refuse now rather than fail partway through.
        let size = fs::metadata(&src).map(|m| m.len()).unwrap_or(0);
        if let Err(e) = check_space(size, &self.local_root, &CopyOptions::default()) {
            self.status_line = format!(
                "NO SPACE: needs {} MB, {} MB free",
                e.needed.div_ceil(MB),
                e.available / MB
            );
            self.outcomes.insert(src, FileOutcome::NoSpace);
            return;
        }
        self.copy_all_job = false;
        self.copy_job = Some(CopyJob::spawn(vec![src], self.local_root.clone()));
        self.status_line = format!("COPYING {name}");
    }

    /// Every track on the inserted stick, in the order the list shows them.
    pub fn copy_all(&mut self) {
        if self.copy_job.is_some() {
            return;
        }
        if self.ejecting() {
            self.status_line = "ejecting USB".into();
            return;
        }
        let sources: Vec<PathBuf> = if self.source == LibrarySource::Usb {
            self.entries
                .iter()
                .filter(|e| e.kind == BrowseKind::Track)
                .map(|e| e.path.clone())
                .collect()
        } else if let UsbVolumeState::Present { mount, .. } = &self.usb {
            list_audio_files(mount)
        } else {
            self.status_line = "COPY ALL needs a USB stick".into();
            return;
        };
        if sources.is_empty() {
            self.status_line = "USB: no tracks to copy".into();
            return;
        }
        self.status_line = format!("COPYING 0/{}", sources.len());
        self.copy_all_job = true;
        self.copy_job = Some(CopyJob::spawn(sources, self.local_root.clone()));
    }

    pub fn cancel_copy(&mut self) {
        if let Some(job) = &self.copy_job {
            job.cancel();
            self.status_line = "cancelling copy…".into();
        }
    }

    /// Per frame: copy and eject progress. True when the status line changed.
    pub fn poll_copy(&mut self) -> bool {
        let before = self.status_line.clone();
        self.poll_copy_job();
        self.poll_eject();
        self.status_line != before
    }

    fn poll_copy_job(&mut self) {
        let Some(job) = self.copy_job.as_mut() else {
            return;
        };
        let finished = job.poll();
        let done_files = job.take_finished();
        let p = job.progress().clone();
        let cancelling = job.cancelling();
        if !done_files.is_empty() {
            for (path, outcome) in done_files {
                match outcome {
                    FileOutcome::NoSpace | FileOutcome::Failed => {
                        self.outcomes.insert(path, outcome);
                    }
                    _ => {
                        self.outcomes.remove(&path);
                    }
                }
            }
            self.refresh_lib_index();
        }
        let line = match finished {
            Some(sum) => {
                self.copy_job = None;
                if self.source == LibrarySource::Local {
                    self.rescan();
                }
                if matches!(self.eject, EjectState::AfterCopy) {
                    self.start_eject();
                    return;
                }
                if self.copy_all_job {
                    copy_all_summary(&sum)
                } else {
                    single_copy_summary(&sum, &p.name)
                }
            }
            None if cancelling => "cancelling copy…".to_string(),
            None => {
                let pct = if p.bytes_total > 0 {
                    format!(" {}%", p.bytes_done * 100 / p.bytes_total)
                } else {
                    String::new()
                };
                if self.copy_all_job {
                    format!("COPYING {}/{}{pct} {}", p.index, p.total, p.name)
                } else {
                    format!("COPYING{pct} {}", p.name)
                }
            }
        };
        self.status_line = line;
    }

    fn poll_eject(&mut self) {
        let EjectState::Running(rx) = &self.eject else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("eject thread died".into()),
        };
        match result {
            Ok(()) => {
                self.usb = UsbVolumeState::NoRemovableDevice;
                self.last_mount = None;
                self.usb_poll_at = Instant::now();
                self.eject = EjectState::Safe;
                self.status_line = "SAFE TO REMOVE USB".into();
            }
            Err(e) => {
                self.status_line = format!("EJECT FAILED: {e}");
                self.eject = EjectState::Failed(e);
            }
        }
    }

    pub fn ejecting(&self) -> bool {
        matches!(self.eject, EjectState::AfterCopy | EjectState::Running(_))
    }

    /// EJECT tapped twice during a copy: cancel it, then eject.
    pub fn eject_armed(&self) -> bool {
        matches!(self.eject, EjectState::Armed)
    }

    pub fn eject_pressed(&mut self) {
        match self.eject {
            EjectState::AfterCopy | EjectState::Running(_) => {
                self.status_line = "ejecting USB…".into();
                return;
            }
            EjectState::Armed if self.copy_job.is_some() => {
                self.cancel_copy();
                self.eject = EjectState::AfterCopy;
                self.status_line = "cancelling copy, then eject".into();
                return;
            }
            _ => {}
        }
        if !usb_is_mounted(&self.usb) {
            self.eject = EjectState::Idle;
            self.status_line = "USB: nothing to eject".into();
            return;
        }
        if self.copy_job.is_some() {
            self.eject = EjectState::Armed;
            self.status_line = "COPY RUNNING: EJECT again cancels it".into();
            return;
        }
        self.start_eject();
    }

    fn start_eject(&mut self) {
        let UsbVolumeState::Present { mount, .. } = self.usb.clone() else {
            self.eject = EjectState::Idle;
            self.status_line = "USB: nothing to eject".into();
            return;
        };
        if self.source == LibrarySource::Usb {
            self.source = LibrarySource::Local;
            self.browse_dir = self.local_root.clone();
            self.scroll = 0;
            self.selected = 0;
            self.page = 0;
            self.rescan();
        }
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("pidi-usb-eject".into())
            .spawn(move || {
                let _ = tx.send(pidi_tracks::eject_usb(&mount));
            });
        if spawned.is_err() {
            self.eject = EjectState::Failed("could not start eject".into());
            self.status_line = "EJECT FAILED: could not start eject".into();
            return;
        }
        self.eject = EjectState::Running(rx);
        self.status_line = "EJECTING USB…".into();
    }

    /// Strip under the list while a copy or eject is in progress or just ended.
    pub fn transfer_view(&self) -> Option<TransferView> {
        #[cfg(test)]
        if let Some((view, _)) = &self.test_transfer {
            return Some(view.clone());
        }
        if let Some(job) = &self.copy_job {
            let p = job.progress();
            let file = if p.bytes_total > 0 {
                (p.bytes_done as f32 / p.bytes_total as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let (kind, headline) = if job.cancelling() {
                (TransferKind::Cancelling, "CANCELLING COPY".to_string())
            } else {
                (
                    TransferKind::Copying,
                    format!(
                        "COPYING {}/{}  {}%",
                        p.index.max(1),
                        p.total,
                        (file * 100.0) as u32
                    ),
                )
            };
            return Some(TransferView {
                kind,
                headline,
                file,
                overall: self.copy_fraction().unwrap_or(0.0),
                keep_usb_in: true,
            });
        }
        let (kind, headline, keep_usb_in) = match &self.eject {
            EjectState::Running(_) | EjectState::AfterCopy => {
                (TransferKind::Ejecting, "EJECTING USB".to_string(), true)
            }
            EjectState::Safe => (TransferKind::Safe, "SAFE TO REMOVE".to_string(), false),
            EjectState::Failed(e) => (TransferKind::Failed, format!("EJECT FAILED: {e}"), false),
            EjectState::Idle | EjectState::Armed => return None,
        };
        Some(TransferView {
            kind,
            headline,
            file: 0.0,
            overall: 0.0,
            keep_usb_in,
        })
    }

    pub fn delete_selected(&mut self) {
        // USB delete is intentionally unsupported.
        if self.source != LibrarySource::Local {
            self.status_line = "delete: local only".into();
            return;
        }
        let Some(entry) = self.selected_track() else {
            return;
        };
        let path = entry.path.clone();
        let name = entry.name.clone();
        if fs::remove_file(&path).is_ok() {
            self.ram.unload(&path);
            self.refresh_lib_index();
            self.status_line = format!("deleted {}", name);
            self.rescan();
        } else {
            self.status_line = "delete failed".into();
        }
    }

    pub fn load_selected_to_ram(&mut self) {
        let Some(entry) = self.selected_track() else {
            self.status_line = "select a track".into();
            return;
        };
        let path = entry.path.clone();
        let name = entry.name.clone();
        match self.ram.load(&path) {
            Ok(_) => {
                self.status_line = format!(
                    "RAM {} / {} MB",
                    name,
                    self.ram.used_bytes() / (1024 * 1024)
                );
            }
            Err(e) => self.status_line = e,
        }
    }

    pub fn row_label(&self, index: usize) -> String {
        let Some(e) = self.entries.get(index) else {
            return String::new();
        };
        match e.kind {
            BrowseKind::Parent => "[ .. ]".into(),
            BrowseKind::Directory => format!("[ {} ]", e.name),
            BrowseKind::Track => e
                .meta
                .as_ref()
                .map(|m| m.list_line())
                .unwrap_or_else(|| e.name.clone()),
        }
    }

    /// ARTIST, TITLE, LENGTH (m:ss) cells for entry `index`.
    pub fn row_columns(&self, index: usize) -> (String, String, String) {
        let Some(e) = self.entries.get(index) else {
            return Default::default();
        };
        match &e.meta {
            Some(m) => (
                m.artist.clone().unwrap_or_default(),
                m.display_title().to_string(),
                m.display_duration(),
            ),
            None => (String::new(), e.name.clone(), String::new()),
        }
    }

    /// Absolute entry index for a visible row on the current page.
    pub fn index_for_visible_row(&self, row: usize) -> Option<usize> {
        let idx = self.page * PAGE_SIZE + self.scroll + row;
        if idx < self.entries.len() && idx < self.page * PAGE_SIZE + self.page_len() {
            Some(idx)
        } else {
            None
        }
    }

    pub fn source_short(&self) -> &'static str {
        match self.source {
            LibrarySource::Usb => "USB",
            LibrarySource::Local => "LIB",
        }
    }

}

fn copy_all_summary(sum: &CopyAllSummary) -> String {
    let mut parts = vec![format!("COPIED {}/{}", sum.copied, sum.total)];
    if sum.cancelled {
        parts.push("CANCELLED".into());
    }
    if sum.already > 0 {
        parts.push(format!("{} ALREADY IN LIB", sum.already));
    }
    if sum.no_space > 0 {
        parts.push(format!("NO SPACE: {} SKIPPED", sum.no_space));
    }
    if sum.failed > 0 {
        parts.push(format!("{} FAILED", sum.failed));
    }
    parts.join(", ")
}

fn single_copy_summary(sum: &CopyAllSummary, name: &str) -> String {
    if sum.copied > 0 {
        format!("copied {name}")
    } else if sum.cancelled {
        "copy cancelled".into()
    } else if sum.already > 0 {
        format!("already in library: {name}")
    } else if sum.no_space > 0 {
        "NO SPACE: copy refused".into()
    } else {
        format!(
            "copy failed: {}",
            sum.last_error.as_deref().unwrap_or("unknown error")
        )
    }
}

fn flat_track_entries(dir: &Path) -> Vec<BrowseEntry> {
    list_audio_files(dir)
        .into_iter()
        .map(|p| {
            let name = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("?")
                .to_string();
            let mut meta = pidi_tracks::TrackMeta::from_path(&p);
            if let Ok(tags) = pidi_tracks::read_tags(&p) {
                meta.title = tags.title.or_else(|| Some(meta.fallback_title.clone()));
                meta.artist = tags.artist;
                meta.duration_secs = tags.duration_secs;
                meta.bpm = tags.bpm;
            }
            BrowseEntry {
                kind: BrowseKind::Track,
                path: p,
                name,
                meta: Some(meta),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_flat_scan_lists_wav() {
        let root = std::env::temp_dir().join(format!(
            "pidi-lib-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.mp3"), b"x").unwrap();
        std::fs::create_dir_all(root.join("System Volume Information")).unwrap();
        std::fs::create_dir_all(root.join("nested")).unwrap();
        std::fs::write(root.join("nested").join("hidden.mp3"), b"x").unwrap();
        let lib = LibraryState::new(root.clone());
        assert!(lib.entries.iter().any(|e| e.name == "a.mp3"));
        assert!(
            !lib.entries
                .iter()
                .any(|e| e.name == ".." || e.name == "System Volume Information"),
            "root-only: no parent or system folder rows"
        );
        assert!(
            !lib.entries.iter().any(|e| e.name == "hidden.mp3"),
            "root-only: nested tracks stay hidden"
        );
        assert_eq!(lib.page_count(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn pages_of_sixty_four() {
        let root = std::env::temp_dir().join(format!(
            "pidi-lib-pages-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        for i in 0..70 {
            std::fs::write(root.join(format!("t{i:03}.mp3")), b"x").unwrap();
        }
        let mut lib = LibraryState::new(root.clone());
        assert_eq!(lib.page_count(), 2);
        assert_eq!(lib.page_len(), 64);
        lib.page_next();
        assert_eq!(lib.page, 1);
        assert_eq!(lib.page_len(), 6);
        lib.select_from_knob_cc(4, 4);
        assert_eq!(lib.selected, 64 + 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn knob_cc_two_steps_per_song() {
        let root = std::env::temp_dir().join(format!(
            "pidi-lib-knob-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        for i in 0..5 {
            std::fs::write(root.join(format!("s{i}.mp3")), b"x").unwrap();
        }
        let mut lib = LibraryState::new(root.clone());
        lib.select_from_knob_cc(0, 4);
        assert_eq!(lib.selected, 0);
        lib.select_from_knob_cc(2, 4);
        assert_eq!(lib.selected, 1);
        lib.select_from_knob_cc(4, 4);
        assert_eq!(lib.selected, 2);
        lib.select_from_knob_cc(5, 4); // odd values share the floor slot
        assert_eq!(lib.selected, 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "pidi-lib-{tag}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    /// Library folder plus a fake USB stick shown in the USB list.
    fn usb_library(tag: &str, usb_files: &[(&str, usize)], lib_files: &[(&str, usize)]) -> (LibraryState, PathBuf) {
        let root = temp_dir(tag);
        let (usb, local) = (root.join("usb"), root.join("lib"));
        std::fs::create_dir_all(&usb).unwrap();
        std::fs::create_dir_all(&local).unwrap();
        for (name, len) in usb_files {
            std::fs::write(usb.join(name), vec![7u8; *len]).unwrap();
        }
        for (name, len) in lib_files {
            std::fs::write(local.join(name), vec![7u8; *len]).unwrap();
        }
        let mut lib = LibraryState::new(local);
        lib.usb = UsbVolumeState::Present {
            mount: usb.clone(),
            label: "STICK".into(),
            read_only: true,
            has_audio: true,
        };
        lib.source = LibrarySource::Usb;
        lib.browse_dir = usb;
        lib.rescan();
        (lib, root)
    }

    fn index_of(lib: &LibraryState, name: &str) -> usize {
        lib.entries.iter().position(|e| e.name == name).unwrap()
    }

    fn wait_for(mut done: impl FnMut() -> bool) {
        let t = Instant::now();
        while !done() {
            assert!(t.elapsed() < Duration::from_secs(10), "timed out");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn preview_button_turns_into_stop_and_back() {
        let root = temp_dir("preview");
        std::fs::write(root.join("a.mp3"), b"x").unwrap();
        let mut lib = LibraryState::new(root.clone());
        let mut outbox = Outbox::new();
        assert!(!lib.previewing());
        lib.apply_button(0, &mut outbox);
        assert!(lib.previewing(), "STOP shows while the engine decodes");
        lib.set_engine_previewing(true);
        lib.apply_button(0, &mut outbox);
        assert!(!lib.previewing(), "STOP stops it, even before status catches up");
        assert_eq!(lib.status_line, "preview stop");
        lib.set_engine_previewing(false);
        assert!(!lib.previewing());
        // A preview that ends on its own puts PREVIEW back.
        lib.preview_stopped = None;
        lib.set_engine_previewing(true);
        assert!(lib.previewing());
        lib.set_engine_previewing(false);
        assert!(!lib.previewing());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn usb_rows_show_what_is_really_in_the_library() {
        let (mut lib, root) = usb_library(
            "rows",
            &[("a.mp3", 10), ("b.mp3", 20), ("c.mp3", 30)],
            &[("a.mp3", 10), ("b.mp3", 21)],
        );
        let (a, b, c) = (index_of(&lib, "a.mp3"), index_of(&lib, "b.mp3"), index_of(&lib, "c.mp3"));
        assert_eq!(lib.row_status(a), RowStatus::InLib);
        assert_eq!(lib.row_status(b), RowStatus::None, "same name, different size");
        assert_eq!(lib.row_status(c), RowStatus::None);

        lib.copy_all();
        assert!(lib.copy_running());
        assert_eq!(lib.row_status(c), RowStatus::Queued);
        assert!(lib.transfer_view().unwrap().keep_usb_in);
        wait_for(|| {
            lib.poll_copy();
            !lib.copy_running()
        });
        assert_eq!(lib.status_line, "COPIED 2/3, 1 ALREADY IN LIB");
        for i in [a, b, c] {
            assert_eq!(lib.row_status(i), RowStatus::InLib, "row {i}");
        }
        assert!(lib.transfer_view().is_none());
        let local = root.join("lib");
        assert_eq!(std::fs::metadata(local.join("b-1.mp3")).unwrap().len(), 20);
        // Running it again copies nothing: renamed copies are recognised.
        lib.copy_all();
        wait_for(|| {
            lib.poll_copy();
            !lib.copy_running()
        });
        assert_eq!(lib.status_line, "COPIED 0/3, 3 ALREADY IN LIB");
        // The library folder is the truth: delete a copy and the row says so.
        std::fs::remove_file(local.join("c.mp3")).unwrap();
        lib.rescan();
        assert_eq!(lib.row_status(c), RowStatus::None);
        // Failures stay on the row until that file copies.
        lib.outcomes.insert(lib.entries[c].path.clone(), FileOutcome::NoSpace);
        assert_eq!(lib.row_status(c).label(), "NO SPACE");
        lib.outcomes.insert(lib.entries[c].path.clone(), FileOutcome::Failed);
        assert_eq!(lib.row_status(c).label(), "FAILED");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn eject_during_a_copy_asks_then_cancels_then_ejects() {
        let (mut lib, root) = usb_library("eject", &[("a.mp3", 4_000_000), ("b.mp3", 4_000_000)], &[]);
        let mut outbox = Outbox::new();
        lib.apply_button(1, &mut outbox); // COPY ALL
        assert!(lib.copy_running());
        lib.apply_button(3, &mut outbox);
        assert!(lib.eject_armed() && !lib.ejecting(), "first EJECT only asks");
        assert!(lib.status_line.contains("EJECT again"));
        assert!(lib.copy_running(), "copy keeps going");
        lib.apply_button(3, &mut outbox);
        assert!(lib.ejecting());
        lib.apply_button(1, &mut outbox);
        lib.apply_button(5, &mut outbox);
        assert_eq!(lib.status_line, "ejecting USB", "no new copy while ejecting");
        wait_for(|| {
            lib.poll_copy();
            !lib.copy_running() && !lib.ejecting()
        });
        assert_eq!(lib.source, LibrarySource::Local, "list leaves the stick");
        // A temp folder is not a mounted stick, so the eject itself reports an error.
        let view = lib.transfer_view().expect("eject result shown");
        assert_eq!(view.kind, TransferKind::Failed);
        assert!(lib.status_line.starts_with("EJECT FAILED"));
        let leftovers: Vec<_> = std::fs::read_dir(root.join("lib"))
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".pidi-part"))
            .collect();
        assert!(leftovers.is_empty(), "no partial tracks");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn eject_with_no_stick_says_so() {
        let root = temp_dir("eject-none");
        let mut lib = LibraryState::new(root.clone());
        lib.eject_pressed();
        assert_eq!(lib.status_line, "USB: nothing to eject");
        assert!(lib.transfer_view().is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn delete_refuses_usb_source() {
        let root = std::env::temp_dir().join(format!(
            "pidi-lib-del-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.mp3"), b"x").unwrap();
        let mut lib = LibraryState::new(root.clone());
        lib.source = LibrarySource::Usb;
        lib.delete_selected();
        assert!(root.join("a.mp3").exists());
        assert!(lib.status_line.contains("local only"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
