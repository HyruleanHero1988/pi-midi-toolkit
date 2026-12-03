use crate::scan::BrowseEntry;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortKey {
    #[default]
    Name,
    Artist,
    Bpm,
}

impl SortKey {
    pub fn cycle(self) -> Self {
        match self {
            Self::Name => Self::Artist,
            Self::Artist => Self::Bpm,
            Self::Bpm => Self::Name,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "NAME",
            Self::Artist => "ARTIST",
            Self::Bpm => "BPM",
        }
    }
}

/// Reorder track rows only; parent and folders stay at the top.
pub fn sorted_entries(entries: &[BrowseEntry], key: SortKey) -> Vec<BrowseEntry> {
    let mut head: Vec<BrowseEntry> = Vec::new();
    let mut tracks: Vec<BrowseEntry> = Vec::new();
    for e in entries {
        if matches!(e.kind, crate::scan::BrowseKind::Track) {
            tracks.push(e.clone());
        } else {
            head.push(e.clone());
        }
    }
    tracks.sort_by(|a, b| cmp_track(a, b, key));
    head.extend(tracks);
    head
}

fn cmp_track(a: &BrowseEntry, b: &BrowseEntry, key: SortKey) -> std::cmp::Ordering {
    let ma = a.meta.as_ref();
    let mb = b.meta.as_ref();
    match key {
        SortKey::Name => a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()),
        SortKey::Artist => {
            let aa = ma.map(|m| m.display_artist().to_ascii_lowercase());
            let bb = mb.map(|m| m.display_artist().to_ascii_lowercase());
            aa.cmp(&bb).then_with(|| a.name.cmp(&b.name))
        }
        SortKey::Bpm => {
            let ba = ma.and_then(|m| m.bpm).unwrap_or(f32::MAX);
            let bb = mb.and_then(|m| m.bpm).unwrap_or(f32::MAX);
            ba.partial_cmp(&bb)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.name.cmp(&b.name))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meta::TrackMeta;
    use crate::scan::{BrowseEntry, BrowseKind};
    use std::path::PathBuf;

    fn track(name: &str, artist: &str, bpm: Option<f32>) -> BrowseEntry {
        let path = PathBuf::from(name);
        let mut meta = TrackMeta::from_path(&path);
        meta.title = Some(name.into());
        meta.artist = Some(artist.into());
        meta.bpm = bpm;
        BrowseEntry {
            kind: BrowseKind::Track,
            path,
            name: name.into(),
            meta: Some(meta),
        }
    }

    #[test]
    fn sort_by_artist_keeps_dirs_first() {
        let entries = vec![
            BrowseEntry {
                kind: BrowseKind::Parent,
                path: PathBuf::from(".."),
                name: "..".into(),
                meta: None,
            },
            track("z_track", "moe", None),
            track("a_track", "ann", None),
        ];
        let sorted = sorted_entries(&entries, SortKey::Artist);
        assert_eq!(sorted[0].kind, BrowseKind::Parent);
        assert_eq!(sorted[1].name, "a_track");
        assert_eq!(sorted[2].name, "z_track");
    }
}