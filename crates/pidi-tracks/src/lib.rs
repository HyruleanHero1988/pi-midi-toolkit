//! Audio track library: scan folders, read tags, copy files, decode to float PCM.
//!
//! Used by PiDI Library mode and (via [`TrackRamLoader`]) future DJ decks.

mod copy;
mod decode;
mod loader;
mod meta;
mod scan;
mod sort;
mod tags;
mod usb;

#[cfg(test)]
mod test_util;

pub use copy::{copy_track, CopyProgress, CopyResult, SpaceError};
pub use decode::{decode_to_pcm, decode_to_pcm_limited, DecodedTrack, ENGINE_SAMPLE_RATE};
pub use loader::{LoadedTrack, TrackRamLoader, DEFAULT_RAM_CAP_BYTES, DECK_TRACK_BYTES_HINT};
pub use meta::TrackMeta;
pub use scan::{list_audio_files, scan_directory, BrowseEntry, BrowseKind};
pub use sort::{SortKey, sorted_entries};
pub use tags::read_tags;
pub use usb::{
    filesystem_supported, parse_udisks_already_mounted, parse_udisks_mount_stdout, poll_usb_volumes,
    poll_usb_volumes_with_log,
    try_unmount, udisks_media_user_candidates, usb_is_mounted, usb_status_line, volume_still_mounted,
    UsbVolume, UsbVolumeState, MEDIA_SCAN_INTERVAL,
};