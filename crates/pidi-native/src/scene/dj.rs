use super::*;
use super::helpers::*;
use super::library::BrowserView;

pub(crate) fn draw_dj(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let status = &model.status.dj;
    if let Some(deck) = model.dj.picker {
        dj::draw_dj_picker(scene, model, deck as usize);
    } else {
        for deck in 0..2 {
            dj::draw_dj_deck(scene, model, deck);
        }
        for index in 0..Layout::DJ_SLIDER_COUNT {
            let value = model.dj.shown_slider(status, index);
            let label = crate::dj::slider_label(index, value);
            let (color, bipolar) = match jambox_core::DJ_KNOB_PARAMS[index] {
                jambox_core::DjParam::Crossfader => (0x98971a, Some(0.5)),
                jambox_core::DjParam::Master => (0x98971a, None),
                jambox_core::DjParam::Level(d) => (crate::dj::deck_color(d as usize), None),
                jambox_core::DjParam::Filter(d) | jambox_core::DjParam::Tempo(d) => {
                    (crate::dj::deck_color(d as usize), Some(0.5))
                }
            };
            helpers::draw_row_slider(
                scene,
                layout.dj_slider(index),
                &label,
                value.clamp(0.0, 1.0),
                color,
                bipolar,
            );
        }
    }
    for index in 0..8 {
        let Some((deck, button)) = jambox_core::dj_grid_cell(index) else {
            continue;
        };
        let deck = deck as usize;
        let st = &status.decks[deck];
        let cell = layout.dj_pad_cell(index);
        let base = match button {
            jambox_core::DjButton::Play if st.playing => 0x689d6a,
            jambox_core::DjButton::Play => 0x3a5040,
            jambox_core::DjButton::Cue | jambox_core::DjButton::Sync if st.loop_active => 0x7c6f64,
            jambox_core::DjButton::Cue => 0x504945,
            jambox_core::DjButton::Sync if st.synced => 0x076678,
            jambox_core::DjButton::Sync => 0x3c3836,
            jambox_core::DjButton::Loop if st.loop_capturing => 0xd79921,
            jambox_core::DjButton::Loop if st.loop_active => 0xb57614,
            jambox_core::DjButton::Loop => 0x3c3836,
        };
        let browse = model
            .dj
            .picker
            .and_then(|_| crate::dj::BrowseAction::for_cell(index));
        let (base, strip, label) = match (browse, model.dj.picker) {
            (Some(action), Some(target)) => {
                let target = target as usize;
                let base = match action {
                    crate::dj::BrowseAction::Load => crate::dj::deck_color(target),
                    crate::dj::BrowseAction::Preview if model.library.previewing() => 0xd79921,
                    crate::dj::BrowseAction::Cancel => 0x7c3a32,
                    crate::dj::BrowseAction::Preview | crate::dj::BrowseAction::Sort => 0x504945,
                    _ => 0x3d4f6a,
                };
                let label = action.label(target, model.library.previewing());
                (base, crate::dj::deck_color(target), label)
            }
            _ => (
                base,
                crate::dj::deck_color(deck),
                crate::dj::pad_label(st, deck, button),
            ),
        };
        let lit = model.dj.pad_flash[index] > 0 || model.dj.pad_held[index];
        scene.fill_rect(cell, if lit { lighten(base, 0x30) } else { base });
        scene.fill_rect(
            Rect {
                h: 4,
                ..cell
            },
            strip,
        );
        scene.text_centered(cell, &label, 0xffffff, 2);
    }
}
pub(crate) const DJ_SCRUB_NEEDLE: u32 = 0x8ec07c;
pub(crate) fn draw_dj_deck(scene: &mut Scene, model: &NativeModel, deck: usize) {
    let layout = model.layout;
    let st = &model.status.dj.decks[deck];
    let info = model.dj.deck_info(deck);
    let color = crate::dj::deck_color(deck);
    scene.fill_rect(layout.dj_deck_strip(deck), 0x1c1c28);

    let load = layout.dj_load_btn(deck);
    let load_fill = if model.dj.load_pending(deck) {
        lighten(color, 0x30)
    } else {
        color
    };
    scene.fill_rect(load, load_fill);
    let letter = crate::dj::deck_letter(deck).to_string();
    scene.text_centered(
        Rect {
            h: 48,
            ..load
        },
        &letter,
        0xffffff,
        4,
    );
    scene.text_centered(
        Rect {
            y: load.y + 50,
            h: load.h - 52,
            ..load
        },
        "LOAD",
        0xffffff,
        2,
    );

    let (title, title_color) = match info {
        Some(i) if i.loading => (format!("LOADING {}", i.title), 0xfabd2f),
        Some(i) if !i.error.is_empty() => (format!("ERROR {}", i.error), 0xfb4934),
        Some(i) if st.loaded && !i.title.is_empty() => (i.title.clone(), 0xfbf1c7),
        _ if st.loaded => ("(untitled)".to_string(), 0xfbf1c7),
        _ => ("EMPTY: TAP LOAD".to_string(), 0x928374),
    };
    text_in(scene, layout.dj_title_rect(deck), &title, title_color, 2);
    let loading = info.is_some_and(|i| i.loading);
    let bpm = if loading || (st.loaded && st.bpm <= 0.0) {
        // Still analysing, or analysis found no pulse: never a made-up number.
        "-- BPM".to_string()
    } else if !st.loaded {
        String::new()
    } else if st.track_bpm > 0.0 {
        // Playing tempo, then the track's own: "120.0 (107.0)".
        format!("{:.1} ({:.1})", st.bpm, st.track_bpm)
    } else {
        format!("{:.1} BPM", st.bpm)
    };
    let live_color = if st.synced { 0x83a598 } else { 0xebdbb2 };
    if !bpm.is_empty() {
        text_right(scene, layout.dj_bpm_rect(deck), &bpm, live_color, 2);
    }
    if st.loaded {
        let pct = crate::dj::tempo_slider_index(deck)
            .map(|index| model.dj.shown_slider(&model.status.dj, index))
            .map(|unit| (jambox_core::tempo_ratio_unclamped(unit as f64) - 1.0) * 100.0)
            .unwrap_or(0.0);
        let color = if pct.abs() < 0.05 && !st.synced {
            0x928374
        } else {
            live_color
        };
        text_right(scene, layout.dj_tempo_rect(deck), &format!("{pct:+.1}%"), color, 2);
    }

    let wave = layout.dj_overview_rect(deck);
    scene.fill_rect(wave, 0x14141c);
    let dur = st.duration_sec.max(info.map(|i| i.duration_sec).unwrap_or(0.0));
    let x_of = |sec: f32| -> i32 {
        if dur <= 0.0 {
            wave.x
        } else {
            wave.x + ((sec / dur).clamp(0.0, 1.0) * (wave.w - 1) as f32) as i32
        }
    };
    if st.loop_active && st.loop_end_sec > st.loop_start_sec {
        let x0 = x_of(st.loop_start_sec);
        let x1 = x_of(st.loop_end_sec).max(x0 + 2);
        scene.fill_rect(
            Rect {
                x: x0,
                y: wave.y,
                w: x1 - x0,
                h: wave.h,
            },
            0x3c3020,
        );
    }
    let shown_sec = model.dj.shown_position(&model.status.dj, deck) * dur;
    let scrub_sec = model.dj.scrub_target(deck).map(|pos| pos * dur);
    let play_x = x_of(shown_sec);
    if let Some(overview) = info.map(|i| &i.overview).filter(|o| !o.is_empty()) {
        let mid = wave.y + wave.h / 2;
        let mut x = 0;
        while x < wave.w {
            let bin = (x as usize * overview.len()) / wave.w.max(1) as usize;
            let v = overview[bin.min(overview.len() - 1)] as i32;
            let h = (v * (wave.h - 2) / 255).max(1);
            let past = wave.x + x < play_x;
            scene.fill_rect(
                Rect {
                    x: wave.x + x,
                    y: mid - h / 2,
                    w: 2,
                    h,
                },
                if past { color } else { 0x665c54 },
            );
            x += 2;
        }
    }
    if st.loaded {
        let cue_x = x_of(st.cue_sec);
        scene.fill_rect(
            Rect {
                x: cue_x,
                y: wave.y,
                w: 2,
                h: wave.h,
            },
            0xfabd2f,
        );
        scene.fill_rect(
            Rect {
                x: play_x.min(wave.x + wave.w - 2),
                y: wave.y,
                w: 2,
                h: wave.h,
            },
            0xffffff,
        );
        if let Some(sec) = scrub_sec {
            scene.fill_rect(
                Rect {
                    x: x_of(sec).saturating_sub(1).clamp(wave.x, wave.x + wave.w - 4),
                    y: wave.y,
                    w: 4,
                    h: wave.h,
                },
                DJ_SCRUB_NEEDLE,
            );
        }
    }

    let beat_now = if st.loaded && st.bpm > 0.0 {
        Some((st.beat.floor() as i64).rem_euclid(4) as usize)
    } else {
        None
    };
    for beat in 0..4 {
        let fill = match beat_now {
            Some(b) if b == beat && beat == 0 => lighten(color, 0x40),
            Some(b) if b == beat => color,
            _ => 0x303040,
        };
        scene.fill_rect(layout.dj_beat_cell(deck, beat), fill);
    }
    if st.loaded {
        if let Some(sec) = scrub_sec {
            let time = format!(
                "SEEK {}/{}",
                crate::dj::clock(sec),
                crate::dj::clock(dur)
            );
            text_in(scene, layout.dj_time_rect(deck), &time, DJ_SCRUB_NEEDLE, 2);
        } else {
            let mut time = format!(
                "{}/{}",
                crate::dj::clock(shown_sec),
                crate::dj::clock(dur)
            );
            if st.cue_sec > 0.0 {
                time.push_str(&format!("  CUE {}", crate::dj::clock(st.cue_sec)));
            }
            text_in(scene, layout.dj_time_rect(deck), &time, 0xebdbb2, 2);
        }
    }

    let chip = layout.dj_loop_chip(deck);
    let length = if st.loop_active {
        crate::dj::loop_length_label(st)
    } else {
        jambox_core::loop_label(model.dj.loop_base(&model.status.dj, deck)).to_string()
    };
    let chip_fill = if st.loop_capturing {
        0xd79921
    } else if st.loop_active {
        0xb57614
    } else {
        0x303040
    };
    scene.fill_rect(chip, chip_fill);
    let chip_label = format!("LOOP {length}");
    scene.text_centered(chip, &chip_label, 0xffffff, 2);
}
pub(crate) const DJ_DECK_COL: crate::browser::Column = crate::browser::Column::new(
    "DECK",
    crate::browser::ColWidth::Fixed(64),
    crate::browser::Align::Right,
);
pub(crate) fn draw_dj_picker(scene: &mut Scene, model: &NativeModel, deck: usize) {
    use crate::browser::{ARTIST, LENGTH, TITLE};
    let lib = &model.library;
    let other = crate::dj::deck_letter(1 - deck.min(1));
    let view = BrowserView {
        layout: model.layout.dj_browser(),
        title: Some((
            format!(
                "LOAD DECK {}  {} TRACKS",
                crate::dj::deck_letter(deck),
                lib.entries.len()
            ),
            crate::dj::deck_color(deck) | 0x404040,
        )),
        bar_button: Some(format!("TO DECK {other}")),
        columns: &[ARTIST, TITLE, LENGTH, DJ_DECK_COL],
        len: lib.entries.len(),
        selected: lib.selected,
        empty: "No tracks yet: copy some in LIBRARY",
    };
    let loaded: [String; 2] = [0, 1].map(|d| {
        model
            .dj
            .deck_info(d)
            .map(|i| i.path.clone())
            .unwrap_or_default()
    });
    let on_deck = |idx: usize| {
        let path = lib.entries[idx].path.to_string_lossy();
        let on: Vec<char> = (0..2)
            .filter(|&d| !loaded[d].is_empty() && loaded[d] == path)
            .map(crate::dj::deck_letter)
            .collect();
        match on.as_slice() {
            [] => String::new(),
            [d] => format!("ON {d}"),
            _ => "A+B".into(),
        }
    };
    helpers::draw_browser(
        scene,
        &view,
        |idx| {
            let (artist, title, length) = lib.row_columns(idx);
            vec![
                (artist, 0xd5c4a1),
                (title, 0xfbf1c7),
                (length, 0xd5c4a1),
                (on_deck(idx), 0x8ec07c),
            ]
        },
        |_, selected| browser_fill(selected),
    );
}
