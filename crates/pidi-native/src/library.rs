//! USB + local audio library browser (PiDI Library mode).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use pidi_tracks::{
    copy_track, list_audio_files, poll_usb_volumes_with_log, scan_directory, sorted_entries,
    try_unmount, usb_is_mounted, usb_status_line, BrowseEntry, BrowseKind, CopyProgress,
    CopyResult, SortKey, TrackRamLoader, UsbVolumeState, MEDIA_SCAN_INTERVAL,
};

use crate::client::Outbox;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibrarySource {
    Usb,
    Local,
}

#[derive(Debug)]
pub struct LibraryState {
    pub source: LibrarySource,
    pub sort: SortKey,
    pub browse_dir: PathBuf,
    pub entries: Vec<BrowseEntry>,
    pub scroll: usize,
    pub selected: usize,
    pub usb: UsbVolumeState,
    pub usb_poll_at: Instant,
    pub last_mount: Option<PathBuf>,
    pub status_line: String,
    pub copy_progress: Option<CopyProgress>,
    pub ram: TrackRamLoader,
    pub delete_armed: bool,
    local_root: PathBuf,
}

const PREVIEW_SECS: f32 = 25.0;

impl LibraryState {
    pub fn new(local_root: PathBuf) -> Self {
        let _ = fs::create_dir_all(&local_root);
        let mut s = Self {
            source: LibrarySource::Local,
            sort: SortKey::Name,
            browse_dir: local_root.clone(),
            entries: Vec::new(),
            scroll: 0,
            selected: 0,
            usb: UsbVolumeState::NoRemovableDevice,
            usb_poll_at: Instant::now() - MEDIA_SCAN_INTERVAL,
            last_mount: None,
            status_line: String::new(),
            copy_progress: None,
            ram: TrackRamLoader::with_default_cap(),
            delete_armed: false,
            local_root,
        };
        s.rescan();
        s
    }

    pub fn local_library_dir() -> PathBuf {
        crate::paths::track_library_dir()
    }

