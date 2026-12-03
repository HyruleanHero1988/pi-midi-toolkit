//! Dump one PPM per mode for host UI review.
//! Official docs captures: `./scripts/capture-pidi-docs.sh` (example dump_docs).
//!
//! `cargo run -p pidi-native --example dump_ui --no-default-features`

use std::path::PathBuf;

use pidi_native::client::Outbox;
use pidi_native::font::FontStyle;
use pidi_native::kaoss_ui::{self, KaossPicker};
use pidi_native::mode::UiMode;
use pidi_native::model::NativeModel;
use pidi_native::render::{self, Frame};

fn fill_demo_stereo(model: &mut NativeModel) {
    let n = model.wave_left.len();
    for i in 0..n {
        let t = i as f32 / n as f32;
        model.wave_left[i] = ((t * std::f32::consts::TAU).sin() * 0.7 * 32767.0) as i16;
        model.wave_right[i] = ((t * std::f32::consts::TAU + 1.2).sin() * 0.55 * 32767.0) as i16;
    }
}

fn dump(model: &NativeModel, path: PathBuf) {
    let mut frame = Frame::new();
    render::draw(&mut frame, model);
    frame.write_ppm(&path).expect("write ppm");
    println!("wrote {}", path.display());
}

fn load_fm_patch(model: &mut NativeModel, outbox: &mut Outbox, index: usize) {
    let open = model.layout.fm_patch_button();
    model.finger_down(1, open.x + 8, open.y + 8, outbox);
    model.finger_up(1, outbox);
    let grid = model.layout.fm_patch_grid(jambox_core::FM_RECIPE_COUNT);
    let cell = grid.cell_rect(index, 0);
    model.finger_down(1, cell.x + 8, cell.y + 8, outbox);
    model.finger_up(1, outbox);
    let done = model.layout.fm_patch_done();
    model.finger_down(1, done.x + 8, done.y + 8, outbox);
    model.finger_up(1, outbox);
}

