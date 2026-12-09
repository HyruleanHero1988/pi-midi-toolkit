use super::*;
use super::helpers::*;
use super::library::BrowserView;

pub(crate) const SONG_NAME: crate::browser::Column = crate::browser::Column::new(
    "NAME",
    crate::browser::ColWidth::Flex,
    crate::browser::Align::Left,
);
pub(crate) const SONG_BPM: crate::browser::Column = crate::browser::Column::new(
    "BPM",
    crate::browser::ColWidth::Fixed(64),
    crate::browser::Align::Right,
);
pub(crate) fn draw_songs(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let view = BrowserView {
        layout: layout.song_browser(),
        title: Some((format!("SONGS  {} FILES", model.song_files.len()), 0xfbf1c7)),
        bar_button: None,
        columns: &[SONG_NAME, SONG_BPM],
        len: model.song_files.len(),
        selected: model.song_selected,
        empty: "No songs yet: SAVE SEQ or add .mid files",
    };
    helpers::draw_browser(
        scene,
        &view,
        |idx| {
            let name = model.song_files[idx]
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("?")
                .to_string();
            let bpm = model
                .song_bpms
                .get(idx)
                .copied()
                .flatten()
                .map(|b| format!("{b:.0}"))
                .unwrap_or_default();
            vec![(name, 0xfbf1c7), (bpm, 0xd5c4a1)]
        },
        |_, selected| browser_fill(selected),
    );
    scene.fill_rect(
        layout.song_play,
        if model.song_playing {
            0x689d6a
        } else {
            0x3a5040
        },
    );
    scene.text_centered(layout.song_play, "PLAY", 0xffffff, 2);
    scene.fill_rect(layout.song_stop, 0x3c3836);
    scene.text_centered(layout.song_stop, "STOP", 0xffffff, 2);
    scene.fill_rect(
        layout.song_loop,
        if model.song_loop { 0x458588 } else { 0x282838 },
    );
    scene.text_centered(layout.song_loop, "LOOP", 0xffffff, 2);
    scene.fill_rect(layout.song_delete, 0x9d0006);
    scene.text_centered(layout.song_delete, "DEL", 0xffffff, 2);
    scene.fill_rect(layout.song_bpm_down, 0x282838);
    scene.text_centered(layout.song_bpm_down, "BPM-", 0xffffff, 2);
    scene.fill_rect(layout.song_bpm_up, 0x282838);
    scene.text_centered(layout.song_bpm_up, "BPM+", 0xffffff, 2);
    scene.fill_rect(
        layout.song_viz,
        if model.song_viz_open {
            0x689d6a
        } else {
            0x3d4f6a
        },
    );
    scene.text_centered(layout.song_viz, "VIZ", 0xffffff, 2);
    scene.fill_rect(layout.song_save_seq, 0x458588);
    scene.text_centered(layout.song_save_seq, "SAVE SEQ", 0xffffff, 2);
    scene.fill_rect(layout.song_out, model.song_out.color());
    scene.text_centered(layout.song_out, model.song_out.short_label(), 0xffffff, 2);
}
pub(crate) fn draw_song_viz(scene: &mut Scene, model: &NativeModel) {
    scene.clear = 0x07080f;
    scene.fill(0.0, 0.0, SCREEN_W as f32, SCREEN_H as f32, 0x07080f);

    let title = Layout::song_viz_title();
    let name = if model.song_viz_name().is_empty() {
        "midi"
    } else {
        model.song_viz_name()
    };
    let name = clip_text(name, title.w - 8, 1);
    scene.text(title.x + 4, title.y + 16, &name, 0xfbf1c7);

    scene.fill_rect(
        Layout::song_viz_play(),
        if model.song_playing {
            0x689d6a
        } else {
            0x3a5040
        },
    );
    scene.text_centered(Layout::song_viz_play(), "PLAY", 0xffffff, 2);
    scene.fill_rect(Layout::song_viz_stop(), 0x3c3836);
    scene.text_centered(Layout::song_viz_stop(), "STOP", 0xffffff, 2);
    scene.fill_rect(Layout::song_viz_close(), 0x9d0006);
    scene.text_centered(Layout::song_viz_close(), "CLOSE", 0xffffff, 2);

    let notes = model.song_viz_notes();
    let length = model.song_viz_length().max(1);
    let playhead = model.song_playhead_tick();
    songs::draw_song_overview(scene, notes, length, playhead, model.song_loop);
    songs::draw_song_fall(
        scene,
        notes,
        length,
        playhead,
        model.song_playing,
        model.song_loop,
    );
}
pub(crate) fn draw_song_overview(
    scene: &mut Scene,
    notes: &[song_viz::VizNote],
    length: u32,
    playhead: u32,
    looping: bool,
) {
    let bar = Layout::song_viz_overview();
    scene.fill_rect(bar, 0x12141f);
    if notes.is_empty() {
        return;
    }
    let pitched: Vec<&song_viz::VizNote> = song_viz::pitched_notes(notes).collect();
    let drums: Vec<&song_viz::VizNote> = notes.iter().filter(|n| n.is_drum()).collect();
    let w = bar.w.max(1) as f32;
    let split = if drums.is_empty() {
        bar.h as f32
    } else {
        (bar.h as f32 * 0.62).max(8.0)
    };
    if !pitched.is_empty() {
        let (lo, hi) = song_viz::pitched_range(notes);
        let span = (hi - lo).max(1) as f32;
        for note in pitched {
            let x0 = bar.x as f32 + (note.start as f32 / length as f32) * w;
            let x1 = bar.x as f32 + (note.end.min(length) as f32 / length as f32) * w;
            let y = bar.y as f32
                + (1.0 - (note.note.saturating_sub(lo) as f32 + 0.5) / span) * (split - 1.0);
            scene.fill(
                x0,
                y,
                (x1 - x0).max(1.0),
                1.5,
                song_viz::note_color(note, false),
            );
        }
    }
    if !drums.is_empty() {
        let pitches = song_viz::drum_pitches(notes);
        let n = pitches.len().max(1) as f32;
        let band_y = bar.y as f32 + split;
        let band_h = (bar.h as f32 - split).max(3.0);
        for note in drums {
            let Some(idx) = pitches.iter().position(|&p| p == note.note) else {
                continue;
            };
            let x0 = bar.x as f32 + (note.start as f32 / length as f32) * w;
            let x1 = bar.x as f32 + (note.end.min(length) as f32 / length as f32) * w;
            let y = band_y + (idx as f32 + 0.2) / n * band_h;
            scene.fill(x0, y, (x1 - x0).max(1.0), 1.5, 0xd79921);
        }
    }
    songs::draw_song_overview_window(scene, bar, playhead, length, looping);
}
pub(crate) fn draw_song_overview_window(
    scene: &mut Scene,
    bar: crate::layout::Rect,
    playhead: u32,
    length: u32,
    looping: bool,
) {
    const FRAME: u32 = 0xfbf1c7;
    for (start, end) in song_viz::overview_window(playhead, length, looping) {
        if end <= start {
            continue;
        }
        let (x0, x1) = song_viz::overview_span_x(start, end, length, bar);
        let y = bar.y as f32;
        let h = bar.h as f32;
        let w = (x1 - x0).max(3.0);
        scene.fill(x0, y, w, 2.0, FRAME);
        scene.fill(x0, y + h - 2.0, w, 2.0, FRAME);
        scene.fill(x0, y, 2.0, h, FRAME);
        scene.fill(x1 - 2.0, y, 2.0, h, FRAME);
    }
}
pub(crate) fn draw_song_fall(
    scene: &mut Scene,
    notes: &[song_viz::VizNote],
    length: u32,
    playhead: u32,
    playing: bool,
    looping: bool,
) {
    let drums = song_viz::drum_pitches(notes);
    let n_drums = drums.len();
    let fall = Layout::song_viz_fall(n_drums);
    let piano = Layout::song_viz_piano(n_drums);
    let drum_lane = Layout::song_viz_drums(n_drums);
    let drum_pads = Layout::song_viz_drum_pads(n_drums);
    let (lo, hi) = song_viz::pitched_range(notes);
    let hit_y = piano.y as f32;
    let ppt = song_viz::fall_pixels_per_tick(fall);
    let ahead = song_viz::fall_ahead_ticks();
    let win_hi = playhead.saturating_add(ahead);

    scene.fill_rect(fall, 0x0c0e18);
    if n_drums > 0 {
        scene.fill_rect(drum_lane, 0x101218);
    }
    if notes.is_empty() {
        scene.text_centered(fall, "no notes in this file", 0x7c6f64, 2);
        return;
    }

    // Piano: white keys first, then black.
    for n in lo..=hi {
        if song_viz::key_is_black(n) {
            continue;
        }
        let key = song_viz::white_key_rect(n, lo, hi, piano);
        let sounding = notes.iter().find(|note| {
            playing && !note.is_drum() && note.note == n && note.sounding_at(playhead)
        });
        scene.fill_rect(
            key,
            sounding
                .map(|note| song_viz::note_color(note, true))
                .unwrap_or(0xe8e0d0),
        );
        scene.fill(
            key.x as f32,
            (key.y + key.h - 2) as f32,
            key.w as f32,
            2.0,
            0xc0b8a8,
        );
        // Lane guide into the fall field.
        scene.fill(
            key.x as f32 + key.w as f32 - 1.0,
            fall.y as f32,
            1.0,
            fall.h as f32,
            0x161820,
        );
    }
    for n in lo..=hi {
        let Some(key) = song_viz::black_key_rect(n, lo, hi, piano) else {
            continue;
        };
        let sounding = notes.iter().find(|note| {
            playing && !note.is_drum() && note.note == n && note.sounding_at(playhead)
        });
        scene.fill_rect(
            key,
            sounding
                .map(|note| song_viz::note_color(note, true))
                .unwrap_or(0x1d2021),
        );
    }

    for (i, pitch) in drums.iter().enumerate() {
        let col = song_viz::drum_column(i, n_drums, drum_lane);
        let pad = song_viz::drum_column(i, n_drums, drum_pads);
        let lit = playing
            && notes
                .iter()
                .any(|n| n.is_drum() && n.note == *pitch && n.sounding_at(playhead));
        scene.fill(
            col.x as f32 + col.w as f32 - 1.0,
            col.y as f32,
            1.0,
            col.h as f32,
            0x1a1c24,
        );
        scene.fill_rect(pad, if lit { 0xfe8019 } else { 0x282838 });
        scene.text_centered(pad, song_viz::drum_label(*pitch), 0xfbf1c7, 2);
    }

    let draw_note = |scene: &mut Scene, note: &song_viz::VizNote, start: i64, end: i64| {
        if end <= playhead as i64 || start >= win_hi as i64 {
            if !(playing && note.sounding_at(playhead) && start <= playhead as i64) {
                return;
            }
        }
        let y_attack = song_viz::tick_y(start, playhead as i64, hit_y, ppt);
        let y_release = song_viz::tick_y(end, playhead as i64, hit_y, ppt);
        let top = y_release.min(y_attack).max(fall.y as f32);
        let bot = y_release.max(y_attack).min(hit_y);
        let nh = bot - top;
        if nh < 1.5 {
            return;
        }
        let color = song_viz::note_color(note, false);
        if note.is_drum() {
            let Some(idx) = drums.iter().position(|&p| p == note.note) else {
                return;
            };
            let col = song_viz::drum_column(idx, n_drums, drum_lane);
            let x = col.x as f32 + 2.0;
            let nw = (col.w as f32 - 4.0).max(4.0);
            scene.fill(x, top, nw, nh, color);
            return;
        }
        if note.note < lo || note.note > hi {
            return;
        }
        let (x, nw) = if song_viz::key_is_black(note.note) {
            let Some(key) = song_viz::black_key_rect(note.note, lo, hi, piano) else {
                return;
            };
            (key.x as f32, key.w as f32)
        } else {
            let key = song_viz::white_key_rect(note.note, lo, hi, piano);
            (key.x as f32 + 1.0, (key.w as f32 - 2.0).max(3.0))
        };
        scene.fill(x, top, nw, nh, color);
    };

    for note in notes {
        draw_note(scene, note, note.start as i64, note.end as i64);
        if looping && playing {
            draw_note(
                scene,
                note,
                note.start as i64 + length as i64,
                note.end as i64 + length as i64,
            );
        }
    }

    if !playing {
        scene.text(fall.x + 12, fall.y + 12, "press PLAY", 0x7c6f64);
    }
}