    pub fn tick_usb(&mut self) -> Vec<String> {
        if self.usb_poll_at.elapsed() < MEDIA_SCAN_INTERVAL {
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
        if let Some(line) = usb_status_line(&self.usb) {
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
        self.copy_progress = None;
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
        self.rescan();
        self.status_line = match self.source {
            LibrarySource::Usb => "USB browse".into(),
            LibrarySource::Local => "local library".into(),
        };
    }

    pub fn cycle_sort(&mut self) {
        self.sort = self.sort.cycle();
        self.apply_sort();
        self.status_line = format!("sort {}", self.sort.label());
    }

    pub fn rescan(&mut self) {
        let include_parent = self.source == LibrarySource::Usb
            || self.browse_dir != self.local_root;
        let raw = if self.source == LibrarySource::Local
            && self.browse_dir == self.local_root
        {
            flat_local_entries(&self.browse_dir)
        } else {
            scan_directory(&self.browse_dir, include_parent)
        };
        self.entries = sorted_entries(&raw, self.sort);
        self.clamp_selection();
    }

    fn apply_sort(&mut self) {
        let head: Vec<BrowseEntry> = self
            .entries
            .iter()
            .filter(|e| !matches!(e.kind, BrowseKind::Track))
            .cloned()
            .collect();
        let tracks: Vec<BrowseEntry> = self
            .entries
            .iter()
            .filter(|e| matches!(e.kind, BrowseKind::Track))
            .cloned()
            .collect();
        self.entries = sorted_entries(
            &{
                let mut all = head;
                all.extend(tracks);
                all
            },
            self.sort,
        );
    }

    fn clamp_selection(&mut self) {
        if self.entries.is_empty() {
            self.selected = 0;
            self.scroll = 0;
            return;
        }
        if self.selected >= self.entries.len() {
            self.selected = self.entries.len().saturating_sub(1);
        }
        // scroll synced by caller with layout.library_visible_rows()
    }

    pub fn ensure_selection_visible(&mut self, visible_rows: usize) {
        if self.entries.is_empty() {
            return;
        }
        if self.selected < self.scroll {
            self.scroll = self.selected;
        } else if self.selected >= self.scroll + visible_rows {
            self.scroll = self.selected.saturating_sub(visible_rows.saturating_sub(1));
        }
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
            if let Some(e) = self.entries.get(next) {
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
    }

    pub fn selection_is_openable(&self) -> bool {
        self.entries
            .get(self.selected)
            .is_some_and(|e| matches!(e.kind, BrowseKind::Directory | BrowseKind::Parent))
    }

    pub fn apply_button(&mut self, index: usize, outbox: &mut Outbox) {
        if index != 7 {
            self.delete_armed = false;
        }
        match index {
            0 => self.preview_selected(outbox),
            1 => self.stop_preview(outbox),
            2 => {
                if self.selection_is_openable() {
                    self.activate_selection();
                } else {
                    self.cycle_sort();
                }
            }
            3 => self.go_parent(),
            4 => self.toggle_source(),
            5 => self.copy_selected(),
            6 => self.load_selected_to_ram(),
            7 => {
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

    pub fn go_parent(&mut self) {
        let Some(idx) = self
            .entries
            .iter()
            .position(|e| e.kind == BrowseKind::Parent)
        else {
            return;
        };
        let parent = self.entries[idx].path.clone();
        self.browse_dir = parent;
        self.scroll = 0;
        self.selected = 0;
        self.rescan();
        self.status_line = "up".into();
    }

    pub fn activate_selection(&mut self) {
        let Some(entry) = self.entries.get(self.selected).cloned() else {
            return;
        };
        match entry.kind {
            BrowseKind::Parent => {
                self.browse_dir = entry.path;
                self.scroll = 0;
                self.selected = 0;
                self.rescan();
            }
            BrowseKind::Directory => {
                self.browse_dir = entry.path;
                self.scroll = 0;
                self.selected = 0;
                self.rescan();
            }
            BrowseKind::Track => {
                if let Some(meta) = &entry.meta {
                    self.status_line = meta.list_line();
                }
            }
        }
    }

    pub fn select_row(&mut self, row: usize) {
        let idx = self.scroll + row;
        if idx >= self.entries.len() {
            return;
        }
        self.selected = idx;
        let entry = &self.entries[idx];
        match entry.kind {
            BrowseKind::Parent => {
                self.browse_dir = entry.path.clone();
                self.scroll = 0;
                self.selected = 0;
                self.rescan();
            }
            BrowseKind::Directory => {
                self.browse_dir = entry.path.clone();
                self.scroll = 0;
                self.selected = 0;
                self.rescan();
            }
            BrowseKind::Track => {
                if let Some(meta) = &entry.meta {
                    self.status_line = meta.list_line();
                }
            }
        }
    }

    pub fn selected_track(&self) -> Option<&BrowseEntry> {
        self.entries.get(self.selected).filter(|e| e.kind == BrowseKind::Track)
    }

    pub fn preview_selected(&mut self, outbox: &mut Outbox) {
        let Some(entry) = self.selected_track() else {
            self.status_line = "select a track".into();
            return;
        };
        outbox.track_preview(&entry.path, PREVIEW_SECS);
        self.status_line = format!("preview {}", entry.name);
    }

    pub fn stop_preview(&mut self, outbox: &mut Outbox) {
        outbox.track_preview_stop();
        self.status_line = "preview stop".into();
    }

    pub fn copy_selected(&mut self) {
        if self.source != LibrarySource::Usb {
            self.status_line = "COPY needs USB".into();
            return;
        }
        let Some(entry) = self.selected_track() else {
            self.status_line = "select a track".into();
            return;
        };
        let mut prog = CopyProgress {
            bytes_done: 0,
            bytes_total: 0,
        };
        match copy_track(&entry.path, &self.local_root, Some(&mut |p| prog = p)) {
            CopyResult::Ok(dest) => {
                self.copy_progress = Some(prog);
                self.status_line = format!(
                    "copied {}",
                    dest.file_name().and_then(|s| s.to_str()).unwrap_or("?")
                );
                if self.source == LibrarySource::Local {
                    self.rescan();
                }
            }
            CopyResult::Space(e) => {
                self.status_line = format!("need {} B, have {}", e.needed, e.available);
            }
            CopyResult::Io(e) => {
                self.status_line = format!("copy failed: {e}");
            }
        }
    }

    pub fn delete_selected(&mut self) {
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

    pub fn source_short(&self) -> &'static str {
        match self.source {
            LibrarySource::Usb => "USB",
            LibrarySource::Local => "LIB",
        }
    }

    pub fn unmount_usb(&mut self) {
        let _ = try_unmount(&self.usb);
    }
}

fn flat_local_entries(dir: &Path) -> Vec<BrowseEntry> {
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
        let dir = crate::library::LibraryState::local_library_dir();
        let _ = std::fs::create_dir_all(&dir);
        let root = std::env::temp_dir().join(format!(
            "pidi-lib-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.mp3"), b"x").unwrap();
        let mut lib = LibraryState::new(root.clone());
        assert!(lib.entries.iter().any(|e| e.name == "a.mp3"));
    }
}