fn main() {
    let out = PathBuf::from("tmp_ui_shots");
    let _ = std::fs::create_dir_all(&out);

    let modes = [
        ("home", UiMode::Home),
        ("synth", UiMode::Synth),
        ("drums", UiMode::Drums),
        ("seq", UiMode::Seq),
        ("pads", UiMode::Pads),
        ("kaoss", UiMode::Kaoss),
        ("chords", UiMode::Chords),
        ("arp", UiMode::Arp),
        ("songs", UiMode::Songs),
        ("presets", UiMode::Presets),
        ("fm", UiMode::Fm),
        ("fx", UiMode::Fx),
        ("effects", UiMode::Effects),
        ("mix", UiMode::Mix),
        ("settings", UiMode::Settings),
        ("log", UiMode::Log),
        ("map", UiMode::Map),
        ("ports", UiMode::Ports),
    ];
    for (name, mode) in modes {
        let mut model = NativeModel::new();
        let mut ob = Outbox::new();
        model.set_mode(mode);
        if matches!(mode, UiMode::Synth | UiMode::Fm) {
            fill_demo_stereo(&mut model);
        }
        model.tick(1.0 / 60.0, &mut ob);
        dump(&model, out.join(format!("{name}.ppm")));
    }

    {
        let mut model = NativeModel::new();
        let mut ob = Outbox::new();
        model.set_mode(UiMode::Seq);
        model.seq.cue_beep = true;
        model.seq.status = "BEEP on — sine marks loop start".into();
        model.tick(1.0 / 60.0, &mut ob);
        dump(&model, out.join("seq_beep_on.ppm"));
    }

    // Smooth font smoke dumps (home + settings are densest labels).
    for (name, mode) in [
        ("home", UiMode::Home),
        ("settings", UiMode::Settings),
        ("synth", UiMode::Synth),
    ] {
        let mut model = NativeModel::new();
        model.font_style = FontStyle::Smooth;
        let mut ob = Outbox::new();
        model.set_mode(mode);
        if mode == UiMode::Synth {
            fill_demo_stereo(&mut model);
        }
        model.tick(1.0 / 60.0, &mut ob);
        dump(&model, out.join(format!("{name}_smooth.ppm")));
    }

    {
        let mut model = NativeModel::new();
        let mut ob = Outbox::new();
        model.set_mode(UiMode::Kaoss);
        let b = model.layout.kaoss_settings_btn;
        model.finger_down(1, b.x + 4, b.y + 4, &mut ob);
        model.finger_up(1, &mut ob);
        model.tick(1.0 / 60.0, &mut ob);
        dump(&model, out.join("kaoss_settings.ppm"));
    }
    {
        let mut model = NativeModel::new();
        let mut ob = Outbox::new();
        model.set_mode(UiMode::Synth);
        fill_demo_stereo(&mut model);
        let b = model.layout.synth_vib;
        model.finger_down(1, b.x + 4, b.y + 4, &mut ob);
        model.finger_up(1, &mut ob);
        model.tick(1.0 / 60.0, &mut ob);
        dump(&model, out.join("synth_vib.ppm"));
    }
    {
        let mut model = NativeModel::new();
        let mut ob = Outbox::new();
        model.set_mode(UiMode::Home);
        let p = model.layout.nav_power();
        model.finger_down(1, p.x + 4, p.y + 4, &mut ob);
        model.finger_up(1, &mut ob);
        model.tick(1.0 / 60.0, &mut ob);
        dump(&model, out.join("power_menu.ppm"));
    }
    {
        let mut model = NativeModel::new();
        let mut ob = Outbox::new();
        model.set_mode(UiMode::Fm);
        fill_demo_stereo(&mut model);
        model.tick(1.0 / 60.0, &mut ob);
        load_fm_patch(&mut model, &mut ob, 7);
        model.tick(1.0 / 60.0, &mut ob);
        dump(&model, out.join("fm_growl.ppm"));

        for (name, index) in [("fm_ep", 1), ("fm_brass", 3), ("fm_organ", 5)] {
            let mut rec = NativeModel::new();
            let mut ob2 = Outbox::new();
            rec.set_mode(UiMode::Fm);
            fill_demo_stereo(&mut rec);
            rec.tick(1.0 / 60.0, &mut ob2);
            load_fm_patch(&mut rec, &mut ob2, index);
            rec.tick(1.0 / 60.0, &mut ob2);
            dump(&rec, out.join(format!("{name}.ppm")));
        }

        let (ax, ay) = model.layout.fm_op_center(1);
        let (dx, dy) = model.layout.fm_op_center(3);
        model.finger_down(2, ax, ay, &mut ob);
        model.finger_move(2, (ax + dx) / 2, (ay + dy) / 2, &mut ob);
        model.tick(1.0 / 60.0, &mut ob);
        dump(&model, out.join("fm_draw.ppm"));
        model.finger_up(2, &mut ob);
    }
    {
        let mut model = NativeModel::new();
        let mut ob = Outbox::new();
        model.set_mode(UiMode::Drums);
        model.tick(1.0 / 60.0, &mut ob);
        let b = model.layout.kit_wave;
        model.finger_down(1, b.x + 4, b.y + 4, &mut ob);
        model.finger_up(1, &mut ob);
        model.tick(1.0 / 60.0, &mut ob);
        dump(&model, out.join("drums_wave.ppm"));
    }
    {
        let mut model = NativeModel::new();
        let mut ob = Outbox::new();
        model.set_mode(UiMode::Drums);
        model.tick(1.0 / 60.0, &mut ob);
        let b = model.layout.kit_note_repeat;
        model.finger_down(1, b.x + 4, b.y + 4, &mut ob);
        model.finger_up(1, &mut ob);
        model.tick(1.0 / 60.0, &mut ob);
        dump(&model, out.join("drums_repeat.ppm"));
    }
    {
        let mut model = NativeModel::new();
        let mut ob = Outbox::new();
        model.set_mode(UiMode::Kaoss);
        let b = model.layout.kaoss_scale;
        model.finger_down(1, b.x + 4, b.y + 4, &mut ob);
        model.finger_up(1, &mut ob);
        model.tick(1.0 / 60.0, &mut ob);
        dump(&model, out.join("kaoss_scale_picker.ppm"));
    }
    {
        let mut model = NativeModel::new();
        let mut ob = Outbox::new();
        model.set_mode(UiMode::Kaoss);
        model.kaoss_picker = Some(KaossPicker::Octave);
        model.kaoss_root_midi = 108;
        model.kaoss_octaves = 1;
        model.tick(1.0 / 60.0, &mut ob);
        dump(&model, out.join("kaoss_octave_picker.ppm"));
    }
    {
        let mut model = NativeModel::new();
        let mut ob = Outbox::new();
        model.set_mode(UiMode::Kaoss);
        model.kaoss_root_midi = 108;
        model.kaoss_octaves = 1;
        let pad = model.layout.kaoss;
        model.finger_down(1, pad.x + pad.w - 8, pad.y + pad.h / 2, &mut ob);
        model.tick(1.0 / 60.0, &mut ob);
        dump(&model, out.join("kaoss_c8_one_octave.ppm"));
        model.finger_up(1, &mut ob);
    }
    {
        let mut model = NativeModel::new();
        let mut ob = Outbox::new();
        model.set_mode(UiMode::Kaoss);
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "wah")
            .expect("wah");
        model.tick(1.0 / 60.0, &mut ob);
        let pad = model.layout.kaoss;
        model.finger_down(1, pad.x + pad.w / 2, pad.y + pad.h / 4, &mut ob);
        model.tick(1.0 / 60.0, &mut ob);
        dump(&model, out.join("kaoss_wah.ppm"));
        model.finger_up(1, &mut ob);
    }
    {
        let mut model = NativeModel::new();
        let mut ob = Outbox::new();
        model.set_mode(UiMode::Kaoss);
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "wah")
            .expect("wah");
        model.kaoss_picker = Some(KaossPicker::Program);
        model.kaoss_show_all = false;
        model.tick(1.0 / 60.0, &mut ob);
        dump(&model, out.join("kaoss_programs.ppm"));
    }
    {
        let mut model = NativeModel::new();
        let mut ob = Outbox::new();
        model.set_mode(UiMode::Kaoss);
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "sweep")
            .expect("sweep");
        model.tick(1.0 / 60.0, &mut ob);
        let pad = model.layout.kaoss;
        model.finger_down(1, pad.x + pad.w / 4, pad.y + pad.h / 2, &mut ob);
        model.tick(1.0 / 60.0, &mut ob);
        dump(&model, out.join("kaoss_sweep.ppm"));
        model.finger_up(1, &mut ob);
    }
    {
        let mut model = NativeModel::new();
        let mut ob = Outbox::new();
        model.set_mode(UiMode::Wave);
        fill_demo_stereo(&mut model);
        model.tick(1.0 / 60.0, &mut ob);
        dump(&model, out.join("wave_stereo.ppm"));
    }
    {
        let mut model = NativeModel::new();
        let mut ob = Outbox::new();
        model.set_mode(UiMode::Settings);
        let b = model.layout.settings_update;
        model.finger_down(1, b.x + 4, b.y + 4, &mut ob);
        model.finger_up(1, &mut ob);
        model.update_available = true;
        model.update_confirming = true;
        model.update_status = "Running: abc1234 (master)\n\n\
            This deploys new code from GitHub.\n\
            The screen stays on; the kiosk reloads itself when ready.\n\
            Phrases, songs, presets, and settings.json are kept.\n\
            Tap INSTALL NOW to continue, or CANCEL (CHECK)."
            .into();
        model.tick(1.0 / 60.0, &mut ob);
        dump(&model, out.join("update_confirm.ppm"));
    }
    {
        let mut model = NativeModel::new();
        let mut ob = Outbox::new();
        model.set_mode(UiMode::Settings);
        let b = model.layout.settings_update;
        model.finger_down(1, b.x + 4, b.y + 4, &mut ob);
        model.finger_up(1, &mut ob);
        model.update_status = "Installed master abc1234 (updated engines)\n\
            Reloading kiosk..."
            .into();
        model.tick(1.0 / 60.0, &mut ob);
        dump(&model, out.join("update_reloading.ppm"));
    }
}
