//! Core NativeModel behavior shared across UI modes.

use super::*;

impl NativeModel {
    pub(in crate::model) const SYNTH_PARAM_NAMES: [&'static str; 5] =
        ["morph", "tone", "level", "attack", "release"];
    pub(in crate::model) const SLIDER_JUMP: f32 = 0.40;
    pub(in crate::model) const SLIDER_DOUBLE_TAP: Duration = Duration::from_millis(300);
    pub(in crate::model) const FM_PARAM_NAMES: [&'static str; 4] =
        ["fm_clang", "fm_tail", "fm_bright", "fm_hit"];
    pub(in crate::model) const FM_PARAM_LABELS: [&'static str; 4] = ["RATIO", "OUT", "FOLD", "ENV"];
    pub(in crate::model) const FX_PARAM_NAMES: [&'static str; 6] = [
        "drive",
        "delay_mix",
        "reverb_mix",
        "flanger_mix",
        "chorus_mix",
        "phaser_mix",
    ];
    pub const FX_INSERT_LABELS: [&'static str; 6] =
        ["DRIVE", "DELAY", "REVERB", "FLANGE", "CHORUS", "PHASER"];
    pub(in crate::model) const DRUM_MACRO_NAMES: [&'static str; 5] = [
        "drum_tone",
        "drum_noise",
        "drum_pitch",
        "drum_decay",
        "drum_amp",
    ];
    pub(in crate::model) const DRUM_MACRO_LABELS: [&'static str; 5] =
        ["TONE", "SNAP", "PITCH", "DECAY", "LEVEL"];

    pub fn new() -> Self {
        let fm_patch = jambox_core::fm_recipe_patch(0);
        let out = Self {
            layout: Layout::new(),
            mode: UiMode::Home,
            drum_repeat: [RepeatDivisionChoice::Off; DRUM_MODEL_COUNT],
            status: StatusReply::default(),
            scope_min: [0; jambox_protocol::SCOPE_COLUMNS],
            scope_max: [0; jambox_protocol::SCOPE_COLUMNS],
            scope_live: true,
            wave_signals: crate::wave_viz::default_signals(),
            wave_sub_hz: crate::wave_viz::default_sub_hz(),
            wave_setup: false,
            wave_fullscreen: false,
            wave_left: [0; jambox_protocol::WAVE_VIZ_POINTS],
            wave_right: [0; jambox_protocol::WAVE_VIZ_POINTS],
            wave_sub: [0; jambox_protocol::WAVE_VIZ_POINTS],
            fps: 0.0,
            connected: false,
            frame: 0,
            bpm: 120.0,
            phrases: std::array::from_fn(|_| PhrasePad::default()),
            phrase_playing: [false; 16],
            pads_edit: false,
            home_edit: false,
            home_tile_order: crate::layout::default_home_tile_order(),
            pads_clear_armed: false,
            pads_mode_armed: false,
            pads_selected: 0,
            pads_recording: None,
            pad_rec_events: Vec::new(),
            pad_rec_started: None,
            pad_name_open: false,
            pad_name_buf: String::new(),
            seq_to_pad_armed: false,
            status_line: String::new(),
            synth_params: [0.5, 0.5, 0.8, 0.05, 0.3],
            env_decay: 0.35,
            env_sustain: 1.0,
            release_drift: 0.5,
            synth_width: 0.6,
            synth_slider_tap: None,
            fx_slider_tap: None,
            fm_slider_tap: None,
            env_slider_tap: None,
            wave_slider_tap: None,
            vibrato_always: 0.0,
            vibrato_depth: 0.5,
            vibrato_rate: 5.0,
            kaoss_vib_borrowed: false,
            kaoss_vib_saved_depth: 0.5,
            kaoss_vib_saved_rate: 5.0,
            kaoss_vib_saved_always: 0.0,
            wave_names: waves::list_wave_names(&waves::waves_dirs_from_env()),
            wave_bank: None,
            morph_a: 0,
            morph_b: 1,
            synth_pick_a: None,
            synth_vib_open: false,
            synth_pick_scroll: 0,
            home_scroll: 0,
            scroll_coast: None,
            synth_octave: 0,
            fm_recipe: 0,
            fm_selected: 3,
            fm_ops: fm_patch.ops,
            fm_matrix: fm_patch.matrix,
            fm_width: 0.0,
            fm_mono: false,
            fm_glide: 0.0,
            acid_mono: true,
            fm_params: [
                fm_patch.ops[3].ratio,
                fm_patch.ops[3].audio,
                fm_patch.ops[3].fold,
                fm_patch.ops[3].env,
            ],
            fm_user_live: false,
            melody_fm: false,
            melody_br: false,
            melody_space: false,
            melody_clipper: false,
            eng_engine: jambox_core::ClipperEngineId::Lofi as usize,
            eng_params: {
                let p = jambox_core::ClipperEngineId::Lofi.default_params();
                let mut u = [0.5f32; jambox_core::CLIPPER_PARAM_COUNT];
                for (i, v) in p.iter().enumerate() {
                    u[i] = *v as f32 / 127.0;
                }
                u
            },
            space: jambox_core::SpaceParams::default(),
            space_slider_tap: None,
            br_page: 0,
            br_preset: 0,
            br_params: Self::br_params_from_preset(0),
            br_slider_tap: None,
            fm_user_index: None,
            fm_patch_name: "BELL".into(),
            fm_patches: Vec::new(),
            fm_patches_open: false,
            fm_patch_scroll: 0,
            fm_name_open: false,
            fm_name_buf: String::new(),
            fm_user: None,
            fm_undo: Vec::new(),
            kaoss_picker_scroll: 0,
            log_scroll: 0,
            drum_macros: [DEFAULT_DRUM_MACROS; DRUM_MODEL_COUNT],
            drum_group_macros: DEFAULT_DRUM_MACROS,
            kit_selected: 4,
            kit_all_drums: false,
            kit_edit_open: false,
            kit_repeat_open: false,
            kit_wave: [0.0; KIT_WAVE_POINTS],
            kit_wave_dirty: true,
            kaoss_scale_index: jambox_core::DEFAULT_KAOSS_SCALE_INDEX,
            kaoss_key: 0,
            kaoss_root_midi: jambox_core::DEFAULT_ROOT_MIDI,
            kaoss_octaves: 2,
            kaoss_full: false,
            kaoss_full_exit_since: None,
            kaoss_hold: false,
            kaoss_fx_hold: false,
            kaoss_fx_spring: None,
            kaoss_fx_release: None,
            kaoss_delay_time: 0.0,
            kaoss_delay_fb: 0.0,
            kaoss_reverb_size: 0.0,
            kaoss_tone_lfo_amount: 0.0,
            kaoss_program: 0,
            kaoss_gate: 0,
            kaoss_show_all: false,
            kaoss_prog_filter: KaossProgramFilter::default(),
            kaoss_channel: 0,
            kaoss_settings_open: false,
            kaoss_settings_scroll: 0,
            kaoss_fx_target: session::KaossFxTarget::Voice,
            kaoss_color_picker_open: false,
            kaoss_bpm_open: false,
            kaoss_bpm_numpad: false,
            kaoss_bpm_digits: String::new(),
            kaoss_show_axis_labels: true,
            kaoss_show_grid_lines: true,
            kaoss_grid_width: 2,
            nav_stack: Vec::new(),
            nav_back_navigating: false,
            kaoss_gate_on: false,
            kaoss_gate_t0: None,
            kaoss_latched_xy: (0.5, 0.5),
            kaoss_touching: false,
            kaoss_picker: None,
            kaoss_hold_gesture: None,
            kaoss_gate_gesture: None,
            kaoss_bend_note_x: [None; MAX_FINGERS],
            seq: SeqModel::new(),
            preset_occupied: [false; 8],
            preset_selected: 0,
            song_files: Vec::new(),
            song_selected: 0,
            song_bpms: Vec::new(),
            browser_knob: Default::default(),
            browser_hold: None,
            knob_map_sent: "",
            library_btn_flash: [0; 8],
            library: crate::library::LibraryState::new(crate::paths::track_library_dir()),
            dj: crate::dj::DjUi::default(),
            song_playing: false,
            song_loop: false,
            song_viz_open: false,
            song_viz_notes: Vec::new(),
            song_viz_length: 0,
            song_viz_name: String::new(),
            song_origin: None,
            song_elapsed_ticks: 0.0,
            fx_bus: [0.0; 6],
            fx_voice: [0.0; 6],
            fx_seq: [0.0; 6],
            fx_flanger_rate: 0.35,
            fx_drum: [0.0; 6],
            fx_detail: [FxDetailParams::default(); 3],
            fx_target: FxEditTarget::Bus,
            fx_voice_scope: session::VoiceFxScope::Live,
            effects_edit: None,
            punch_amount: [0.0; Layout::PUNCH_PAD_COUNT],
            punch_armed: [false; Layout::PUNCH_PAD_COUNT],
            punch_locked: false,
            punch_grabbing: false,
            punch_source: 0,
            punch_bank: [[0.0; Layout::PUNCH_PAD_COUNT]; 3],
            punch_armed_bank: [[false; Layout::PUNCH_PAD_COUNT]; 3],
            punch_locked_bank: [false; 3],
            punch_grabbing_bank: [false; 3],
            punch_buffer_prio: jambox_core::PunchBufferPrio::TapeRptDrop,
            punch_rpt_mode: jambox_core::PunchRptMode::Refresh,
            punch_grid_mode: jambox_core::PunchGridMode::Beat,
            punch_pads_fx: true,
            punch_aftertouch: false,
            punch_aftertouch_pad: None,
            punch_dry: false,
            punch_history: true,
            kaoss_punch_link: None,
            kaoss_punch_strip_momentary: false,
            kaoss_prog_favs: kaoss_ui::default_prog_favs(),
            kaoss_destroy_punch_mask: 0,
            input_bypass: false,
            fx_settings_open: false,
            drum_level: 1.0,
            input_level: 0.0,
            sweep: 0.5,
            seq_level: 1.0,
            seq_drum_level: 1.0,
            seq_kaoss_level: 1.0,
            log_lines: Vec::new(),
            midi_in_filter: String::new(),
            midi_out_filter: String::new(),
            midi_in_connected: String::new(),
            midi_out_connected: String::new(),
            midi_inputs: Vec::new(),
            midi_outputs: Vec::new(),
            audio_out_filter: String::new(),
            audio_out_connected: String::new(),
            audio_outputs: Vec::new(),
            audio_in_filter: String::new(),
            audio_in_connected: String::new(),
            audio_inputs: Vec::new(),
            controller_profile: midi_core::ControllerProfile::mpk_mini(),
            last_midi_activity: String::new(),
            channel_map_bits: [0; 16],
            map_out_edit: None,
            pads_out: OutMode::Both,
            clip_quantize: ClipQuantize::Bar,
            song_out: OutMode::Both,
            kaoss_out: OutMode::Local,
            chords_out: OutMode::Both,
            arp: ArpUi::new(),
            chords_hold: true,
            chords_key: 0,
            chords_octave: 0,
            chords_arm: false,
            chords_current: Some(ChordSpec::new(0, chords::ChordQuality::Maj)),
            chords_fingered: Vec::new(),
            chords_palette: [None; PALETTE_SLOTS],
            chords_overlay: None,
            chords_held: [(None, 0, QualityRow::Maj); MAX_FINGERS],
            chords_block: [None; 4],
            chords_strum_note: None,
            chords_combo_grace: 0.0,
            font_style: FontStyle::Retro,
            power_menu_open: false,
            update_panel_open: false,
            update_status: String::new(),
            update_busy: false,
            update_available: false,
            update_confirming: false,
            update_job: None,
            update_job_kind: None,
            reload_ui_in: None,
            request_reexec: false,
            wifi_panel_open: false,
            wifi_busy: false,
            wifi_status: String::new(),
            wifi_networks: Vec::new(),
            wifi_scroll: 0,
            wifi_job: None,
            wifi_kb_open: false,
            wifi_kb_ssid: String::new(),
            wifi_kb_text: String::new(),
            wifi_kb_shift: false,
            wifi_kb_sym: false,
            wifi_kb_show: false,
            wifi_usb_on: true,
            wifi_usb_job: None,
            pending_scan_after_power: false,
            wifi_usb_hold: false,
            mode_before_power: UiMode::Kaoss,
            screensaver: screensaver::IdleWatch::new(screensaver::timeout_from_env()),
            panel_backlight: screensaver::PanelBacklight::new(),
            ui_shift: (0, 0),
            screensaver_elapsed: 0.0,
            screensaver_orbit: 0.0,
            kaoss_usb_notes: [None; MAX_FINGERS],
            kaoss_usb_hold: None,
            kaoss_cc_x_sent: None,
            kaoss_cc_y_sent: None,
            kaoss_cc_touch_sent: None,
            kaoss_gesture_cc: [None; 128],
            kaoss_gesture_pressure: None,
            kaoss_expr_bend: 0.0,
            kaoss_expr_phase: 0.0,
            kaoss_expr_vib: false,
            kaoss_expr_wheel: [8192; 16],
            midi_held: [0; 16],
            session_dirty: false,
            last_autosave: Instant::now(),
            kaoss_viz_style: crate::kaoss_viz::KaossVizStyle::Cells,
            kaoss_mono_color: 0,
            kaoss_glow_amp: 0.0,
            kaoss_glow: [crate::kaoss_viz::GlowTouch::idle(); MAX_FINGERS],
            kaoss_viz_time: 0.0,
            kaoss_trail: Vec::new(),
            kaoss_ripples: Vec::new(),
            cell_amp: [[0.0; LED_COLS]; LED_ROWS],
            fingers: [Finger::silent(); MAX_FINGERS],
            repeat_due: [None; MAX_FINGERS],
            next_gesture: 1,
            cells: [[0; LED_COLS]; LED_ROWS],
            phrases_loaded: false,
            session_loaded: false,
            host_rx: None,
            host_busy: None,
            throttle: crate::throttle::ThrottleState::default(),
            last_throttle_poll: Instant::now(),
            logged_undervolt: false,
            probe: false,
            power_warn: false,
            full_vel: true,
            scale_lock: 0,
            kaoss_y_bend: jambox_core::DEFAULT_Y_BEND_SEMIS,
            kaoss_y_vel: (jambox_core::DEFAULT_Y_VEL_MIN, jambox_core::DEFAULT_Y_VEL_MAX),
            settings_picker: None,
            settings_picker_scroll: 0,
            midi_panel_open: false,
            midi_assign_pick: 1,
            midi_stick_x: midi_core::MidiDest::default_for(midi_core::MidiSource::StickX),
            midi_stick_y: midi_core::MidiDest::default_for(midi_core::MidiSource::StickY),
            midi_stick_x_range: midi_core::StickRange::default_for(midi_core::MidiSource::StickX),
            midi_stick_y_range: midi_core::StickRange::default_for(midi_core::MidiSource::StickY),
            midi_aftertouch: midi_core::MidiDest::default_for(midi_core::MidiSource::Aftertouch),
            full_vel_profile_default: true,
            drum_repeat_lock: false,
            repeat_held: [0; DRUM_MODEL_COUNT],
            repeat_latched: [false; DRUM_MODEL_COUNT],
            repeat_capture_due: [None; DRUM_MODEL_COUNT],
            repeat_capture_note: [0; DRUM_MODEL_COUNT],
            probe_reconnects: 0,
            last_probe_write: Instant::now(),
            last_logged_xruns: 0,
            last_logged_drops: 0,
        };
        // Ensure ~/.local/share/pidi/{songs,phrases,…} exist on first boot.
        let _ = crate::paths::data_root();
        out
    }
    pub fn ensure_phrases_loaded(&mut self, outbox: &mut Outbox) {
        if self.phrases_loaded {
            return;
        }
        self.phrases_loaded = true;
        let dir = phrases::phrases_dir_from_env();
        self.phrases = phrases::load_bank(&dir, self.bpm);
        let mut n = 0usize;
        for slot in 0..16 {
            if self.phrases[slot].empty {
                outbox.clip_clear(slot as u8);
                continue;
            }
            n += 1;
            self.send_phrase_clip(slot, outbox);
        }
        self.status_line = format!("phrases {}/16 from {}", n, dir.display());
    }
    pub fn set_mode(&mut self, mode: UiMode) {
        self.power_menu_open = false;
        self.update_panel_open = false;
        self.update_job = None;
        self.update_job_kind = None;
        self.update_busy = false;
        self.update_confirming = false;
        self.midi_panel_open = false;
        self.settings_picker = None;
        self.settings_picker_scroll = 0;
        self.wifi_panel_open = false;
        self.wifi_kb_open = false;
        self.wifi_job = None;
        self.wifi_busy = false;
        self.mode = mode;
        self.status_line.clear();
        self.kaoss_picker = None;
        self.kaoss_picker_scroll = 0;
        self.sync_kaoss_prog_favs_layout();
        self.kaoss_settings_open = false;
        self.kaoss_settings_scroll = 0;
        self.kaoss_color_picker_open = false;
        self.kaoss_bpm_open = false;
        self.kaoss_bpm_numpad = false;
        self.kaoss_bpm_digits.clear();
        self.synth_pick_a = None;
        self.synth_vib_open = false;
        self.synth_pick_scroll = 0;
        self.fm_patches_open = false;
        self.fm_name_open = false;
        self.fm_patch_scroll = 0;
        self.kit_edit_open = false;
        self.kit_repeat_open = false;
        self.fx_settings_open = false;
        self.effects_edit = None;
        self.chords_overlay = None;
        self.chords_arm = false;
        self.map_out_edit = None;
        if mode != UiMode::Songs {
            self.song_viz_open = false;
        }
        if mode == UiMode::Drums {
            self.kit_wave_dirty = true;
        }
        self.wave_setup = false;
        self.wave_fullscreen = false;
        if mode != UiMode::Home {
            self.home_edit = false;
        }
        if mode != UiMode::Kaoss && self.kaoss_full {
            self.kaoss_full = false;
            self.kaoss_full_exit_since = None;
            self.layout.apply_kaoss_full(false);
            self.sync_kaoss_prog_favs_layout();
        }
    }
    pub(in crate::model) fn sync_melody_engine(&mut self, outbox: &mut Outbox) {
        if self.melody_br {
            self.push_br_params(outbox);
            outbox.synth("br_enable", 1.0);
            outbox.synth("fm_enable", 0.0);
            outbox.synth("space_enable", 0.0);
            outbox.synth("clipper_enable", 0.0);
        } else if self.melody_fm {
            self.push_fm_params(outbox);
            outbox.synth("fm_enable", 1.0);
            outbox.synth("br_enable", 0.0);
            outbox.synth("space_enable", 0.0);
            outbox.synth("clipper_enable", 0.0);
        } else if self.melody_space {
            self.push_space_params(outbox);
            outbox.synth("space_enable", 1.0);
            outbox.synth("fm_enable", 0.0);
            outbox.synth("br_enable", 0.0);
            outbox.synth("clipper_enable", 0.0);
        } else if self.melody_clipper {
            self.push_eng_params(outbox);
            outbox.synth("clipper_enable", 1.0);
            outbox.synth("fm_enable", 0.0);
            outbox.synth("br_enable", 0.0);
            outbox.synth("space_enable", 0.0);
        } else {
            outbox.synth("fm_enable", 0.0);
            outbox.synth("br_enable", 0.0);
            outbox.synth("space_enable", 0.0);
            outbox.synth("clipper_enable", 0.0);
        }
        self.send_knob_map(outbox);
    }
    pub(in crate::model) fn knob_map_name(&self) -> &'static str {
        match self.mode {
            UiMode::Fm => "fm",
            UiMode::Br => "br",
            UiMode::Eng => "engines",
            UiMode::Space => "space",
            UiMode::Drums => "drums",
            UiMode::Fx => "punch",
            UiMode::Dj if self.dj.picker.is_some() => "dj_browse",
            UiMode::Dj => "dj",
            UiMode::Library => "browse",
            _ => "keys",
        }
    }
    pub(in crate::model) fn send_knob_map(&mut self, outbox: &mut Outbox) {
        let name = self.knob_map_name();
        outbox.knob_map(name);
        self.knob_map_sent = name;
    }
    pub(in crate::model) fn switch_mode(&mut self, mode: UiMode, outbox: &mut Outbox) {
        if self.mode == UiMode::Kaoss && mode != UiMode::Kaoss {
            self.leave_kaoss_mode(outbox);
        }
        if self.mode == UiMode::Chords && mode != UiMode::Chords {
            self.leave_chords_mode(outbox);
        }
        if self.mode == UiMode::Arp && mode != UiMode::Arp {
            self.leave_arp_mode(outbox);
        }
        let leaving_fx = self.mode == UiMode::Fx && mode != UiMode::Fx;
        if mode == UiMode::Fm {
            self.melody_fm = true;
            self.melody_br = false;
            self.melody_space = false;
            self.melody_clipper = false;
        } else if mode == UiMode::Br {
            self.melody_br = true;
            self.melody_fm = false;
            self.melody_space = false;
            self.melody_clipper = false;
        } else if mode == UiMode::Eng {
            self.melody_clipper = true;
            self.melody_fm = false;
            self.melody_br = false;
            self.melody_space = false;
        } else if mode == UiMode::Space {
            self.melody_space = true;
            self.melody_fm = false;
            self.melody_br = false;
            self.melody_clipper = false;
        } else if mode == UiMode::Synth {
            self.melody_fm = false;
            self.melody_br = false;
            self.melody_space = false;
            self.melody_clipper = false;
        }
        self.set_mode(mode);
        self.sync_melody_engine(outbox);
        // Re-assert Pads→FX whenever FX opens so a stale engine flag cannot
        // leave the kit firing under a green PAD FX button.
        if mode == UiMode::Fx {
            outbox.punch_pads(self.punch_pads_fx);
        } else if leaving_fx {
            // "pads → kit" is an FX-page choice only; never leave the engine
            // flag off after Ray leaves FX (ch1 would have played drums).
            self.punch_pads_fx = true;
            outbox.punch_pads(true);
        }
        if mode == UiMode::Arp {
            self.enter_arp_mode(outbox);
        }
        if mode == UiMode::Fm {
            self.status_line = if self.fm_user_live {
                self.fm_patch_name.clone()
            } else {
                jambox_core::fm_recipe(self.fm_recipe).hint.into()
            };
        }
        if mode == UiMode::Br {
            let preset = jambox_core::BR_PRESETS[self.br_preset % jambox_core::BR_PRESET_COUNT];
            self.status_line = format!("{} — {}", preset.label, preset.hint);
        }
        if mode == UiMode::Eng {
            let id = jambox_core::ClipperEngineId::from_index(self.eng_engine);
            let meta = jambox_core::clipper_engine_meta(id);
            self.status_line = if meta.ported {
                format!(
                    "{} · Clipper #{} — chip 8-bit / game sounds",
                    meta.name, meta.clipper_index
                )
            } else {
                format!("{} — not ported yet (picker only)", meta.name)
            };
        }
        if mode == UiMode::Space {
            self.status_line =
                "Headphones on - drag the dot round your head; K1-K8 follow the rows".into();
        }
        if mode == UiMode::Ports {
            outbox.midi_ports();
        }
        if mode == UiMode::Songs {
            self.refresh_song_list();
            self.status_line = if self.song_files.is_empty() {
                "no songs in songs/".into()
            } else {
                format!("{} songs", self.song_files.len())
            };
        }
        if mode == UiMode::Library {
            for line in self.library.on_enter() {
                self.push_log(line);
            }
            self.status_line = self.library.status_line.clone();
        }
        if mode == UiMode::Dj {
            self.dj.close_picker();
            self.status_line = "DJ: LOAD a track on each deck".into();
        }
        self.browser_knob.reset();
        self.browser_hold = None;
        if mode == UiMode::Presets {
            let dir = presets::presets_dir_from_env();
            self.preset_occupied = presets::list_occupied(&dir);
        }
    }
    pub(in crate::model) fn refresh_song_list(&mut self) {
        let dir = songs::songs_dir_from_env();
        self.set_song_files(songs::list_songs(&dir));
        if self.song_selected >= self.song_files.len() {
            self.song_selected = self.song_files.len().saturating_sub(1);
        }
    }
    pub(in crate::model) fn set_song_files(&mut self, files: Vec<PathBuf>) {
        self.song_bpms = files.iter().map(|p| songs::load_smf_bpm(p)).collect();
        self.song_files = files;
    }
    pub(in crate::model) fn tracks_nav_history(mode: UiMode) -> bool {
        matches!(
            mode,
            UiMode::Home
                | UiMode::Synth
                | UiMode::Fm
                | UiMode::Br
                | UiMode::Eng
                | UiMode::Space
                | UiMode::Seq
                | UiMode::SeqGrid
                | UiMode::Pads
                | UiMode::Kaoss
                | UiMode::Chords
                | UiMode::Arp
                | UiMode::Songs
                | UiMode::Library
                | UiMode::Dj
                | UiMode::Presets
                | UiMode::Fx
                | UiMode::Effects
                | UiMode::Mix
                | UiMode::Env
                | UiMode::Map
                | UiMode::Ports
                | UiMode::Log
                | UiMode::Wave
                | UiMode::Settings
        )
    }
    pub(in crate::model) fn push_nav_history(&mut self, next: UiMode) {
        if self.nav_back_navigating {
            return;
        }
        let prev = self.mode;
        if prev == next || !Self::tracks_nav_history(prev) {
            return;
        }
        if self.nav_stack.last() == Some(&prev) {
            return;
        }
        self.nav_stack.push(prev);
        if self.nav_stack.len() > 16 {
            self.nav_stack.remove(0);
        }
    }
    pub fn can_nav_back(&self) -> bool {
        self.overlay_nav_target().is_some() || !self.nav_stack.is_empty()
    }
    pub(in crate::model) fn overlay_nav_target(&self) -> Option<&'static str> {
        if self.power_menu_open {
            return Some("power");
        }
        if self.update_panel_open {
            return Some("update");
        }
        if self.midi_panel_open {
            return Some("midi");
        }
        if self.settings_picker.is_some() {
            return Some("settings_picker");
        }
        if self.wifi_kb_open {
            return Some("wifi_kb");
        }
        if self.wifi_panel_open {
            return Some("wifi");
        }
        if self.kaoss_color_picker_open {
            return Some("kaoss_color");
        }
        if self.kaoss_bpm_numpad {
            return Some("kaoss_bpm_numpad");
        }
        if self.kaoss_bpm_open {
            return Some("kaoss_bpm");
        }
        if self.kaoss_settings_open {
            return Some("kaoss_settings");
        }
        if self.kaoss_picker.is_some() {
            return Some("kaoss_picker");
        }
        if self.synth_pick_a.is_some() {
            return Some("morph");
        }
        if self.synth_vib_open {
            return Some("vib");
        }
        if self.kit_edit_open {
            return Some("kit_edit");
        }
        if self.kit_repeat_open {
            return Some("kit_repeat");
        }
        if self.fx_settings_open {
            return Some("fx_settings");
        }
        if self.effects_edit.is_some() {
            return Some("effects_edit");
        }
        if self.chords_overlay.is_some() {
            return Some("chords");
        }
        if self.map_out_edit.is_some() {
            return Some("map_out");
        }
        if self.song_viz_open {
            return Some("song_viz");
        }
        if self.pad_name_open {
            return Some("pad_name");
        }
        if self.fm_name_open {
            return Some("fm_name");
        }
        if self.fm_patches_open {
            return Some("fm_patches");
        }
        None
    }
    pub(in crate::model) fn enter_arp_mode(&mut self, outbox: &mut Outbox) {
        self.push_arp_config(outbox);
        self.push_arp_pattern(outbox);
        outbox.emit_mode("arp", self.arp.out.wire());
        self.status_line = if self.arp.latch {
            if self.arp.feed_outside {
                "ARP LATCH · FEED on — outside keys/chords still feed".into()
            } else {
                "ARP LATCH · OVER — leave and strum without rewriting".into()
            }
        } else {
            "ARP · hold the notes, in order. LATCH keeps them when you let go".into()
        };
    }
    pub(in crate::model) fn leave_arp_mode(&mut self, outbox: &mut Outbox) {
        // Latched patterns keep running outside ARP UI; only tear down when
        // latch is off (or an explicit silence/panic/unlatch path runs).
        // Default OVER (feed_outside=false): capture off so Chords/keys play
        // through without reseeding. FEED keeps capture armed outside ARP.
        if self.arp.latch {
            outbox.set_arp(
                true,
                true,
                self.arp.order.wire(),
                self.arp.division.wire(),
                self.arp.octaves,
                self.arp.gate,
                self.arp.feed_outside,
            );
            return;
        }
        self.disable_arp(outbox);
        outbox.all_notes_off();
    }
    pub(in crate::model) fn disable_arp(&mut self, outbox: &mut Outbox) {
        outbox.set_arp(
            false,
            self.arp.latch,
            self.arp.order.wire(),
            self.arp.division.wire(),
            self.arp.octaves,
            self.arp.gate,
            false,
        );
    }
    pub(in crate::model) fn push_arp_config(&mut self, outbox: &mut Outbox) {
        // On the ARP page, capture is always armed so you can author/retarget.
        outbox.set_arp(
            true,
            self.arp.latch,
            self.arp.order.wire(),
            self.arp.division.wire(),
            self.arp.octaves,
            self.arp.gate,
            true,
        );
        outbox.emit_mode("arp", self.arp.out.wire());
        self.session_dirty = true;
    }
    pub fn sync_arp_pattern_from_status(&mut self) {
        let len = self.status.arp_len as usize;
        if len == 0 || len > jambox_core::MAX_ARP_STEPS {
            return;
        }
        let incoming = &self.status.arp_steps[..len];
        let same_as_echo = self.arp.echoed
            && self.arp.echoed_len as usize == len
            && self.arp.echoed_steps[..len] == *incoming;
        self.arp.echoed = true;
        self.arp.echoed_len = len as u8;
        self.arp.echoed_steps[..len].copy_from_slice(incoming);
        if !self.status.arp_enabled {
            return;
        }
        if self.arp.len as usize == len && self.arp.steps[..len] == *incoming {
            return;
        }
        if same_as_echo {
            return;
        }
        self.arp.len = len as u8;
        self.arp.steps[..len].copy_from_slice(incoming);
        if self.arp.selected >= len {
            self.arp.selected = len - 1;
        }
        self.mark_dirty();
    }
    pub(in crate::model) fn push_arp_pattern(&mut self, outbox: &mut Outbox) {
        outbox.set_arp_len(self.arp.len);
        for i in 0..self.arp.len {
            outbox.set_arp_step(i, self.arp.steps[i as usize]);
        }
        self.session_dirty = true;
    }
    pub(in crate::model) fn leave_chords_mode(&mut self, outbox: &mut Outbox) {
        self.chords_fingered.clear();
        let ids: Vec<i32> = self
            .fingers
            .iter()
            .filter(|f| {
                f.active
                    && matches!(
                        f.surface,
                        Surface::ChordsButton { .. }
                            | Surface::ChordsPalette { .. }
                            | Surface::ChordsStrum
                    )
            })
            .map(|f| f.id)
            .collect();
        for id in ids {
            self.finger_up(id, outbox);
        }
        // HOLD latches the last block across modes; MOM (and a leftover
        // strum swipe) still silence when leaving the page.
        if !self.chords_hold {
            self.chords_block_off(outbox);
        }
        self.chords_strum_off(outbox);
    }
    pub(in crate::model) fn nav_back(&mut self, outbox: &mut Outbox) {
        if !self.can_nav_back() {
            return;
        }
        match self.overlay_nav_target() {
            Some("power") => self.close_power_menu(true),
            Some("update") => self.close_update_panel(),
            Some("midi") => self.close_midi_panel(),
            Some("settings_picker") => self.close_settings_picker(),
            Some("wifi_kb") => self.close_wifi_keyboard(),
            Some("wifi") => self.close_wifi_panel(),
            Some("kaoss_color") => self.close_kaoss_color_picker(),
            Some("kaoss_bpm_numpad") => self.close_kaoss_bpm_numpad(),
            Some("kaoss_bpm") => self.close_kaoss_bpm(),
            Some("kaoss_settings") => self.close_kaoss_settings(),
            Some("kaoss_picker") => {
                self.kaoss_picker = None;
                self.sync_kaoss_prog_favs_layout();
            }
            Some("morph") => {
                self.synth_pick_a = None;
                self.synth_pick_scroll = 0;
                self.status_line.clear();
            }
            Some("vib") => {
                self.synth_vib_open = false;
                self.status_line.clear();
            }
            Some("kit_edit") => {
                self.kit_edit_open = false;
                self.status_line.clear();
            }
            Some("kit_repeat") => {
                self.kit_repeat_open = false;
                self.status_line.clear();
            }
            Some("fx_settings") => {
                self.fx_settings_open = false;
                self.status_line.clear();
            }
            Some("effects_edit") => {
                self.effects_edit = None;
                self.status_line.clear();
            }
            Some("chords") => {
                self.chords_overlay = None;
                self.status_line.clear();
            }
            Some("map_out") => {
                self.map_out_edit = None;
                self.status_line = "MAP".into();
            }
            Some("song_viz") => self.close_song_viz(),
            Some("pad_name") => {
                self.pad_name_open = false;
                self.status_line = phrases::pad_title(self.pads_selected.min(15), &self.phrases[self.pads_selected.min(15)]);
            }
            Some("fm_name") => {
                self.fm_name_open = false;
                self.status_line = self.fm_patch_name.clone();
            }
            Some("fm_patches") => {
                self.fm_patches_open = false;
                self.status_line = self.fm_patch_name.clone();
            }
            _ => {
                if let Some(prev) = self.nav_stack.pop() {
                    self.nav_back_navigating = true;
                    self.switch_mode(prev, outbox);
                    self.nav_back_navigating = false;
                }
            }
        }
        self.mark_dirty();
    }
    pub(in crate::model) fn mode_from_session(raw: &str) -> UiMode {
        match raw.to_ascii_lowercase().as_str() {
            "home" => UiMode::Home,
            "syn" | "synth" => UiMode::Synth,
            "fm" => UiMode::Fm,
            "br" => UiMode::Br,
            "eng" | "engines" => UiMode::Eng,
            "3d" | "space" | "3d space" => UiMode::Space,
            "kit" | "drums" => UiMode::Drums,
            "seq" => UiMode::Seq,
            "grd" | "seqgrid" | "seq_grid" | "backbone_grid" => UiMode::SeqGrid,
            "pad" | "pads" => UiMode::Pads,
            "kao" | "kaoss" => UiMode::Kaoss,
            "chd" | "chords" => UiMode::Chords,
            "arp" => UiMode::Arp,
            "sng" | "songs" => UiMode::Songs,
            "lib" | "library" => UiMode::Library,
            "dj" => UiMode::Dj,
            "pre" | "presets" => UiMode::Presets,
            "fx" => UiMode::Fx,
            "efx" | "effects" => UiMode::Effects,
            "mix" => UiMode::Mix,
            "env" | "envelope" | "adsr" => UiMode::Env,
            "map" => UiMode::Map,
            "port" | "ports" => UiMode::Ports,
            "log" => UiMode::Log,
            "wav" | "wave" | "viz" => UiMode::Wave,
            "set" | "settings" => UiMode::Settings,
            _ => UiMode::Kaoss,
        }
    }
    pub fn push_log(&mut self, line: impl Into<String>) {
        self.log_lines.push(line.into());
        if self.log_lines.len() > 14 {
            let drop = self.log_lines.len() - 14;
            self.log_lines.drain(0..drop);
        }
    }
    pub fn active_fingers(&self) -> usize {
        self.fingers.iter().filter(|f| f.active).count()
    }
    pub(in crate::model) fn filter_hit(&self, hit: Hit) -> Hit {
        if self.mode == UiMode::Pads && !self.pads_edit {
            match hit {
                Hit::PadsClearArm
                | Hit::PadsTrig
                | Hit::PadsModeArm
                | Hit::PadsRec
                | Hit::PadsVolUp
                | Hit::PadsVolDown
                | Hit::PadsVoice
                | Hit::PadsChannel
                | Hit::PadsSynth
                | Hit::PadsName => Hit::None,
                other => other,
            }
        } else {
            hit
        }
    }
    pub fn cell(&self, col: usize, row: usize) -> u32 {
        self.cells[row][col]
    }
    pub fn tick(&mut self, dt: f32, outbox: &mut Outbox) {
        self.frame = self.frame.wrapping_add(1);
        if dt > 0.0001 {
            let inst = 1.0 / dt;
            self.fps = if self.fps <= 0.1 {
                inst
            } else {
                self.fps * 0.9 + inst * 0.1
            };
        }
        if self.mode == UiMode::Kaoss {
            self.age_kaoss_viz(dt);
            if self.kaoss_viz_style.is_cells() {
                self.paint_cells();
            }
            self.tick_kaoss_full_exit();
        }
        self.tick_song_playhead(dt);
        if self.mode == UiMode::Dj {
            self.dj.tick(&self.status.dj, outbox);
            self.poll_dj_load(Instant::now());
        } else {
            self.dj.cancel_load_tap();
            self.dj.close_picker();
        }
        if self.knob_map_name() != self.knob_map_sent {
            self.send_knob_map(outbox);
        }
        self.tick_browser_hold(outbox);
        self.library.set_engine_previewing(self.status.preview_playing);
        let library_changed = self.library.poll_copy();
        if self.mode == UiMode::Library {
            if library_changed {
                self.status_line = self.library.status_line.clone();
            }
            for line in self.library.tick_usb() {
                self.push_log(line);
            }
            for flash in &mut self.library_btn_flash {
                if *flash > 0 {
                    *flash -= 1;
                }
            }
        }
        self.tick_kaoss_gate(outbox);
        // Finger-down/move is not enough: the engine snaps bend home on a
        // near-zero target, and nothing else refreshes it while the contact
        // is still. Re-send the held Y every frame.
        self.tick_kaoss_held_bend(outbox);
        self.tick_kaoss_midi_expression(dt, outbox);
        // SPIKE 1 — ease wet mixes toward the pre-touch spring after lift.
        self.tick_kaoss_fx_release(dt, outbox);
        self.tick_chords_combo_grace(dt, outbox);
        self.capture_held_repeats_at(Instant::now());
        self.tick_screensaver(dt);
        self.poll_host_job();
        self.poll_update_job();
        self.poll_wifi_job();
        self.poll_wifi_usb();
        self.sync_wifi_usb();
        self.poll_throttle();
        self.tick_probe();
        self.tick_ota_reload(dt);
        self.tick_scroll_coast(dt);
        if self.mode == UiMode::Drums && self.kit_edit_open && self.kit_wave_dirty {
            self.rebuild_kit_wave();
        }
    }
    pub(in crate::model) fn tick_scroll_coast(&mut self, dt: f32) {
        let Some(mut coast) = self.scroll_coast else {
            return;
        };
        match coast.tick(dt) {
            Some(delta) if delta != 0 => {
                // List scrolls are row indices; fling velocity is pixels/sec.
                let next = match coast.kind {
                    ScrollKind::Log => {
                        let row_h = self.layout.log_list_scroll(1).row_h.max(1);
                        self.scroll_offset(coast.kind) + delta / row_h
                    }
                    _ => self.scroll_offset(coast.kind) + delta,
                };
                self.set_scroll_offset(coast.kind, next);
                self.scroll_coast = Some(coast);
            }
            Some(_) => {
                self.scroll_coast = Some(coast);
            }
            None => {
                self.scroll_coast = None;
            }
        }
    }
    pub fn host_busy(&self) -> Option<HostTask> {
        self.host_busy
    }
    pub(in crate::model) fn start_host_job(&mut self, task: HostTask) {
        if self.host_busy.is_some() {
            self.status_line = "busy — wait".into();
            self.push_log("host job already running");
            self.mark_dirty();
            return;
        }
        self.status_line = task.busy_status().into();
        self.push_log(task.busy_status());
        self.host_rx = Some(task.spawn());
        self.host_busy = Some(task);
        self.mark_dirty();
    }
    pub(in crate::model) fn poll_throttle(&mut self) {
        if self.frame > 1 && self.last_throttle_poll.elapsed() < Duration::from_secs(2) {
            return;
        }
        self.last_throttle_poll = Instant::now();
        let mut next = crate::throttle::read_throttle();
        if self.throttle.power_fault() {
            next.flags |= crate::throttle::UV_OCCURRED;
        }
        let became_fault = next.power_fault() && !self.throttle.power_fault();
        let became_now = next.power_fault_now() && !self.throttle.power_fault_now();
        if next != self.throttle {
            self.throttle = next;
            self.mark_dirty();
        }
        if (became_fault || became_now) && !self.logged_undervolt {
            self.logged_undervolt = true;
            self.push_log(next.log_line());
            self.mark_dirty();
        }
    }
    pub fn note_engine_link(&mut self, connected: bool, outbox: &mut Outbox) {
        if self.connected && !connected {
            self.probe_reconnects = self.probe_reconnects.saturating_add(1);
            if self.probe {
                self.push_log(format!(
                    "probe engine link down ({})",
                    self.probe_reconnects
                ));
            }
        } else if !self.connected && connected {
            outbox.full_vel(self.full_vel);
            self.push_scale_lock(outbox);
            self.push_kaoss_y_range(outbox);
            self.send_midi_assign(outbox);
            outbox.channel_map(self.channel_map_bits);
            self.sync_drum_repeat_map(outbox);
            // Engine process defaults to MODE_KEYS / pads_to_fx=true. Restore the
            // live page map so FX stays in MODE_PUNCH and PAD FX keeps its flag
            // after a deploy/restart without leaving the screen.
            outbox.punch_pads(self.punch_pads_fx);
            outbox.punch_rpt_mode(self.punch_rpt_mode.as_u8());
            outbox.punch_grid(self.punch_grid_mode.as_u8());
            outbox.punch_buffer_prio(self.punch_buffer_prio.as_u8());
            outbox.punch_dry(self.punch_dry);
            outbox.punch_history(self.punch_history);
            self.sync_melody_engine(outbox);
        }
        self.connected = connected;
    }
    pub(in crate::model) fn tick_probe(&mut self) {
        if !self.probe {
            return;
        }
        if self.frame > 1
            && self.last_probe_write.elapsed().as_secs_f32() < crate::probe::INTERVAL_SEC
        {
            return;
        }
        self.write_probe_sample();
    }
    pub(in crate::model) fn write_probe_sample(&mut self) {
        let thr = format!("thr={:#x}", self.throttle.flags);
        let line = crate::probe::format_line(
            self.connected,
            self.probe_reconnects,
            self.status.callback_frames,
            self.status.callback_micros,
            self.status.callback_peak_micros,
            self.status.xruns,
            self.status.command_drops,
            self.status.emergency_releases,
            self.status.active_voices,
            self.status.active_drums,
            self.status.playing_clips,
            self.status.peak,
            &thr,
        );
        let wrote = crate::probe::append(&line);
        let xrun_jump = self.status.xruns > self.last_logged_xruns;
        let drop_jump = self.status.command_drops > self.last_logged_drops;
        self.last_logged_xruns = self.status.xruns;
        self.last_logged_drops = self.status.command_drops;
        self.last_probe_write = Instant::now();
        if wrote && (xrun_jump || drop_jump) {
            self.push_log(format!(
                "probe xrun={} drop={}",
                self.status.xruns, self.status.command_drops
            ));
        }
    }
    pub(in crate::model) fn poll_host_job(&mut self) {
        let Some(rx) = self.host_rx.as_ref() else {
            return;
        };
        match rx.try_recv() {
            Ok((status, lines)) => {
                self.host_rx = None;
                self.host_busy = None;
                self.status_line = status;
                for line in lines {
                    self.push_log(line);
                }
                self.mark_dirty();
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.host_rx = None;
                self.host_busy = None;
                self.status_line = "host job failed".into();
                self.push_log("host worker exited without a result");
                self.mark_dirty();
            }
        }
    }
    pub fn screensaver_active(&self) -> bool {
        self.screensaver.active
    }
    pub fn screensaver_orbit(&self) -> f32 {
        self.screensaver_orbit
    }
    pub(in crate::model) fn tick_screensaver(&mut self, dt: f32) {
        self.screensaver_elapsed += dt;
        if self.screensaver.active {
            self.screensaver_orbit += dt;
            self.ui_shift = (0, 0);
            return;
        }
        self.ui_shift = screensaver::pixel_shift_xy(self.screensaver_elapsed);
        if self.screensaver.due() {
            self.show_screensaver();
        }
    }
    pub(in crate::model) fn show_screensaver(&mut self) {
        if !self.screensaver.activate() {
            return;
        }
        self.panel_backlight.dim();
        self.close_power_menu(false);
        self.close_update_panel();
        self.close_wifi_panel();
        self.mark_dirty();
    }
    pub(in crate::model) fn wake_screensaver(&mut self) {
        if self.screensaver.poke() {
            self.panel_backlight.restore();
            self.mark_dirty();
        }
    }
    pub fn mark_dirty(&mut self) {
        self.session_dirty = true;
    }
    pub fn apply_session(&mut self, s: &SessionState, outbox: &mut Outbox) {
        self.bpm = s.bpm.clamp(40.0, 240.0);
        self.seq.bpm = self.bpm;
        self.seq.cue_beep = s.seq_cue_beep;
        self.seq.record_source = s.seq_record_source;
        self.synth_params = [s.morph, s.tone, s.level, s.attack, s.release];
        self.env_decay = s.env_decay.clamp(0.0, 1.0);
        self.env_sustain = s.env_sustain.clamp(0.0, 1.0);
        self.release_drift = s.release_drift.clamp(0.0, 1.0);
        self.synth_width = s.synth_width.clamp(0.0, 1.0);
        self.drum_level = s.drum_level.clamp(0.0, 1.0);
        self.input_level = s.input_level.clamp(0.0, 1.0);
        self.seq_level = s.seq_level.clamp(0.0, 2.0);
        self.seq_drum_level = s.seq_drum_level.clamp(0.0, 2.0);
        self.seq_kaoss_level = s.seq_kaoss_level.clamp(0.0, 2.0);
        self.vibrato_always = s.vibrato_always.clamp(0.0, 1.0);
        self.vibrato_depth = s.vibrato_depth.clamp(0.0, 2.0);
        self.vibrato_rate = s.vibrato_rate.clamp(1.0, 9.0);
        // Kaoss VIB + HOLD FX used to autosave a finger rest: ~0.2 st at 1 Hz
        // with the wheel gate off. Full CC1 then scaled that drift, so the
        // joystick sounded dead. Put the panel back to the factory wheel.
        if self.vibrato_always < 0.01 && self.vibrato_depth <= 0.25 && self.vibrato_rate <= 1.05 {
            self.vibrato_depth = 0.5;
            self.vibrato_rate = 5.0;
        }
        self.morph_a = s.morph_a;
        self.morph_b = s.morph_b;
        self.synth_octave = s.synth_octave.clamp(
            crate::layout::Layout::SYNTH_OCTAVE_MIN,
            crate::layout::Layout::SYNTH_OCTAVE_MAX,
        );
        self.kaoss_scale_index = if s.version < 2 {
            jambox_core::migrate_legacy_scale_index(s.kaoss_scale_index)
        } else {
            s.kaoss_scale_index
                .min(jambox_core::KAOSS_SCALES.len() as u8 - 1)
        };
        self.kaoss_key = s.kaoss_key.min(11);
        self.kaoss_root_midi = kaoss_ui::clamp_root_midi(s.kaoss_root_midi);
        self.kaoss_octaves = s.kaoss_octaves.clamp(1, 4);
        self.kaoss_program = s.kaoss_program % KAOSS_PROGRAMS.len();
        self.kaoss_prog_favs = s.kaoss_prog_favs.map(|idx| {
            if idx == kaoss_ui::KAOSS_FAV_EMPTY {
                kaoss_ui::KAOSS_FAV_EMPTY
            } else {
                (idx as usize % KAOSS_PROGRAMS.len()) as u16
            }
        });
        self.kaoss_gate = if s.version < 3 {
            kaoss_ui::migrate_legacy_gate_index(s.kaoss_gate)
        } else {
            s.kaoss_gate % kaoss_ui::GATE_PATTERNS.len()
        };
        self.kaoss_hold = s.kaoss_hold;
        self.kaoss_fx_hold = s.kaoss_fx_hold;
        self.kaoss_fx_target = s.kaoss_fx_target;
        self.fx_voice_scope = s.fx_voice_scope;
        self.punch_buffer_prio = jambox_core::PunchBufferPrio::from_u8(s.punch_buffer_prio);
        self.punch_rpt_mode = jambox_core::PunchRptMode::from_u8(s.punch_rpt_mode);
        self.punch_grid_mode = jambox_core::PunchGridMode::from_u8(s.punch_grid_mode);
        // "pads → kit" is FX-page only; a saved `false` must not survive reboot
        // on Home with the engine still treating ch1 pads as drums.
        self.punch_pads_fx = true;
        self.punch_aftertouch = s.punch_aftertouch;
        self.punch_dry = s.punch_dry;
        self.punch_history = s.punch_history;
        self.kaoss_punch_link = s
            .kaoss_punch_link
            .map(|i| (i as usize) % Layout::PUNCH_PAD_COUNT);
        self.input_bypass = s.input_bypass;
        self.kaoss_show_all = s.kaoss_show_all;
        self.kaoss_prog_filter = KaossProgramFilter::from_wire(&s.kaoss_prog_filter);
        self.kaoss_channel = s.kaoss_channel & 0x0f;
        self.fx_bus = [
            s.fx_bus[0],
            s.fx_bus[1],
            s.fx_bus[2],
            s.fx_bus_flanger.clamp(0.0, 1.0),
            s.fx_bus_chorus.clamp(0.0, 1.0),
            s.fx_bus_phaser.clamp(0.0, 1.0),
        ];
        // Voice flange (SYNTH / FX→VOICE); bus flange is independent global wet.
        self.fx_voice[3] = s.fx_flanger.clamp(0.0, 1.0);
        self.fx_voice[4] = s.fx_chorus.clamp(0.0, 1.0);
        self.fx_voice[5] = s.fx_phaser.clamp(0.0, 1.0);
        self.fx_flanger_rate = s.fx_flanger_rate.clamp(0.0, 1.0);
        self.fx_detail[FxEditTarget::Voice.index()].flanger_rate = self.fx_flanger_rate;
        self.pads_out = s.pads_out;
        self.clip_quantize = s.clip_quantize;
        self.song_out = s.song_out;
        self.kaoss_out = s.kaoss_out;
        self.chords_out = s.chords_out;
        self.arp.out = s.arp_out;
        self.arp.latch = s.arp_latch;
        self.arp.feed_outside = s.arp_feed_outside;
        if !s.arp_order.is_empty() {
            self.arp.order = jambox_core::ArpOrder::from_name(&s.arp_order);
        }
        if !s.arp_division.is_empty() {
            self.arp.division = jambox_core::ArpDivision::from_name(&s.arp_division);
        }
        self.arp.octaves = s.arp_octaves.min(jambox_core::MAX_ARP_OCTAVES);
        self.arp.gate = s.arp_gate.clamp(1, 127);
        if !s.arp_steps.is_empty() {
            self.arp.len = (s.arp_steps.len() as u8).min(jambox_core::MAX_ARP_STEPS as u8);
            for (i, interval) in s
                .arp_steps
                .iter()
                .take(jambox_core::MAX_ARP_STEPS)
                .enumerate()
            {
                self.arp.steps[i] = (*interval).clamp(-24, 24);
            }
        }
        self.chords_hold = s.chords_hold;
        self.chords_key = s.chords_key.min(11);
        self.chords_octave = s
            .chords_octave
            .clamp(chords::OCTAVE_MIN, chords::OCTAVE_MAX);
        self.font_style = s.font_style;
        let (style, color) =
            crate::kaoss_viz::load_viz_from_session(&s.kaoss_viz_style, s.kaoss_mono_color);
        self.kaoss_viz_style = style;
        self.kaoss_mono_color = color;
        if s.screensaver_sec >= 0.0 && std::env::var("MIDI_TONE_SCREENSAVER_SEC").is_err() {
            self.screensaver.timeout_sec = s.screensaver_sec;
        }
        self.midi_in_filter = s.midi_in.clone();
        self.midi_out_filter = s.midi_out.clone();
        self.audio_out_filter = s.audio_out.clone();
        self.audio_in_filter = s.audio_in.clone();
        self.channel_map_bits = s.channel_map;
        self.probe = s.probe;
        self.power_warn = s.power_warn;
        self.wifi_usb_hold = s.wifi_usb_hold;
        self.full_vel = s.full_velocity;
        self.scale_lock = s.scale_lock % jambox_core::KAOSS_SCALES.len() as u8;
        let (b, lo, hi) =
            jambox_core::clamp_y_range(s.kaoss_y_bend, s.kaoss_y_vel_min, s.kaoss_y_vel_max);
        self.kaoss_y_bend = b;
        self.kaoss_y_vel = (lo, hi);
        self.midi_stick_x = s.midi_stick_x;
        self.midi_stick_y = s.midi_stick_y;
        self.midi_stick_x_range = s.midi_stick_x_range;
        self.midi_stick_y_range = s.midi_stick_y_range;
        self.midi_aftertouch = s.midi_aftertouch;
        self.drum_repeat_lock = s.drum_repeat_lock;
        self.set_drum_repeat_slots(&s.drum_repeat);
        self.wave_signals = s.wave_signals;
        for signal in &mut self.wave_signals {
            signal.offset = signal.offset.clamp(0.0, 1.0);
            signal.thickness = signal
                .thickness
                .clamp(crate::wave_viz::THICK_MIN, crate::wave_viz::THICK_MAX);
            signal.amplitude = signal
                .amplitude
                .clamp(crate::wave_viz::AMP_MIN, crate::wave_viz::AMP_MAX);
        }
        self.wave_sub_hz = s
            .wave_sub_hz
            .clamp(crate::wave_viz::SUB_HZ_MIN, crate::wave_viz::SUB_HZ_MAX);
        let saved_home: Vec<UiMode> = s
            .home_tiles
            .iter()
            .filter_map(|name| crate::layout::parse_home_tile(name))
            .collect();
        self.home_tile_order = crate::layout::merge_home_tile_order(&saved_home);
        self.home_edit = false;
        self.fm_patches = s.fm_patches.clone();
        self.fm_width = s.fm_width.clamp(0.0, 1.0);
        self.fm_mono = s.fm_mono;
        self.fm_glide = s.fm_glide.clamp(0.0, 1.0);
        self.acid_mono = s.acid_mono;
        if self.fm_patches.is_empty() {
            if let Some(old) = s.fm_user {
                self.fm_patches.push(session::FmNamedPatch {
                    name: "USER".into(),
                    patch: old,
                });
            }
        }
        self.fm_user = self.fm_patches.last().map(|p| p.patch);
        outbox.midi_select(
            Some(self.midi_in_filter.clone()),
            Some(self.midi_out_filter.clone()),
        );
        outbox.channel_map(self.channel_map_bits);
        outbox.midi_ports();
        // Empty = keep the service CLI defaults. Only push saved preferences.
        let out = if self.audio_out_filter.is_empty() {
            None
        } else {
            Some(self.audio_out_filter.clone())
        };
        let inn = if self.audio_in_filter.is_empty() {
            None
        } else {
            Some(self.audio_in_filter.clone())
        };
        if out.is_some() || inn.is_some() {
            outbox.audio_select(out, inn);
        }
        outbox.audio_devices();
        self.write_midi_ports_file();
        crate::host::write_live_thru_preset(
            &self.midi_in_filter,
            &self.midi_out_filter,
            self.channel_map_bits,
            self.full_vel,
        );
        outbox.full_vel(self.full_vel);
        self.push_scale_lock(outbox);
        self.push_kaoss_y_range(outbox);
        self.send_midi_assign(outbox);
        self.sync_drum_repeat_map(outbox);
        outbox.emit_mode("clips", self.pads_out.wire());
        outbox.emit_mode("kaoss", self.kaoss_out.wire());
        outbox.tempo(self.bpm);
        outbox.morph_pair(self.morph_a, self.morph_b);
        outbox.synth("morph", self.synth_params[0]);
        outbox.synth("tone", self.synth_params[1]);
        outbox.synth("level", self.synth_params[2]);
        outbox.synth("drum_level", self.drum_level);
        outbox.synth("input_level", self.input_level);
        outbox.synth("sweep", self.sweep);
        outbox.synth("width", self.synth_width);
        outbox.punch_buffer_prio(self.punch_buffer_prio.as_u8());
        outbox.punch_rpt_mode(self.punch_rpt_mode.as_u8());
        outbox.punch_grid(self.punch_grid_mode.as_u8());
        outbox.punch_pads(self.punch_pads_fx);
        outbox.punch_dry(self.punch_dry);
        outbox.punch_history(self.punch_history);
        outbox.input_bypass(self.input_bypass);
        outbox.clip_gain(SEQ_CLIP_SLOT, self.seq_level);
        outbox.clip_gain(SEQ_DRUM_MIX_SLOT, self.seq_drum_level);
        outbox.clip_gain(SEQ_KAOSS_MIX_SLOT, self.seq_kaoss_level);
        outbox.seq_cue_beep(self.seq.cue_beep);
        outbox.synth("attack", self.synth_params[3]);
        outbox.synth("decay", self.env_decay);
        outbox.synth("sustain_level", self.env_sustain);
        outbox.synth("release", self.synth_params[4]);
        outbox.synth("release_drift", self.release_drift);
        outbox.synth("vibrato_always", self.vibrato_always);
        outbox.synth("vibrato_depth", self.vibrato_depth / 2.0);
        outbox.synth(
            "vibrato_rate",
            ((self.vibrato_rate - 1.0) / 8.0).clamp(0.0, 1.0),
        );
        for (model, macros) in self.drum_macros.iter().enumerate() {
            for (i, name) in Self::DRUM_MACRO_NAMES.iter().enumerate() {
                outbox.synth_drum(name, macros[i], Some(model as u8));
            }
        }
        for (i, name) in Self::FX_PARAM_NAMES.iter().enumerate() {
            outbox.fx_bus(name, self.fx_bus[i]);
        }
        self.push_voice_fx("flanger_mix", self.fx_voice[3], outbox);
        self.push_voice_fx("chorus_mix", self.fx_voice[4], outbox);
        self.push_voice_fx("phaser_mix", self.fx_voice[5], outbox);
        self.push_voice_fx("flanger_rate", self.fx_flanger_rate, outbox);
        self.push_fx_detail_target(FxEditTarget::Bus, outbox);
        self.push_fx_detail_target(FxEditTarget::Voice, outbox);
        self.push_fx_detail_target(FxEditTarget::DrumGroup, outbox);
        self.sync_wave_bank();
        self.push_kaoss_scale(outbox);
        // Last screen is still written to settings.json, but power-on is
        // always the launcher — not whatever mode was up at shutdown.
        self.mode = UiMode::Home;
        self.sync_melody_engine(outbox);
        self.session_dirty = false;
        self.status_line = "session loaded".into();
    }
    pub fn capture_session(&self) -> SessionState {
        SessionState {
            version: 3,
            bpm: self.bpm,
            morph: self.synth_params[0],
            tone: self.synth_params[1],
            level: self.synth_params[2],
            drum_level: self.drum_level,
            input_level: self.input_level,
            seq_level: self.seq_level,
            seq_drum_level: self.seq_drum_level,
            seq_kaoss_level: self.seq_kaoss_level,
            attack: self.synth_params[3],
            env_decay: self.env_decay,
            env_sustain: self.env_sustain,
            release: self.synth_params[4],
            release_drift: self.release_drift,
            synth_width: self.synth_width,
            morph_a: self.morph_a,
            morph_b: self.morph_b,
            synth_octave: self.synth_octave,
            kaoss_scale_index: self.kaoss_scale_index,
            kaoss_key: self.kaoss_key,
            kaoss_root_midi: self.kaoss_root_midi,
            kaoss_octaves: self.kaoss_octaves,
            kaoss_program: self.kaoss_program,
            kaoss_prog_favs: self.kaoss_prog_favs,
            kaoss_gate: self.kaoss_gate,
            kaoss_hold: self.kaoss_hold,
            kaoss_fx_hold: self.kaoss_fx_hold,
            kaoss_fx_target: self.kaoss_fx_target,
            fx_voice_scope: self.fx_voice_scope,
            punch_buffer_prio: self.punch_buffer_prio.as_u8(),
            punch_rpt_mode: self.punch_rpt_mode.as_u8(),
            punch_grid_mode: self.punch_grid_mode.as_u8(),
            punch_pads_fx: self.punch_pads_fx,
            punch_aftertouch: self.punch_aftertouch,
            punch_dry: self.punch_dry,
            punch_history: self.punch_history,
            kaoss_punch_link: self.kaoss_punch_link.map(|i| i as u8),
            input_bypass: self.input_bypass,
            fx_bus: [self.fx_bus[0], self.fx_bus[1], self.fx_bus[2]],
            fx_flanger: self.fx_voice[3],
            fx_flanger_rate: self.fx_flanger_rate,
            fx_bus_flanger: self.fx_bus[3],
            fx_chorus: self.fx_voice[4],
            fx_phaser: self.fx_voice[5],
            fx_bus_chorus: self.fx_bus[4],
            fx_bus_phaser: self.fx_bus[5],
            kaoss_show_all: self.kaoss_show_all,
            kaoss_prog_filter: self.kaoss_prog_filter.wire().to_string(),
            kaoss_channel: self.kaoss_channel,
            vibrato_always: if self.kaoss_vib_borrowed {
                self.kaoss_vib_saved_always
            } else {
                self.vibrato_always
            },
            vibrato_depth: if self.kaoss_vib_borrowed {
                self.kaoss_vib_saved_depth
            } else {
                self.vibrato_depth
            },
            vibrato_rate: if self.kaoss_vib_borrowed {
                self.kaoss_vib_saved_rate
            } else {
                self.vibrato_rate
            },
            mode: self.mode.label().to_ascii_lowercase(),
            pads_out: self.pads_out,
            clip_quantize: self.clip_quantize,
            song_out: self.song_out,
            kaoss_out: self.kaoss_out,
            chords_out: self.chords_out,
            arp_out: self.arp.out,
            arp_latch: self.arp.latch,
            arp_feed_outside: self.arp.feed_outside,
            arp_order: self.arp.order.wire().into(),
            arp_division: self.arp.division.wire().into(),
            arp_octaves: self.arp.octaves,
            arp_gate: self.arp.gate,
            arp_steps: self.arp.steps[..self.arp.len as usize].to_vec(),
            chords_hold: self.chords_hold,
            chords_key: self.chords_key,
            chords_octave: self.chords_octave,
            font_style: self.font_style,
            screensaver_sec: self.screensaver.timeout_sec,
            kaoss_viz_style: self.kaoss_viz_style.wire().into(),
            kaoss_mono_color: self.kaoss_mono_color,
            seq_cue_beep: self.seq.cue_beep,
            seq_record_source: self.seq.record_source,
            midi_in: self.midi_in_filter.clone(),
            midi_out: self.midi_out_filter.clone(),
            audio_out: self.audio_out_filter.clone(),
            audio_in: self.audio_in_filter.clone(),
            channel_map: self.channel_map_bits,
            probe: self.probe,
            power_warn: self.power_warn,
            wifi_usb_hold: self.wifi_usb_hold,
            full_velocity: self.full_vel,
            scale_lock: self.scale_lock,
            kaoss_y_bend: self.kaoss_y_bend,
            kaoss_y_vel_min: self.kaoss_y_vel.0,
            kaoss_y_vel_max: self.kaoss_y_vel.1,
            midi_stick_x: self.midi_stick_x,
            midi_stick_y: self.midi_stick_y,
            midi_stick_x_range: self.midi_stick_x_range,
            midi_stick_y_range: self.midi_stick_y_range,
            midi_aftertouch: self.midi_aftertouch,
            drum_repeat_lock: self.drum_repeat_lock,
            drum_repeat: self.drum_repeat_save_slots(),
            fm_user: self.fm_user,
            fm_patches: self.fm_patches.clone(),
            fm_width: self.fm_width,
            fm_mono: self.fm_mono,
            fm_glide: self.fm_glide,
            acid_mono: self.acid_mono,
            wave_signals: self.wave_signals,
            wave_sub_hz: self.wave_sub_hz,
            home_tiles: self
                .home_tile_order
                .iter()
                .filter_map(|mode| crate::layout::home_tile_wire(*mode))
                .collect(),
        }
    }
    pub fn maybe_autosave(&mut self) {
        if !self.session_dirty {
            return;
        }
        if self.last_autosave.elapsed().as_secs_f32() < 2.0 {
            return;
        }
        let path = session::session_path_from_env();
        if session::save(&path, &self.capture_session()) {
            self.session_dirty = false;
            self.last_autosave = Instant::now();
        }
    }
    pub fn on_ui_action(&mut self, action: &str, outbox: &mut Outbox) {
        let action = action.trim().to_ascii_lowercase();
        if let Some(raw) = action.strip_prefix("seq_bpm:") {
            if let Ok(bpm) = raw.parse::<f32>() {
                let bpm = bpm.clamp(40.0, 240.0);
                self.seq.bpm = bpm;
                self.bpm = bpm;
                outbox.tempo(bpm);
                self.status_line = format!("SEQ BPM {bpm:.0}");
                self.mark_dirty();
            } else {
                self.push_log(format!("ui action bad bpm: {action}"));
            }
            return;
        }
        match action.as_str() {
            "seq_rec" => {
                let next = self.seq.toggle_record();
                self.apply_seq_action(next, outbox);
                self.status_line = self.seq.status.clone();
                self.mark_dirty();
            }
            "seq_clear" => {
                let next = self.seq.clear();
                self.apply_seq_action(next, outbox);
                self.status_line = self.seq.status.clone();
                self.mark_dirty();
            }
            "seq_keep" => {
                let next = self.seq.keep();
                self.apply_seq_action(next, outbox);
                self.status_line = self.seq.status.clone();
                self.mark_dirty();
            }
            "seq_drop" => {
                let next = self.seq.drop();
                self.apply_seq_action(next, outbox);
                self.status_line = self.seq.status.clone();
                self.mark_dirty();
            }
            "seq_dump" => {
                self.dump_seq_take();
            }
            other => {
                self.push_log(format!("ui action ignored: {other}"));
            }
        }
    }
    pub(crate) fn profile_for_notice(&self, notice: &MidiNotice) -> midi_core::ControllerProfile {
        if let Some(id) = notice.controller.as_deref() {
            midi_core::installed_profiles()
                .into_iter()
                .find(|p| p.id == id)
                .unwrap_or_else(|| self.controller_profile.clone())
        } else {
            self.controller_profile.clone()
        }
    }
    pub fn panic_ui_state(&mut self, outbox: &mut Outbox) {
        self.phrase_playing = [false; 16];
        self.stop_song_clock();
        self.kaoss_hold = false;
        self.kaoss_touching = false;
        self.kaoss_gate_on = false;
        self.kaoss_hold_gesture = None;
        self.kaoss_gate_gesture = None;
        self.arp.latch = false;
        self.disable_arp(outbox);
        let action = self.seq.stop_all();
        self.apply_seq_action(action, outbox);
        self.clear_punch(outbox);
        self.clear_drum_repeats(outbox);
        self.kaoss_usb_notes = [None; MAX_FINGERS];
        self.kaoss_usb_hold = None;
        self.midi_held = [0; 16];
        self.panic_midi_notes(outbox);
    }
    pub fn finger_down(&mut self, id: i32, px: i32, py: i32, outbox: &mut Outbox) {
        if self.screensaver.active {
            self.wake_screensaver();
            return;
        }
        self.screensaver.poke();
        if self.fingers.iter().any(|f| f.active && f.id == id) {
            self.finger_move(id, px, py, outbox);
            return;
        }
        let slot = match self.fingers.iter().position(|f| !f.active) {
            Some(s) => s,
            None => return,
        };
        let gesture = self.next_gesture;
        self.next_gesture = self.next_gesture.wrapping_add(1).max(1);

        if self.mode == UiMode::Wave && self.wave_fullscreen && !self.power_menu_open {
            self.tap_ui(slot, id, gesture, px, py);
            self.wave_fullscreen = false;
            return;
        }

        // Chrome (back, home, power, mode tabs) sits above every menu. Overlays
        // used to eat those taps, so VIB / settings could not be left.
        let hit = if self.layout.nav.contains(px, py) {
            self.layout.hit(self.mode, px, py)
        } else if self.settings_picker.is_some() {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_)
            ) {
                base
            } else if self.layout.content.contains(px, py) {
                let n = self.settings_picker_count(self.settings_picker.unwrap());
                self.layout.hit_settings_picker(px, py, n)
            } else {
                base
            }
        } else if self.kaoss_color_picker_open {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_)
            ) {
                base
            } else if self.layout.content.contains(px, py) {
                self.layout.hit_kaoss_color_picker(px, py)
            } else {
                base
            }
        } else if self.kaoss_bpm_open {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_)
            ) {
                base
            } else if self.layout.content.contains(px, py) {
                self.layout.hit_kaoss_bpm(px, py, self.kaoss_bpm_numpad)
            } else {
                base
            }
        } else if self.kaoss_settings_open {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_)
            ) {
                base
            } else if self.layout.content.contains(px, py) {
                self.layout
                    .hit_kaoss_settings(px, py, self.kaoss_settings_scroll)
            } else {
                base
            }
        } else if self.fx_settings_open {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_) | Hit::PunchSet
            ) {
                base
            } else if self.layout.content.contains(px, py) {
                self.layout.hit_fx_settings(px, py)
            } else {
                base
            }
        } else if let Some(effect) = self.effects_edit {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_)
            ) {
                base
            } else if self.layout.content.contains(px, py) {
                let n = Self::effect_detail_params(effect).len();
                self.layout.hit_effects_edit(px, py, n)
            } else {
                base
            }
        } else if let Some(kind) = self.kaoss_picker {
            let base = self.layout.hit(self.mode, px, py);
            match base {
                Hit::KaossProg
                | Hit::KaossFav(_)
                | Hit::KaossScale
                | Hit::KaossKey
                | Hit::KaossOct
                | Hit::KaossOctUp
                | Hit::KaossOctDown
                | Hit::KaossHold
                | Hit::KaossFxHold
                | Hit::KaossPunchLink
                | Hit::KaossGate
                | Hit::KaossBpm
                | Hit::KaossBpmUp
                | Hit::KaossBpmDown
                | Hit::KaossBpmUp5
                | Hit::KaossBpmDown5
                | Hit::KaossFull
                | Hit::KaossShowAll
                | Hit::KaossChannel
                | Hit::KaossSettings
                | Hit::KaossWipeFx
                | Hit::KaossFxDest(_)
                | Hit::KaossViz
                | Hit::KaossOut
                | Hit::Drum { .. }
                | Hit::Division(_)
                | Hit::Nav(_)
                | Hit::NavBack
                | Hit::Power => base,
                _ => {
                    if matches!(kind, KaossPicker::Program) {
                        if let Some(filter_hit) = self.layout.hit_kaoss_prog_filter(px, py) {
                            filter_hit
                        } else if self.layout.kaoss.contains(px, py) {
                            Hit::ScrollArea(ScrollKind::KaossPicker)
                        } else {
                            base
                        }
                    } else if self.layout.kaoss.contains(px, py) {
                        Hit::ScrollArea(ScrollKind::KaossPicker)
                    } else {
                        base
                    }
                }
            }
        } else if self.power_menu_open {
            // The menu is painted over the current page. Do not let that page
            // (home tiles, especially) steal Shut down / Screen off.
            self.layout.hit_power_menu(px, py)
        } else if self.midi_panel_open {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_) | Hit::SeqRec
            ) {
                base
            } else {
                self.layout.hit_midi_panel(px, py)
            }
        } else if self.update_panel_open {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_) | Hit::SeqRec
            ) {
                base
            } else {
                self.layout.hit_update_panel(px, py)
            }
        } else if self.wifi_kb_open {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_) | Hit::SeqRec
            ) {
                base
            } else {
                self.layout
                    .hit_wifi_keyboard(px, py, self.wifi_kb_sym, self.wifi_kb_shift)
            }
        } else if self.wifi_panel_open {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_) | Hit::SeqRec
            ) {
                base
            } else {
                self.layout.hit_wifi_panel(px, py)
            }
        } else if self.mode == UiMode::Pads && self.pad_name_open {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_)
            ) {
                base
            } else {
                // Reuse the FM name keyboard geometry for pad naming.
                match self.layout.hit_fm_name(px, py) {
                    Hit::FmNameOk => Hit::PadsNameOk,
                    Hit::FmNameCancel => Hit::PadsNameCancel,
                    Hit::FmNameKey(index) => Hit::PadsNameKey(index),
                    other => other,
                }
            }
        } else if self.mode == UiMode::Fm && (self.fm_patches_open || self.fm_name_open) {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_)
            ) {
                base
            } else if self.fm_name_open {
                self.layout.hit_fm_name(px, py)
            } else {
                self.layout.hit_fm_patches(
                    px,
                    py,
                    jambox_core::FM_RECIPE_COUNT + self.fm_patches.len(),
                    self.fm_patch_scroll,
                )
            }
        } else if self.mode == UiMode::Synth && (self.synth_pick_a.is_some() || self.synth_vib_open)
        {
            self.layout
                .hit_synth_overlay(px, py, self.synth_vib_open, self.synth_pick_a.is_some())
        } else if self.mode == UiMode::Drums && self.kit_edit_open {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_)
            ) {
                base
            } else {
                self.layout.hit_kit_edit(px, py)
            }
        } else if self.mode == UiMode::Drums && self.kit_repeat_open {
            let base = self.layout.hit(self.mode, px, py);
            if matches!(
                base,
                Hit::Nav(_) | Hit::NavBack | Hit::Power | Hit::HomeTile(_)
            ) {
                base
            } else {
                self.layout.hit_kit_repeat(px, py)
            }
        } else if self.mode == UiMode::Home && self.layout.content.contains(px, py) {
            // EDIT + tiles go through the scroll engine so a drag on chrome or a
            // tile can scroll; a stationary release still taps. Editor mode keeps
            // tile reorder as a dedicated drag surface.
            if self.home_edit {
                let grid = self.home_grid();
                let edit = self.layout.home_edit_btn(self.home_scroll);
                if edit.intersects(self.layout.content) && edit.contains(px, py) {
                    Hit::ScrollArea(ScrollKind::Home)
                } else if let Some(index) = grid.index_at(px, py, self.home_scroll) {
                    Hit::HomeTileReorder(index)
                } else {
                    Hit::ScrollArea(ScrollKind::Home)
                }
            } else {
                Hit::ScrollArea(ScrollKind::Home)
            }
        } else if self.mode == UiMode::Wave {
            if self.layout.nav.contains(px, py) {
                self.layout.hit(self.mode, px, py)
            } else {
                crate::wave_viz::hit(self.layout.content, px, py, self.wave_setup)
            }
        } else if self.mode == UiMode::Songs && self.song_viz_open {
            Layout::hit_song_viz(px, py)
        } else if self.mode == UiMode::Dj && self.dj.picker.is_some() {
            self.layout.hit_dj_picker(px, py)
        } else if self.mode == UiMode::Log {
            let log_top = crate::layout::HUD_H + 70;
            let log_bottom = log_top + 18 * 10;
            if py >= log_top && py < log_bottom {
                Hit::ScrollArea(ScrollKind::Log)
            } else {
                self.layout.hit(self.mode, px, py)
            }
        } else if self.mode == UiMode::Chords && self.chords_overlay.is_some() {
            self.hit_chords_overlay(px, py)
        } else if self.mode == UiMode::Seq {
            self.layout
                .hit_seq(px, py, self.seq.backbone_grid_allowed())
        } else {
            self.layout.hit(self.mode, px, py)
        };
        let hit = self.filter_hit(hit);

        match hit {
            Hit::NavBack => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nav_back(outbox);
            }
            Hit::Nav(mode) => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                self.close_power_menu(false);
                self.push_nav_history(mode);
                self.switch_mode(mode, outbox);
            }
            Hit::HomeTile(mode) => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                self.push_nav_history(mode);
                self.switch_mode(mode, outbox);
            }
            Hit::HomeEdit => {
                self.tap_ui(slot, id, gesture, px, py);
                self.home_edit = !self.home_edit;
                self.status_line = if self.home_edit {
                    "drag tiles — top = first".into()
                } else {
                    "home layout saved".into()
                };
                if !self.home_edit {
                    self.mark_dirty();
                }
            }
            Hit::HomeTileReorder(index) => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::HomeTileDrag {
                        index,
                        start_px: px,
                        start_py: py,
                        dragging: false,
                    },
                    gate_on: false,
                };
            }
            Hit::Power => {
                self.tap_ui(slot, id, gesture, px, py);
                if self.power_menu_open {
                    self.close_power_menu(true);
                } else {
                    self.open_power_menu();
                }
            }
            Hit::PowerShutdown => {
                self.tap_ui(slot, id, gesture, px, py);
                self.run_pi_power("poweroff", outbox);
            }
            Hit::PowerReboot => {
                self.tap_ui(slot, id, gesture, px, py);
                self.run_pi_power("reboot", outbox);
            }
            Hit::PowerScreenOff => {
                self.tap_ui(slot, id, gesture, px, py);
                self.close_power_menu(true);
                self.show_screensaver();
                self.status_line = "screen off — tap to wake".into();
            }
            Hit::PowerBlankCycle => {
                self.tap_ui(slot, id, gesture, px, py);
                self.screensaver.timeout_sec =
                    screensaver::next_timeout_preset(self.screensaver.timeout_sec);
                self.screensaver.poke();
                let label = screensaver::timeout_label_dynamic(self.screensaver.timeout_sec);
                self.status_line = format!("burn-in guard → {label}");
                self.push_log(self.status_line.clone());
                self.mark_dirty();
            }
            Hit::Kaoss { x, y } => {
                // Linked Punch strip owns the right edge so notes stay on the
                // play surface — pad = instrument, Punch = rack.
                if let Some(index) = self.kaoss_punch_link {
                    if self.layout.in_kaoss_punch_strip(px, py) {
                        self.fingers[slot] = Finger {
                            active: true,
                            id,
                            gesture,
                            x,
                            y,
                            px,
                            py,
                            surface: Surface::KaossPunchStrip { index },
                            gate_on: false,
                        };
                        self.begin_kaoss_punch_strip(index, py, outbox);
                        return;
                    }
                }
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x,
                    y,
                    px,
                    py,
                    surface: Surface::Kaoss,
                    gate_on: false,
                };
                self.watch_kaoss_full_exit(py, true);
                self.begin_kaoss_touch(gesture, x, y, outbox);
            }
            Hit::KaossPunchLink => {
                self.tap_ui(slot, id, gesture, px, py);
                self.cycle_kaoss_punch_link();
            }
            Hit::Drum { index, note } => {
                if self.mode == UiMode::Drums {
                    self.kit_selected = index;
                    self.kit_all_drums = false;
                    if self.kit_edit_open {
                        self.kit_wave_dirty = true;
                    }
                }
                let repeating = self.begin_screen_drum(note, gesture, outbox);
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::Drum {
                        note,
                        repeat: repeating,
                    },
                    gate_on: false,
                };
            }
            Hit::KitRepeatLock => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_drum_repeat_lock(outbox);
            }
            Hit::KitNoteRepeat => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_kit_repeat();
            }
            Hit::Division(index) => {
                self.apply_drum_repeat(RepeatDivisionChoice::from_index(index), outbox);
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
            }
            Hit::PhrasePad(index) => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::Phrase { slot: index },
                    gate_on: false,
                };
                if self.seq_to_pad_armed {
                    self.finish_seq_to_pad(index, outbox);
                } else if self.pads_edit && self.pads_clear_armed {
                    self.clear_phrase(index, outbox);
                } else if self.pads_edit && self.pads_mode_armed {
                    self.pads_selected = index;
                    self.pads_mode_armed = false;
                    self.toggle_phrase_trig(outbox);
                } else if self.pads_edit && self.pads_recording.is_some() {
                    let slot = self.pads_recording.unwrap_or(index);
                    self.status_line = format!("{} recording…", phrases::pad_label(slot));
                } else if self.pads_edit {
                    self.pads_selected = index;
                    self.status_line = format!(
                        "{} · {} · gain {:.1}",
                        phrases::pad_label(index),
                        if self.phrases[index].empty {
                            "empty"
                        } else if self.phrases[index].loop_mode {
                            "LOOP"
                        } else {
                            "1SHOT"
                        },
                        self.phrases[index].gain
                    );
                } else {
                    self.toggle_phrase(index, outbox);
                }
            }
            Hit::PadsPlayView => {
                self.tap_ui(slot, id, gesture, px, py);
                self.pads_edit = false;
                self.pads_clear_armed = false;
                self.pads_mode_armed = false;
                self.hide_pads_edit_chrome();
                self.status_line = "pads PLAY".into();
            }
            Hit::PadsEditView => {
                self.tap_ui(slot, id, gesture, px, py);
                self.pads_edit = true;
                self.show_pads_edit_chrome();
                self.status_line = "pads EDIT — CLEAR/MODE/REC/VOL, or TRIG for loop/1shot".into();
            }
            Hit::PadsClearArm => {
                self.tap_ui(slot, id, gesture, px, py);
                if !self.pads_edit {
                    self.status_line = "switch to EDIT first".into();
                } else {
                    self.pads_clear_armed = !self.pads_clear_armed;
                    self.pads_mode_armed = false;
                    self.status_line = if self.pads_clear_armed {
                        "CLEAR armed — tap a pad".into()
                    } else {
                        "CLEAR disarmed".into()
                    };
                }
            }
            Hit::PadsTrig => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_phrase_trig(outbox);
            }
            Hit::PadsModeArm => {
                self.tap_ui(slot, id, gesture, px, py);
                if !self.pads_edit {
                    self.status_line = "switch to EDIT first".into();
                } else {
                    self.pads_mode_armed = !self.pads_mode_armed;
                    self.pads_clear_armed = false;
                    self.status_line = if self.pads_mode_armed {
                        "MODE armed — tap pad to toggle LOOP/1SHOT".into()
                    } else {
                        "MODE disarmed".into()
                    };
                }
            }
            Hit::PadsRec => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_pad_record(outbox);
            }
            Hit::PadsVolUp => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_pad_gain(phrases::PHRASE_GAIN_STEP, outbox);
            }
            Hit::PadsVolDown => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_pad_gain(-phrases::PHRASE_GAIN_STEP, outbox);
            }
            Hit::PadsVoice => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_pads_voice(outbox);
            }
            Hit::PadsName => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_pad_name();
            }
            Hit::PadsNameOk => {
                self.tap_ui(slot, id, gesture, px, py);
                self.commit_pad_name();
            }
            Hit::PadsNameCancel => {
                self.tap_ui(slot, id, gesture, px, py);
                self.pad_name_open = false;
                let index = self.pads_selected.min(15);
                self.status_line = phrases::pad_title(index, &self.phrases[index]);
                self.mark_dirty();
            }
            Hit::PadsNameKey(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.type_pad_name(index);
            }
            Hit::PadsChannel => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_settings_picker(SettingsPicker::PadsChannel);
            }
            Hit::PadsSynth => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_pads_local_synth();
            }
            Hit::ClipQuantize => {
                self.tap_ui(slot, id, gesture, px, py);
                self.clip_quantize = self.clip_quantize.cycle();
                self.status_line = format!(
                    "clips lock to {}",
                    match self.clip_quantize {
                        ClipQuantize::Off => "now",
                        ClipQuantize::Beat => "the next beat",
                        ClipQuantize::Bar => "the next bar",
                    }
                );
                self.mark_dirty();
            }
            Hit::PadsOut => {
                self.tap_ui(slot, id, gesture, px, py);
                self.pads_out = self.pads_out.cycle();
                outbox.emit_mode("clips", self.pads_out.wire());
                self.status_line = self.pads_out.label().into();
                self.push_log(format!("pads {}", self.pads_out.label()));
                self.mark_dirty();
            }
            Hit::StopAllClips => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                outbox.stop_all_clips();
                self.phrase_playing = [false; 16];
                self.status_line = "stop all clips".into();
            }
            Hit::SynthWaveA => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_synth_pick(true);
            }
            Hit::SynthWaveB => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_synth_pick(false);
            }
            Hit::SynthSwap => {
                self.tap_ui(slot, id, gesture, px, py);
                self.swap_morph_pair(outbox);
            }
            Hit::SynthSaveAs => {
                self.tap_ui(slot, id, gesture, px, py);
                self.save_voice_as(outbox);
            }
            Hit::SynthVib => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_vib_menu();
            }
            Hit::SynthOctDown => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_synth_octave(-1);
            }
            Hit::SynthOctUp => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_synth_octave(1);
            }
            Hit::ScopeMode => {
                self.tap_ui(slot, id, gesture, px, py);
                self.scope_live = !self.scope_live;
            }
            Hit::SynthVibAlways => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_vibrato_always(outbox);
            }
            Hit::SynthVibDepthUp => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_vibrato_depth(0.10, outbox);
            }
            Hit::SynthVibDepthDown => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_vibrato_depth(-0.10, outbox);
            }
            Hit::SynthVibRateUp => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_vibrato_rate(0.5, outbox);
            }
            Hit::SynthVibRateDown => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_vibrato_rate(-0.5, outbox);
            }
            Hit::DrumMacro(index) | Hit::KitSlider(index) => {
                // Lock the edit target at grab time so a later pad hit (or
                // kit_selected change) cannot retarget the same finger onto
                // kick and leave snare's LEVEL looking "lost".
                let drum = if self.kit_all_drums {
                    None
                } else {
                    Some(self.selected_drum_model().index() as u8)
                };
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::KitSlider { index, drum },
                    gate_on: false,
                };
                self.apply_kit_slider(index, py, false, drum, outbox);
            }
            Hit::KitWave => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kit_repeat_open = false;
                self.open_kit_edit();
            }
            Hit::KitPlay => {
                self.tap_ui(slot, id, gesture, px, py);
                self.audition_selected_drum(outbox);
            }
            Hit::KitAllDrums => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kit_all_drums = true;
                self.drum_group_macros = self.edit_source_macros();
                self.fx_target = FxEditTarget::DrumGroup;
                if self.kit_edit_open {
                    self.kit_wave_dirty = true;
                }
                self.status_line = "ALL DRUMS — sliders reshape the whole kit".into();
                self.mark_dirty();
            }
            Hit::ScrollArea(kind) => {
                self.scroll_coast = None;
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::ScrollDrag(ScrollGesture::begin(
                        kind,
                        px,
                        py,
                        self.scroll_offset(kind),
                    )),
                    gate_on: false,
                };
            }
            Hit::SynthPickDone => {
                self.tap_ui(slot, id, gesture, px, py);
                self.synth_pick_a = None;
                self.synth_vib_open = false;
                self.status_line.clear();
            }
            Hit::SynthSlider(index) => {
                let now = Instant::now();
                let double = matches!(
                    self.synth_slider_tap,
                    Some((prev, at))
                        if prev == index && now.duration_since(at) <= Self::SLIDER_DOUBLE_TAP
                );
                if double {
                    self.synth_slider_tap = None;
                    self.tap_ui(slot, id, gesture, px, py);
                    let neutral = Self::synth_slider_neutral(index);
                    self.set_synth_slider_unit(index, neutral, false, outbox);
                } else {
                    self.synth_slider_tap = Some((index, now));
                    self.fingers[slot] = Finger {
                        active: true,
                        id,
                        gesture,
                        x: 0.0,
                        y: 0.0,
                        px,
                        py,
                        surface: Surface::SynthSlider { index },
                        gate_on: false,
                    };
                    self.apply_synth_slider(index, px, py, false, outbox);
                }
            }
            Hit::FmRecipe(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.select_fm_recipe(index, outbox);
            }
            Hit::FmPatches => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_fm_patches();
            }
            Hit::FmPatchDone => {
                self.tap_ui(slot, id, gesture, px, py);
                self.fm_patches_open = false;
                self.status_line = self.fm_patch_name.clone();
                self.mark_dirty();
            }
            Hit::FmPatchDelete => {
                self.tap_ui(slot, id, gesture, px, py);
                self.delete_selected_fm_patch(outbox);
            }
            Hit::FmGraphBg => {
                self.tap_ui(slot, id, gesture, px, py);
                if let Some((from, to)) = self.layout.fm_link_hit(px, py, &self.fm_matrix) {
                    self.erase_fm_link(from, to, outbox);
                } else {
                    self.status_line = "tap a wire to erase · CLEAR all".into();
                    self.mark_dirty();
                }
            }
            Hit::FmNameOk => {
                self.tap_ui(slot, id, gesture, px, py);
                self.commit_fm_name();
            }
            Hit::FmNameCancel => {
                self.tap_ui(slot, id, gesture, px, py);
                self.fm_name_open = false;
                self.status_line = self.fm_patch_name.clone();
                self.mark_dirty();
            }
            Hit::FmNameKey(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.type_fm_name(index);
            }
            Hit::FmOp(index) => {
                // Feedback rings sit inside the op hit pad. Treat a tap on the
                // halo as erase so self-loops are deletable without CLEAR/redraw.
                let feedback = self.fm_matrix[index][index];
                if self.layout.fm_on_feedback_ring(px, py, index, feedback) {
                    self.tap_ui(slot, id, gesture, px, py);
                    self.erase_fm_link(index, index, outbox);
                } else {
                    self.fingers[slot] = Finger {
                        active: true,
                        id,
                        gesture,
                        x: 0.0,
                        y: 0.0,
                        px,
                        py,
                        surface: Surface::FmGraph { from: index },
                        gate_on: false,
                    };
                }
            }
            Hit::FmClear => {
                self.tap_ui(slot, id, gesture, px, py);
                self.clear_fm_links(outbox);
            }
            Hit::FmUndo => {
                self.tap_ui(slot, id, gesture, px, py);
                self.undo_fm(outbox);
            }
            Hit::FmSave => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_fm_name();
            }
            Hit::FmMono => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_fm_mono(outbox);
            }
            Hit::EngMono => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_acid_mono(outbox);
            }
            Hit::FmUser => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_fm_patches();
            }
            Hit::FmSlider(index) => {
                let now = Instant::now();
                let double = matches!(
                    self.fm_slider_tap,
                    Some((prev, at)) if prev == index && now.duration_since(at) <= Self::SLIDER_DOUBLE_TAP
                );
                if double {
                    self.fm_slider_tap = None;
                    self.tap_ui(slot, id, gesture, px, py);
                    self.set_fm_slider_unit(index, 0.0, outbox);
                } else {
                    self.fm_slider_tap = Some((index, now));
                    self.fingers[slot] = Finger {
                        active: true,
                        id,
                        gesture,
                        x: 0.0,
                        y: 0.0,
                        px,
                        py,
                        surface: Surface::FmSlider { index },
                        gate_on: false,
                    };
                    self.apply_fm_slider(index, py, outbox);
                }
            }
            Hit::BrPreset(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.select_br_preset(index, outbox);
            }
            Hit::BrPage(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.br_page = index % Layout::BR_PAGE_COUNT;
                self.status_line = jambox_core::BR_PAGE_LABELS[self.br_page].into();
                self.mark_dirty();
            }
            Hit::BrSlider(index) => {
                let now = Instant::now();
                let double = matches!(
                    self.br_slider_tap,
                    Some((prev, at)) if prev == index && now.duration_since(at) <= Self::SLIDER_DOUBLE_TAP
                );
                if double {
                    self.br_slider_tap = None;
                    self.tap_ui(slot, id, gesture, px, py);
                    self.set_br_slider_unit(index, self.br_slider_default(index), outbox);
                } else {
                    self.br_slider_tap = Some((index, now));
                    self.fingers[slot] = Finger {
                        active: true,
                        id,
                        gesture,
                        x: 0.0,
                        y: 0.0,
                        px,
                        py,
                        surface: Surface::BrSlider { index },
                        gate_on: false,
                    };
                    self.apply_br_slider(index, px, py, outbox);
                }
            }
            Hit::EngPrev => {
                self.tap_ui(slot, id, gesture, px, py);
                self.eng_step_engine(-1, outbox);
                self.mark_dirty();
            }
            Hit::EngNext => {
                self.tap_ui(slot, id, gesture, px, py);
                self.eng_step_engine(1, outbox);
                self.mark_dirty();
            }
            Hit::EngSlider(index) => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::EngSlider { index },
                    gate_on: false,
                };
                self.apply_eng_slider(index, px, py, outbox);
            }
            Hit::SpaceSlider(index) => {
                let now = Instant::now();
                let double = matches!(
                    self.space_slider_tap,
                    Some((prev, at)) if prev == index && now.duration_since(at) <= Self::SLIDER_DOUBLE_TAP
                );
                if double {
                    self.space_slider_tap = None;
                    self.tap_ui(slot, id, gesture, px, py);
                    self.set_space_slider_unit(index, Self::space_slider_default(index), outbox);
                } else {
                    self.space_slider_tap = Some((index, now));
                    self.fingers[slot] = Finger {
                        active: true,
                        id,
                        gesture,
                        x: 0.0,
                        y: 0.0,
                        px,
                        py,
                        surface: Surface::SpaceSlider { index },
                        gate_on: false,
                    };
                    self.apply_space_slider(index, px, py, outbox);
                }
            }
            Hit::SpacePad => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::SpacePad,
                    gate_on: false,
                };
                self.apply_space_pad(px, py, outbox);
            }
            Hit::SynthKey { note } => {
                if self.hardware_keybed_connected() {
                    return;
                }
                let note = self.transpose_synth_key(note);
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::SynthKey { note },
                    gate_on: false,
                };
                // Two fingers on the same key share one MIDI note — only the
                // first contact sounds it; later ones just claim ownership.
                if !self.synth_note_held_elsewhere(slot, note) {
                    outbox.note_on(0, note, 110);
                    if self.mode != UiMode::Arp {
                        self.seq.push_note(true, 0, note, 110);
                        self.push_pad_rec(true, 0, note, 110);
                    }
                }
            }
            Hit::KaossProg => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_kaoss_picker(KaossPicker::Program);
            }
            Hit::KaossFav(slot_i) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.tap_kaoss_fav(slot_i as usize, outbox);
            }
            Hit::KaossScale => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_kaoss_picker(KaossPicker::Scale);
            }
            Hit::KaossKey => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_kaoss_picker(KaossPicker::Key);
            }
            Hit::KaossOct => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_kaoss_picker(KaossPicker::Octave);
            }
            Hit::KaossOctDown => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_kaoss_root_octave(-1, outbox);
            }
            Hit::KaossOctUp => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_kaoss_root_octave(1, outbox);
            }
            Hit::KaossHold => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_kaoss_hold(outbox);
            }
            Hit::KaossFxHold => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_kaoss_fx_hold(outbox);
            }
            Hit::KaossGate => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_kaoss_picker(KaossPicker::Gate);
            }
            Hit::KaossBpmUp => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_kaoss_bpm(1.0, outbox);
            }
            Hit::KaossBpmDown => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_kaoss_bpm(-1.0, outbox);
            }
            Hit::KaossBpmUp5 => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_kaoss_bpm(5.0, outbox);
            }
            Hit::KaossBpmDown5 => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_kaoss_bpm(-5.0, outbox);
            }
            Hit::KaossBpmUp10 => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_kaoss_bpm(10.0, outbox);
            }
            Hit::KaossBpmDown10 => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_kaoss_bpm(-10.0, outbox);
            }
            Hit::KaossBpm => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_kaoss_bpm();
            }
            Hit::KaossBpmValue => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_kaoss_bpm_numpad();
            }
            Hit::KaossBpmDone => {
                self.tap_ui(slot, id, gesture, px, py);
                self.close_kaoss_bpm();
            }
            Hit::KaossBpmDigit(digit) => {
                self.tap_ui(slot, id, gesture, px, py);
                if self.kaoss_bpm_digits.len() < 3 {
                    self.kaoss_bpm_digits.push(char::from(b'0' + digit));
                    self.mark_dirty();
                }
            }
            Hit::KaossBpmBackspace => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_bpm_digits.pop();
                self.mark_dirty();
            }
            Hit::KaossBpmOk => {
                self.tap_ui(slot, id, gesture, px, py);
                self.apply_kaoss_bpm_entry(outbox);
            }
            Hit::KaossBpmCancel => {
                self.tap_ui(slot, id, gesture, px, py);
                self.close_kaoss_bpm_numpad();
            }
            Hit::KaossFull => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_picker = None;
                self.sync_kaoss_prog_favs_layout();
                if self.kaoss_full {
                    self.leave_kaoss_full();
                } else {
                    self.kaoss_full = true;
                    self.kaoss_full_exit_since = None;
                    self.layout.apply_kaoss_full(true);
                    self.status_line = "hold bottom edge to exit".into();
                    self.mark_dirty();
                }
            }
            Hit::KaossShowAll => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_show_all = !self.kaoss_show_all;
                self.status_line = if self.kaoss_show_all {
                    "SHOW ALL programs".into()
                } else {
                    "starter programs".into()
                };
                self.mark_dirty();
            }
            Hit::KaossSettings => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_kaoss_settings();
            }
            Hit::KaossViz | Hit::KaossVizCells => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_viz_style = crate::kaoss_viz::KaossVizStyle::Cells;
                self.status_line = format!(
                    "PAD VIZ: CELLS · {}",
                    crate::kaoss_viz::pad_color_label(self.kaoss_mono_color)
                );
                self.mark_dirty();
            }
            Hit::KaossVizGlow => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_viz_style = crate::kaoss_viz::KaossVizStyle::Glow;
                self.status_line = format!(
                    "PAD VIZ: GLOW · {}",
                    crate::kaoss_viz::pad_color_label(self.kaoss_mono_color)
                );
                self.mark_dirty();
            }
            Hit::KaossColor => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_kaoss_color_picker();
            }
            Hit::KaossColorPick(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_mono_color = index % crate::kaoss_viz::pad_color_count();
                self.status_line = format!(
                    "PAD COLOR → {}",
                    crate::kaoss_viz::pad_color_label(self.kaoss_mono_color)
                );
                self.mark_dirty();
            }
            Hit::KaossColorDone => {
                self.tap_ui(slot, id, gesture, px, py);
                self.close_kaoss_color_picker();
            }
            Hit::KaossAxes => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_show_axis_labels = !self.kaoss_show_axis_labels;
                self.status_line = if self.kaoss_show_axis_labels {
                    "axis labels ON".into()
                } else {
                    "axis labels OFF".into()
                };
                self.mark_dirty();
            }
            Hit::KaossGridLines => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_show_grid_lines = !self.kaoss_show_grid_lines;
                self.status_line = if self.kaoss_show_grid_lines {
                    "grid lines ON".into()
                } else {
                    "grid lines OFF".into()
                };
                self.mark_dirty();
            }
            Hit::KaossGridWidthUp => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_grid_width = (self.kaoss_grid_width + 1).clamp(1, 6);
                self.status_line = format!("grid {} px", self.kaoss_grid_width);
                self.mark_dirty();
            }
            Hit::KaossGridWidthDown => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_grid_width = (self.kaoss_grid_width - 1).clamp(1, 6);
                self.status_line = format!("grid {} px", self.kaoss_grid_width);
                self.mark_dirty();
            }
            Hit::KaossWipeFx => {
                self.tap_ui(slot, id, gesture, px, py);
                self.wipe_kaoss_fx(outbox);
            }
            Hit::KaossFxDest(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_fx_target =
                    session::KaossFxTarget::ALL[index as usize % session::KaossFxTarget::ALL.len()];
                self.status_line = format!("kaoss FX → {}", self.kaoss_fx_target.label());
                self.mark_dirty();
            }
            Hit::KaossChannel => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_channel = (self.kaoss_channel + 1) & 0x0f;
                self.status_line = format!("kaoss CH {}", self.kaoss_channel + 1);
                self.mark_dirty();
            }
            Hit::KaossChannelPick(ch) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_channel = ch.min(15);
                self.status_line = format!("kaoss CH {}", self.kaoss_channel + 1);
                self.mark_dirty();
            }
            Hit::KaossOut => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_out = self.kaoss_out.cycle();
                outbox.emit_mode("kaoss", self.kaoss_out.wire());
                self.status_line = self.kaoss_out.label().into();
                self.push_log(format!("kaoss {}", self.kaoss_out.label()));
                self.mark_dirty();
            }
            Hit::KaossOutPick(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_out = OutMode::ALL[index % OutMode::ALL.len()];
                outbox.emit_mode("kaoss", self.kaoss_out.wire());
                self.status_line = self.kaoss_out.label().into();
                self.push_log(format!("kaoss {}", self.kaoss_out.label()));
                self.mark_dirty();
            }
            Hit::KaossPicker(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.apply_kaoss_picker(index, outbox);
            }
            Hit::KaossProgFilter(filter) => {
                self.tap_ui(slot, id, gesture, px, py);
                if self.kaoss_prog_filter != filter {
                    self.kaoss_prog_filter = filter;
                    self.kaoss_picker_scroll = 0;
                    self.status_line = format!("programs · {}", filter.label());
                    self.mark_dirty();
                }
            }
            Hit::KaossPickerClose => {
                self.tap_ui(slot, id, gesture, px, py);
                self.kaoss_picker = None;
                self.sync_kaoss_prog_favs_layout();
            }
            Hit::SeqRec => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                let action = self.seq.toggle_record();
                self.apply_seq_action(action, outbox);
            }
            Hit::SeqPlay => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                let action = self.seq.toggle_play();
                self.apply_seq_action(action, outbox);
                self.status_line = self.seq.status.clone();
                self.mark_dirty();
            }
            Hit::SeqKeep => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                let action = self.seq.keep();
                self.apply_seq_action(action, outbox);
            }
            Hit::SeqDrop => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                let action = self.seq.drop();
                self.apply_seq_action(action, outbox);
            }
            Hit::SeqUndo => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                let action = self.seq.undo();
                self.apply_seq_action(action, outbox);
            }
            Hit::SeqLenDouble => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                let action = self.seq.double_len();
                self.apply_seq_action(action, outbox);
            }
            Hit::SeqLenHalve => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                let action = self.seq.halve_len();
                self.apply_seq_action(action, outbox);
            }
            Hit::SeqExtend => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                self.seq.toggle_extend();
                self.status_line = self.seq.status.clone();
            }
            Hit::SeqCue => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                let action = self.seq.toggle_cue_beep();
                self.apply_seq_action(action, outbox);
                self.mark_dirty();
            }
            Hit::SeqRecSource(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                let source = crate::seq::SeqRecordSource::ALL
                    [index as usize % crate::seq::SeqRecordSource::ALL.len()];
                if self.seq.record_source != source {
                    self.seq.record_source = source;
                    self.status_line = source.status_line().into();
                    self.mark_dirty();
                }
            }
            Hit::SeqStop => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                let action = self.seq.stop_all();
                self.apply_seq_action(action, outbox);
            }
            Hit::SeqClear => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                let action = self.seq.clear();
                self.apply_seq_action(action, outbox);
            }
            Hit::SeqBpmUp => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                self.seq.nudge_bpm(1.0);
                outbox.tempo(self.seq.bpm);
                self.bpm = self.seq.bpm;
                self.status_line = self.seq.status.clone();
                self.mark_dirty();
            }
            Hit::SeqBpmDown => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                self.seq.nudge_bpm(-1.0);
                outbox.tempo(self.seq.bpm);
                self.bpm = self.seq.bpm;
                self.status_line = self.seq.status.clone();
                self.mark_dirty();
            }
            Hit::SeqBackboneGridMode => {
                self.tap_ui(slot, id, gesture, px, py);
                if self.mode == UiMode::SeqGrid {
                    self.nav_back(outbox);
                } else if self.seq.backbone_grid_allowed() {
                    self.push_nav_history(UiMode::SeqGrid);
                    self.switch_mode(UiMode::SeqGrid, outbox);
                    self.status_line =
                        "BACKBONE GRID — tap cells · PLAY/STOP · DONE or ← BACK".into();
                } else {
                    self.status_line = "GRID needs a locked backbone".into();
                }
                self.mark_dirty();
            }
            Hit::SeqBackboneGrid { step, model: row } => {
                let profile = &self.controller_profile;
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                if self.mode != UiMode::SeqGrid {
                    self.status_line = "open GRID first".into();
                    self.mark_dirty();
                    return;
                }
                let row = row.min(self.seq.backbone_grid_row_models().len().saturating_sub(1));
                let action = self.seq.toggle_backbone_grid_cell(step, row, profile);
                self.apply_seq_action(action, outbox);
                self.status_line = self.seq.status.clone();
                self.mark_dirty();
            }
            Hit::SeqToPad => {
                self.tap_ui(slot, id, gesture, px, py);
                self.arm_seq_to_pad(outbox);
            }
            Hit::SeqAllOff => {
                self.tap_ui(slot, id, gesture, px, py);
                self.disable_arp(outbox);
                outbox.all_notes_off();
                outbox.stop_all_clips();
                self.phrase_playing = [false; 16];
                self.status_line = "all off".into();
            }
            Hit::PresetSlot(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.preset_selected = index;
                let dir = presets::presets_dir_from_env();
                self.preset_occupied = presets::list_occupied(&dir);
                if self.preset_occupied[index] {
                    self.load_preset(index, outbox);
                } else {
                    self.status_line = format!("slot {} empty — SAVE first", index + 1);
                }
            }
            Hit::PresetSave => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                self.save_preset(self.preset_selected);
            }
            Hit::PresetLoad => {
                self.tap_ui(slot, id, gesture, px, py);
                self.load_preset(self.preset_selected, outbox);
            }
            Hit::PresetDelete => {
                self.tap_ui(slot, id, gesture, px, py);
                self.delete_preset(self.preset_selected);
            }
            Hit::PresetFactory => {
                self.tap_ui(slot, id, gesture, px, py);
                self.factory_reset_synth(outbox);
            }
            Hit::LibraryBtn(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.fire_library_button(index, outbox);
            }
            Hit::Browser(hit) => {
                self.on_browser_hit(hit, slot, id, gesture, px, py, outbox);
            }
            Hit::DjPad(index) if self.dj.picker.is_some() => {
                self.tap_ui(slot, id, gesture, px, py);
                self.dj.flash_pad(index);
                if let Some(action) = crate::dj::BrowseAction::for_cell(index) {
                    self.dj_browse(action, outbox);
                }
                self.mark_dirty();
            }
            Hit::DjPad(index) => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::DjPad { index },
                    gate_on: false,
                };
                self.dj.pad(index, true, outbox);
                self.mark_dirty();
            }
            Hit::DjSlider(index) => {
                let now = Instant::now();
                let double = matches!(
                    self.dj.slider_tap,
                    Some((prev, at)) if prev == index && now.duration_since(at) <= Self::SLIDER_DOUBLE_TAP
                );
                if double {
                    self.dj.slider_tap = None;
                    self.tap_ui(slot, id, gesture, px, py);
                    self.dj.reset_slider(index, outbox);
                    self.mark_dirty();
                } else {
                    self.dj.slider_tap = Some((index, now));
                    self.fingers[slot] = Finger {
                        active: true,
                        id,
                        gesture,
                        x: 0.0,
                        y: 0.0,
                        px,
                        py,
                        surface: Surface::DjSlider { index },
                        gate_on: false,
                    };
                    self.dj.start_tempo_drag(index, px);
                    self.apply_dj_slider(index, px, outbox);
                }
            }
            Hit::DjLoad(deck) => {
                self.tap_ui(slot, id, gesture, px, py);
                let loaded = self.status.dj.decks[(deck as usize).min(1)].loaded;
                let tap = self.dj.tap_load(
                    deck,
                    loaded,
                    Instant::now(),
                    Self::SLIDER_DOUBLE_TAP,
                    outbox,
                );
                match tap {
                    crate::dj::LoadTap::OpenNow => self.open_dj_picker(deck),
                    crate::dj::LoadTap::Restart => {
                        self.status_line = format!(
                            "deck {} back to the start",
                            crate::dj::deck_letter(deck as usize)
                        );
                    }
                    crate::dj::LoadTap::Pending => {}
                }
                self.mark_dirty();
            }
            Hit::DjScrub(deck) => {
                if self.status.dj.decks[(deck as usize).min(1)].loaded {
                    self.fingers[slot] = Finger {
                        active: true,
                        id,
                        gesture,
                        x: 0.0,
                        y: 0.0,
                        px,
                        py,
                        surface: Surface::DjScrub { deck },
                        gate_on: false,
                    };
                    let pos = self.layout.dj_scrub_pos(deck as usize, px);
                    self.dj.scrub_to(deck, pos);
                    self.mark_dirty();
                } else {
                    self.tap_ui(slot, id, gesture, px, py);
                }
            }
            Hit::DjLoopChip(deck) => {
                self.tap_ui(slot, id, gesture, px, py);
                let status = self.status.dj;
                let exp = self.dj.cycle_loop_base(&status, deck as usize, outbox);
                self.status_line = format!(
                    "deck {} loop {} beats",
                    crate::dj::deck_letter(deck as usize),
                    jambox_core::loop_label(exp)
                );
                self.mark_dirty();
            }
            Hit::SongPlay => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                self.play_selected_song(outbox);
            }
            Hit::SongStop => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                outbox.clip_stop(SONG_CLIP_SLOT, "off");
                self.stop_song_clock();
                self.status_line = "song stop".into();
            }
            Hit::SongViz => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_song_viz();
            }
            Hit::SongVizClose => {
                self.tap_ui(slot, id, gesture, px, py);
                self.close_song_viz();
            }
            Hit::SongLoop => {
                self.tap_ui(slot, id, gesture, px, py);
                self.song_loop = !self.song_loop;
                self.status_line = if self.song_loop {
                    "song LOOP".into()
                } else {
                    "song ONESHOT".into()
                };
            }
            Hit::SongDelete => {
                self.tap_ui(slot, id, gesture, px, py);
                self.delete_selected_song();
            }
            Hit::SongBpmUp => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_kaoss_bpm(1.0, outbox);
            }
            Hit::SongBpmDown => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_kaoss_bpm(-1.0, outbox);
            }
            Hit::SongSaveSeq => {
                self.tap_ui(slot, id, gesture, px, py);
                self.save_seq_as_song();
            }
            Hit::SongOut => {
                self.tap_ui(slot, id, gesture, px, py);
                self.song_out = self.song_out.cycle();
                outbox.emit_mode("clips", self.song_out.wire());
                self.status_line = self.song_out.label().into();
                self.push_log(format!("song {}", self.song_out.label()));
                self.mark_dirty();
            }
            Hit::SettingsPanic => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                outbox.panic();
                self.panic_ui_state(outbox);
                self.status_line = "PANIC".into();
                self.push_log("panic");
            }
            Hit::SettingsAllOff => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::UiTap,
                    gate_on: false,
                };
                self.disable_arp(outbox);
                outbox.all_notes_off();
                self.status_line = "all notes off".into();
                self.push_log("all notes off");
            }
            Hit::SettingsFullVel => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_full_vel(outbox);
            }
            Hit::SettingsKaossYBend => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_settings_picker(SettingsPicker::KaossYBend);
            }
            Hit::SettingsKaossYVel => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_settings_picker(SettingsPicker::KaossYVel);
            }
            Hit::SettingsScale => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_settings_picker(SettingsPicker::Scale);
            }
            Hit::SettingsPickerPick(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.apply_settings_picker(index, outbox);
            }
            Hit::SettingsPickerDone => {
                self.tap_ui(slot, id, gesture, px, py);
                self.close_settings_picker();
            }
            Hit::SettingsMidi => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_midi_panel();
            }
            Hit::MidiClose => {
                self.tap_ui(slot, id, gesture, px, py);
                self.close_midi_panel();
            }
            Hit::MidiSource(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.midi_assign_pick = index % midi_core::MidiSource::ALL.len();
                self.status_line = format!(
                    "{} → {}",
                    midi_core::MidiSource::from_index(self.midi_assign_pick).title(),
                    self.midi_dest_for(self.midi_assign_pick).title()
                );
                self.mark_dirty();
            }
            Hit::MidiRange(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.toggle_midi_range(index, outbox);
            }
            Hit::MidiDest(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                if let Some(dest) = midi_core::MidiDest::ALL.get(index).copied() {
                    self.set_midi_dest(self.midi_assign_pick, dest, outbox);
                }
            }
            Hit::SettingsAudio => {
                self.tap_ui(slot, id, gesture, px, py);
                outbox.audio_devices();
                self.open_settings_picker(SettingsPicker::AudioOut);
            }
            Hit::SettingsAudioIn => {
                self.tap_ui(slot, id, gesture, px, py);
                outbox.audio_devices();
                self.open_settings_picker(SettingsPicker::AudioIn);
            }
            Hit::FxTarget => {
                self.tap_ui(slot, id, gesture, px, py);
                self.cycle_fx_target();
            }
            Hit::FxVoiceScope => {
                self.tap_ui(slot, id, gesture, px, py);
                self.cycle_fx_voice_scope();
            }
            Hit::FxSlider(index) => {
                let now = Instant::now();
                let double = matches!(
                    self.fx_slider_tap,
                    Some((prev, at)) if prev == index && now.duration_since(at) <= Self::SLIDER_DOUBLE_TAP
                );
                if double {
                    self.fx_slider_tap = None;
                    self.tap_ui(slot, id, gesture, px, py);
                    self.set_fx_slider_unit(index, 0.0, outbox);
                } else {
                    self.fx_slider_tap = Some((index, now));
                    self.fingers[slot] = Finger {
                        active: true,
                        id,
                        gesture,
                        x: 0.0,
                        y: 0.0,
                        px,
                        py,
                        surface: Surface::FxSlider { index },
                        gate_on: false,
                    };
                    self.apply_fx_slider(index, px, py, false, outbox);
                }
            }
            Hit::EffectEdit(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.effects_edit = Some(index.min(Layout::FX_INSERT_COUNT - 1));
                self.status_line = format!(
                    "{} edit",
                    Self::FX_INSERT_LABELS[index.min(Layout::FX_INSERT_COUNT - 1)].to_ascii_lowercase()
                );
                self.mark_dirty();
            }
            Hit::EffectEditClose => {
                self.tap_ui(slot, id, gesture, px, py);
                self.effects_edit = None;
                self.status_line.clear();
                self.mark_dirty();
            }
            Hit::EffectDetailSlider(index) => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::EffectDetailSlider { index },
                    gate_on: false,
                };
                self.apply_effect_detail_slider(index, px, py, outbox);
            }
            Hit::PunchPad(index) => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::PunchPad {
                        index,
                        start_py: py,
                        dragged: false,
                    },
                    gate_on: false,
                };
            }
            Hit::PunchClear => {
                self.tap_ui(slot, id, gesture, px, py);
                self.clear_punch(outbox);
            }
            Hit::PunchSource => {
                self.tap_ui(slot, id, gesture, px, py);
                self.cycle_punch_source();
            }
            Hit::PunchLock => {
                let releasing = self.punch_locked;
                let source = self.punch_source;
                if releasing {
                    self.punch_locked = false;
                    self.punch_grabbing = false;
                    self.each_keys_punch_source(outbox, |o, src| o.punch_lock(src, false));
                    self.status_line = format!(
                        "{} GRAB off — live",
                        jambox_core::PunchSource::from_u8(source).label()
                    );
                } else {
                    self.punch_grabbing = true;
                    self.each_keys_punch_source(outbox, |o, src| o.punch_grab(src, true));
                    self.status_line = format!(
                        "{} GRAB — hold to capture",
                        jambox_core::PunchSource::from_u8(source).label()
                    );
                }
                self.sync_punch_bank();
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::PunchLock { releasing },
                    gate_on: false,
                };
            }
            Hit::PunchPrio => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_settings_picker(SettingsPicker::PunchPrio);
            }
            Hit::PunchRptMode => {
                self.tap_ui(slot, id, gesture, px, py);
                self.cycle_punch_rpt_mode(outbox);
            }
            Hit::PunchGrid => {
                self.tap_ui(slot, id, gesture, px, py);
                self.cycle_punch_grid(outbox);
            }
            Hit::PunchAftertouch => {
                self.tap_ui(slot, id, gesture, px, py);
                self.punch_aftertouch = !self.punch_aftertouch;
                self.status_line = if self.punch_aftertouch {
                    "aftertouch → that FX pad".into()
                } else {
                    "aftertouch off (FX pads)".into()
                };
                self.mark_dirty();
            }
            Hit::PunchDry => {
                self.tap_ui(slot, id, gesture, px, py);
                self.punch_dry = !self.punch_dry;
                outbox.punch_dry(self.punch_dry);
                self.status_line = if self.punch_dry {
                    "DRY — hear pre-FX with the wet chain".into()
                } else {
                    "DRY OFF — wet replaces".into()
                };
                self.mark_dirty();
            }
            Hit::PunchPads => {
                self.tap_ui(slot, id, gesture, px, py);
                self.set_punch_pads_fx(!self.punch_pads_fx, outbox);
            }
            Hit::PunchSet => {
                self.tap_ui(slot, id, gesture, px, py);
                self.fx_settings_open = !self.fx_settings_open;
                self.mark_dirty();
            }
            Hit::MixBus(index) => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::MixBus { index },
                    gate_on: false,
                };
                self.apply_mix_bus(index, py, outbox);
            }
            Hit::EnvSlider(index) => {
                let now = Instant::now();
                let double = matches!(
                    self.env_slider_tap,
                    Some((prev, at)) if prev == index && now.duration_since(at) <= Self::SLIDER_DOUBLE_TAP
                );
                if double {
                    self.env_slider_tap = None;
                    self.tap_ui(slot, id, gesture, px, py);
                    self.set_env_slider_unit(index, Self::env_slider_neutral(index), outbox);
                } else {
                    self.env_slider_tap = Some((index, now));
                    self.fingers[slot] = Finger {
                        active: true,
                        id,
                        gesture,
                        x: 0.0,
                        y: 0.0,
                        px,
                        py,
                        surface: Surface::EnvSlider { index },
                        gate_on: false,
                    };
                    self.apply_env_slider(index, py, outbox);
                }
            }
            Hit::MixPad(index) => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y: 0.0,
                    px,
                    py,
                    surface: Surface::MixPad { index },
                    gate_on: false,
                };
                self.apply_mix_pad(index, py, outbox);
            }
            Hit::SettingsWifi => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_wifi_panel();
            }
            Hit::SettingsWifiUsb => {
                self.tap_ui(slot, id, gesture, px, py);
                self.wifi_usb_hold = !self.wifi_usb_hold;
                self.status_line = if self.wifi_usb_hold {
                    "Wi-Fi dongle on — SSH".into()
                } else {
                    "Wi-Fi dongle parked".into()
                };
                self.push_log(self.status_line.clone());
                self.session_dirty = true;
                self.mark_dirty();
            }
            Hit::SettingsUpdate => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_update_panel();
            }
            Hit::WifiClose => {
                self.tap_ui(slot, id, gesture, px, py);
                self.close_wifi_panel();
            }
            Hit::WifiScan => {
                self.tap_ui(slot, id, gesture, px, py);
                self.start_wifi_scan();
            }
            Hit::WifiRejoin => {
                self.tap_ui(slot, id, gesture, px, py);
                self.start_wifi_rejoin();
            }
            Hit::WifiScrollUp => {
                self.tap_ui(slot, id, gesture, px, py);
                self.wifi_scroll_by(-(crate::wifi::LIST_VISIBLE as i32));
            }
            Hit::WifiScrollDown => {
                self.tap_ui(slot, id, gesture, px, py);
                self.wifi_scroll_by(crate::wifi::LIST_VISIBLE as i32);
            }
            Hit::WifiRow(row) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.wifi_select_row(row);
            }
            Hit::WifiKbCancel => {
                self.tap_ui(slot, id, gesture, px, py);
                self.close_wifi_keyboard();
            }
            Hit::WifiKbShow => {
                self.tap_ui(slot, id, gesture, px, py);
                self.wifi_kb_show = !self.wifi_kb_show;
                self.mark_dirty();
            }
            Hit::WifiKbKey { row, col } => {
                self.tap_ui(slot, id, gesture, px, py);
                self.handle_wifi_kb_key(row, col);
            }
            Hit::UpdateClose => {
                self.tap_ui(slot, id, gesture, px, py);
                self.close_update_panel();
            }
            Hit::UpdateCheck => {
                self.tap_ui(slot, id, gesture, px, py);
                self.start_update_check();
            }
            Hit::UpdateApply => {
                self.tap_ui(slot, id, gesture, px, py);
                self.start_update_apply();
            }
            Hit::SettingsFont => {
                self.tap_ui(slot, id, gesture, px, py);
                self.font_style = self.font_style.cycle();
                self.status_line = format!("UI font → {}", self.font_style.label());
                self.mark_dirty();
            }
            Hit::SettingsLog => {
                self.tap_ui(slot, id, gesture, px, py);
                self.push_nav_history(UiMode::Log);
                self.switch_mode(UiMode::Log, outbox);
            }
            Hit::SettingsMap => {
                self.tap_ui(slot, id, gesture, px, py);
                self.push_nav_history(UiMode::Ports);
                self.switch_mode(UiMode::Ports, outbox);
            }
            Hit::SettingsProbe => {
                self.tap_ui(slot, id, gesture, px, py);
                self.probe = !self.probe;
                if self.probe {
                    self.status_line = "PROBE ON — writing probe.log".into();
                    self.push_log("probe on");
                    self.write_probe_sample();
                } else {
                    self.status_line = "PROBE OFF".into();
                    self.push_log("probe off");
                }
                self.mark_dirty();
            }
            Hit::SettingsPowerWarn => {
                self.tap_ui(slot, id, gesture, px, py);
                self.power_warn = !self.power_warn;
                if self.power_warn {
                    self.status_line = "LOW PWR badge on".into();
                    self.push_log("power warn on");
                } else {
                    self.status_line = "LOW PWR badge off".into();
                    self.push_log("power warn off");
                }
                self.mark_dirty();
            }
            Hit::MapThruOn => {
                self.tap_ui(slot, id, gesture, px, py);
                self.start_host_job(HostTask::MapThruOn);
            }
            Hit::MapThruOff => {
                self.tap_ui(slot, id, gesture, px, py);
                self.start_host_job(HostTask::MapThruOff);
            }
            Hit::MapRefresh => {
                self.tap_ui(slot, id, gesture, px, py);
                outbox.midi_ports();
                self.start_host_job(HostTask::MapList);
            }
            Hit::MapIn => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_settings_picker(SettingsPicker::MapIn);
            }
            Hit::MapOut => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_settings_picker(SettingsPicker::MapOut);
            }
            Hit::MapTest => {
                self.tap_ui(slot, id, gesture, px, py);
                self.test_midi_out(outbox);
            }
            Hit::MapInRow(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.pick_midi_in_row(index, outbox);
            }
            Hit::MapOutRow(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.pick_midi_out_row(index, outbox);
            }
            Hit::MapChannel(channel) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.tap_map_channel(channel, outbox);
            }
            Hit::MapChannelDone => {
                self.tap_ui(slot, id, gesture, px, py);
                if self.map_out_edit.take().is_some() {
                    self.status_line = "MAP".into();
                    self.mark_dirty();
                }
            }
            Hit::MapChannelClear => {
                self.tap_ui(slot, id, gesture, px, py);
                if let Some(input) = self.map_out_edit {
                    self.channel_map_bits[input as usize] = 0;
                    self.apply_channel_map(outbox);
                    self.status_line = format!("CH {} pass through", input + 1);
                    self.mark_dirty();
                }
            }
            Hit::ChordsOut => {
                self.tap_ui(slot, id, gesture, px, py);
                self.chords_out = self.chords_out.cycle();
                self.status_line = format!("chords {}", self.chords_out.label());
                self.mark_dirty();
            }
            Hit::ChordsHold => {
                self.tap_ui(slot, id, gesture, px, py);
                self.chords_hold = !self.chords_hold;
                if !self.chords_hold && !self.chords_contact_held() {
                    // Leaving HOLD with nothing pressed: silence a latched block.
                    self.chords_block_off(outbox);
                }
                self.status_line = if self.chords_hold {
                    "HOLD on".into()
                } else {
                    "HOLD off".into()
                };
                self.mark_dirty();
            }
            Hit::ChordsKey => {
                self.tap_ui(slot, id, gesture, px, py);
                self.chords_overlay = Some(ChordsOverlay::Key);
                self.status_line = "pick key".into();
            }
            Hit::ChordsChanges => {
                self.tap_ui(slot, id, gesture, px, py);
                self.chords_overlay = Some(ChordsOverlay::Changes);
                self.status_line = "pick progressions".into();
            }
            Hit::ChordsArm => {
                self.tap_ui(slot, id, gesture, px, py);
                self.chords_arm = !self.chords_arm;
                self.status_line = if self.chords_arm {
                    "ARM: tap a palette pad to store".into()
                } else {
                    "ARM off".into()
                };
            }
            Hit::ChordsOctDown => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_chords_octave(-1, outbox);
            }
            Hit::ChordsOctUp => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_chords_octave(1, outbox);
            }
            Hit::ChordsKeyPick(pc) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.set_chords_key(pc.min(11), outbox);
            }
            Hit::ChordsChangesPick(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                self.load_changes(index);
                self.chords_overlay = None;
            }
            Hit::ChordsOverlayClose => {
                self.tap_ui(slot, id, gesture, px, py);
                self.chords_overlay = None;
            }
            Hit::ArpOrder(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                if let Some(order) = jambox_core::ArpOrder::ALL.get(index).copied() {
                    self.arp.order = order;
                    self.push_arp_config(outbox);
                    self.status_line = format!("ARP {}", order.label());
                }
            }
            Hit::ArpLatch => {
                self.tap_ui(slot, id, gesture, px, py);
                self.arp.latch = !self.arp.latch;
                self.push_arp_config(outbox);
                self.status_line = if self.arp.latch {
                    "LATCH on — release keeps the loop; next key retargets".into()
                } else {
                    "HOLD — lift keys to stop".into()
                };
            }
            Hit::ArpFeedOutside => {
                self.tap_ui(slot, id, gesture, px, py);
                self.arp.feed_outside = !self.arp.feed_outside;
                self.session_dirty = true;
                self.status_line = if self.arp.feed_outside {
                    "FEED — leave ARP and keys/chords still feed the latch".into()
                } else {
                    "OVER — leave ARP and strum/play without rewriting latch".into()
                };
                self.mark_dirty();
            }
            Hit::ArpDivision => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_settings_picker(SettingsPicker::ArpDivision);
            }
            Hit::ArpOctDown => {
                self.tap_ui(slot, id, gesture, px, py);
                self.arp.bump_octaves(-1);
                self.push_arp_config(outbox);
                self.status_line = format!(
                    "ARP octaves {}",
                    crate::arp::ArpUi::octaves_display(self.arp.octaves)
                );
            }
            Hit::ArpOctUp => {
                self.tap_ui(slot, id, gesture, px, py);
                self.arp.bump_octaves(1);
                self.push_arp_config(outbox);
                self.status_line = format!(
                    "ARP octaves {}",
                    crate::arp::ArpUi::octaves_display(self.arp.octaves)
                );
            }
            Hit::ArpGate => {
                self.tap_ui(slot, id, gesture, px, py);
                self.open_settings_picker(SettingsPicker::ArpGate);
            }
            Hit::ArpOut => {
                self.tap_ui(slot, id, gesture, px, py);
                self.arp.out = self.arp.out.cycle();
                self.push_arp_config(outbox);
                self.status_line = format!("ARP {}", self.arp.out.label());
            }
            Hit::ArpStep(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                if index < self.arp.len as usize {
                    self.arp.select_step(index);
                    self.push_arp_pattern(outbox);
                } else if index == self.arp.len as usize {
                    self.arp.add_step();
                    self.push_arp_pattern(outbox);
                }
            }
            Hit::ArpIntervalUp => {
                self.tap_ui(slot, id, gesture, px, py);
                self.arp.bump_interval(1);
                self.push_arp_pattern(outbox);
            }
            Hit::ArpIntervalDown => {
                self.tap_ui(slot, id, gesture, px, py);
                self.arp.bump_interval(-1);
                self.push_arp_pattern(outbox);
            }
            Hit::ArpAdd => {
                self.tap_ui(slot, id, gesture, px, py);
                self.arp.add_step();
                self.push_arp_pattern(outbox);
            }
            Hit::ArpDel => {
                self.tap_ui(slot, id, gesture, px, py);
                self.arp.del_step();
                self.push_arp_pattern(outbox);
            }
            Hit::ArpKeyOctDown => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_synth_octave(-1);
            }
            Hit::ArpKeyOctUp => {
                self.tap_ui(slot, id, gesture, px, py);
                self.nudge_synth_octave(1);
            }
            Hit::ChordsButton { col, row } => {
                if let Some(qrow) = QualityRow::from_index(row) {
                    self.fingers[slot] = Finger {
                        active: true,
                        id,
                        gesture,
                        x: 0.0,
                        y: 0.0,
                        px,
                        py,
                        surface: Surface::ChordsButton { col, row },
                        gate_on: false,
                    };
                    self.chords_press_button(gesture, col, qrow, outbox);
                }
            }
            Hit::ChordsStrum { y } => {
                self.fingers[slot] = Finger {
                    active: true,
                    id,
                    gesture,
                    x: 0.0,
                    y,
                    px,
                    py,
                    surface: Surface::ChordsStrum,
                    gate_on: false,
                };
                self.chords_strum_to(y, outbox);
            }
            Hit::ChordsPalette { slot: pal } => {
                // ARM / empty-store stay as taps. Playing a filled slot tracks the
                // finger so MOM can release on lift (HOLD keeps the latch).
                if self.chords_arm || self.chords_palette[pal].is_none() {
                    self.tap_ui(slot, id, gesture, px, py);
                    self.chords_palette_tap(pal, outbox);
                } else {
                    self.fingers[slot] = Finger {
                        active: true,
                        id,
                        gesture,
                        x: 0.0,
                        y: 0.0,
                        px,
                        py,
                        surface: Surface::ChordsPalette { slot: pal },
                        gate_on: false,
                    };
                    self.chords_palette_press(pal, outbox);
                }
            }
            Hit::LogClear => {
                self.tap_ui(slot, id, gesture, px, py);
                self.log_lines.clear();
                self.status_line = "log cleared".into();
            }
            Hit::WaveVizSetup => {
                self.tap_ui(slot, id, gesture, px, py);
                self.wave_setup = true;
            }
            Hit::WaveVizDone => {
                self.tap_ui(slot, id, gesture, px, py);
                self.wave_setup = false;
                self.mark_dirty();
            }
            Hit::WaveVizHistory => {
                self.tap_ui(slot, id, gesture, px, py);
                self.punch_history = !self.punch_history;
                outbox.punch_history(self.punch_history);
                self.status_line = if self.punch_history {
                    "punch history on".into()
                } else {
                    "punch history off — GRAB has no pre-roll".into()
                };
                self.mark_dirty();
            }
            Hit::WaveVizBypass => {
                self.tap_ui(slot, id, gesture, px, py);
                self.input_bypass = !self.input_bypass;
                outbox.input_bypass(self.input_bypass);
                self.status_line = if self.input_bypass {
                    "dry input — synth paused, mic trim only".into()
                } else {
                    "input through the mixer again".into()
                };
                self.mark_dirty();
            }
            Hit::WaveVizOrient(index) => {
                self.tap_ui(slot, id, gesture, px, py);
                if let Some(signal) = self.wave_signals.get_mut(index) {
                    signal.orient = signal.orient.cycle();
                    self.mark_dirty();
                }
            }
            Hit::WaveVizSlider { signal, param } => {
                const DOUBLE_TAP: Duration = Duration::from_millis(300);
                let now = Instant::now();
                let double = matches!(
                    self.wave_slider_tap,
                    Some((prev_s, prev_p, at))
                        if prev_s == signal && prev_p == param
                            && now.duration_since(at) <= DOUBLE_TAP
                );
                if double {
                    self.wave_slider_tap = None;
                    self.tap_ui(slot, id, gesture, px, py);
                    self.reset_wave_slider(signal, param);
                } else {
                    self.wave_slider_tap = Some((signal, param, now));
                    self.fingers[slot] = Finger {
                        active: true,
                        id,
                        gesture,
                        x: 0.0,
                        y: 0.0,
                        px,
                        py,
                        surface: Surface::WaveSlider { signal, param },
                        gate_on: false,
                    };
                    self.apply_wave_slider(signal, param, px);
                }
            }
            Hit::LogAllOff => {
                self.tap_ui(slot, id, gesture, px, py);
                self.disable_arp(outbox);
                outbox.all_notes_off();
                outbox.stop_all_clips();
                self.phrase_playing = [false; 16];
                self.status_line = "all notes off".into();
                self.push_log("all notes off");
            }
            Hit::None => {
                if self.mode == UiMode::Wave && !self.wave_setup {
                    self.tap_ui(slot, id, gesture, px, py);
                    self.wave_fullscreen = true;
                }
            }
        }
    }
    pub fn finger_move(&mut self, id: i32, px: i32, py: i32, outbox: &mut Outbox) {
        let Some(slot) = self.fingers.iter().position(|f| f.active && f.id == id) else {
            return;
        };
        self.fingers[slot].px = px;
        self.fingers[slot].py = py;
        match self.fingers[slot].surface {
            Surface::Kaoss => {
                let (x, y) = self.layout.kaoss.pad_xy(px, py);
                self.fingers[slot].x = x;
                self.fingers[slot].y = y;
                self.watch_kaoss_full_exit(py, true);
                self.move_kaoss_touch(self.fingers[slot].gesture, x, y, outbox);
            }
            Surface::KaossPunchStrip { index } => {
                self.move_kaoss_punch_strip(index, py, outbox);
            }
            Surface::SynthSlider { index } => {
                self.apply_synth_slider(index, px, py, true, outbox);
            }
            Surface::FmSlider { index } => {
                self.apply_fm_slider(index, py, outbox);
            }
            Surface::BrSlider { index } => {
                let px = self.fingers[slot].px;
                self.apply_br_slider(index, px, py, outbox);
            }
            Surface::EngSlider { index } => {
                let px = self.fingers[slot].px;
                self.apply_eng_slider(index, px, py, outbox);
            }
            Surface::SpaceSlider { index } => {
                let px = self.fingers[slot].px;
                self.apply_space_slider(index, px, py, outbox);
            }
            Surface::SpacePad => {
                let px = self.fingers[slot].px;
                self.apply_space_pad(px, py, outbox);
            }
            Surface::FmGraph { .. } => {}
            Surface::DjSlider { index } => {
                self.apply_dj_slider(index, px, outbox);
            }
            Surface::DjScrub { deck } => {
                let pos = self.layout.dj_scrub_pos(deck as usize, px);
                self.dj.scrub_to(deck, pos);
                self.mark_dirty();
            }
            Surface::DjPad { .. } | Surface::BrowserHold => {}
            Surface::KitSlider { index, drum } => {
                self.apply_kit_slider(index, py, true, drum, outbox);
            }
            Surface::FxSlider { index } => {
                let px = self.fingers[slot].px;
                self.apply_fx_slider(index, px, py, true, outbox);
            }
            Surface::EffectDetailSlider { index } => {
                let px = self.fingers[slot].px;
                self.apply_effect_detail_slider(index, px, py, outbox);
            }
            Surface::EnvSlider { index } => {
                self.apply_env_slider(index, py, outbox);
            }
            Surface::PunchPad {
                index,
                start_py,
                dragged,
            } => {
                if !dragged && (py - start_py).abs() >= TOUCH_SCROLL_THRESH_PX {
                    self.fingers[slot].surface = Surface::PunchPad {
                        index,
                        start_py,
                        dragged: true,
                    };
                }
                if dragged || (py - start_py).abs() >= TOUCH_SCROLL_THRESH_PX {
                    self.set_punch_amount(index, py, outbox);
                }
            }
            Surface::MixBus { index } => {
                self.apply_mix_bus(index, py, outbox);
            }
            Surface::MixPad { index } => {
                self.apply_mix_pad(index, py, outbox);
            }
            Surface::WaveSlider { signal, param } => {
                self.apply_wave_slider(signal, param, px);
            }
            Surface::ChordsStrum => {
                let y = self.layout.chords_strum_touch(px);
                self.fingers[slot].y = y;
                self.chords_strum_to(y, outbox);
            }
            Surface::SynthKey { note } => {
                let raw = if self.mode == UiMode::Arp {
                    self.layout.arp_keyboard_note_at(px, py)
                } else {
                    self.layout.synth_keyboard_note_at(px, py)
                };
                if let Some(raw) = raw {
                    let new_note = self.transpose_synth_key(raw);
                    if new_note != note {
                        // Glissando must not kill a note another finger still holds
                        // (lift smear often parks the rising finger on the neighbor).
                        if !self.synth_note_held_elsewhere(slot, note) {
                            outbox.note_off(0, note);
                            if self.mode != UiMode::Arp {
                                self.seq.push_note(false, 0, note, 0);
                                self.push_pad_rec(false, 0, note, 0);
                            }
                        }
                        if !self.synth_note_held_elsewhere(slot, new_note) {
                            outbox.note_on(0, new_note, 110);
                            if self.mode != UiMode::Arp {
                                self.seq.push_note(true, 0, new_note, 110);
                                self.push_pad_rec(true, 0, new_note, 110);
                            }
                        }
                        self.fingers[slot].surface = Surface::SynthKey { note: new_note };
                    }
                }
            }
            Surface::ScrollDrag(mut gesture) => {
                let phase = gesture.on_move(py);
                self.fingers[slot].surface = Surface::ScrollDrag(gesture);
                if phase == ScrollPhase::Dragging {
                    self.apply_scroll_drag(
                        gesture.kind,
                        gesture.start_py,
                        py,
                        gesture.scroll_at_start,
                    );
                }
            }
            Surface::HomeTileDrag {
                index,
                start_px,
                start_py,
                dragging,
            } => {
                let dist = (px - start_px).abs().max((py - start_py).abs());
                let now_dragging = dragging || dist >= TOUCH_SCROLL_THRESH_PX;
                if now_dragging {
                    let mut from = index;
                    if let Some(to) = self.home_grid().index_at(px, py, self.home_scroll) {
                        if to != from {
                            self.reorder_home_tile(from, to);
                            from = to;
                            self.mark_dirty();
                        }
                    }
                    self.fingers[slot].surface = Surface::HomeTileDrag {
                        index: from,
                        start_px,
                        start_py,
                        dragging: true,
                    };
                }
            }
            _ => {}
        }
    }
    pub fn finger_up(&mut self, id: i32, outbox: &mut Outbox) {
        self.finger_up_at(id, None, None, outbox);
    }
    pub fn finger_up_at(&mut self, id: i32, px: Option<i32>, py: Option<i32>, outbox: &mut Outbox) {
        let Some(slot) = self.fingers.iter().position(|f| f.active && f.id == id) else {
            return;
        };
        if let (Some(px), Some(py)) = (px, py) {
            self.fingers[slot].px = px;
            self.fingers[slot].py = py;
        }
        let finger = self.fingers[slot];
        self.kaoss_bend_note_x[slot] = None;
        self.fingers[slot] = Finger::silent();
        match finger.surface {
            Surface::KaossPunchStrip { index } => {
                self.end_kaoss_punch_strip(index, outbox);
            }
            Surface::Kaoss => {
                self.watch_kaoss_full_exit(0, false);
                self.end_kaoss_touch(
                    slot,
                    finger.gesture,
                    finger.x,
                    finger.y,
                    finger.gate_on,
                    outbox,
                );
            }
            Surface::Drum { note, repeat } => {
                self.release_screen_drum(note, finger.gesture, repeat, outbox);
                self.repeat_due[slot] = None;
            }
            Surface::SynthKey { note } => {
                // Finger already cleared above; remaining holders keep the note.
                if !self.synth_note_held_elsewhere(slot, note) {
                    outbox.note_off(0, note);
                    if self.mode != UiMode::Arp {
                        self.seq.push_note(false, 0, note, 0);
                        self.push_pad_rec(false, 0, note, 0);
                    }
                }
            }
            Surface::FmGraph { from } => {
                self.finish_fm_draw(from, finger.px, finger.py, outbox);
            }
            Surface::DjPad { index } => {
                self.dj.pad(index, false, outbox);
                self.mark_dirty();
            }
            Surface::BrowserHold => {
                self.browser_hold = None;
            }
            Surface::DjScrub { .. } => {
                self.dj.finish_scrub(outbox);
                self.mark_dirty();
            }
            Surface::ChordsButton { col, row } => {
                if let Some(qrow) = QualityRow::from_index(row) {
                    self.chords_release_button(finger.gesture, col, qrow, outbox);
                }
            }
            Surface::ChordsPalette { .. } => {
                self.chords_palette_release(outbox);
            }
            Surface::ChordsStrum => {
                self.chords_strum_off(outbox);
            }
            Surface::ScrollDrag(gesture) => match gesture.on_up(finger.py) {
                ScrollEnd::Scrolled => {
                    self.apply_scroll_drag(
                        gesture.kind,
                        gesture.start_py,
                        finger.py,
                        gesture.scroll_at_start,
                    );
                    self.scroll_coast = gesture
                        .fling_velocity()
                        .and_then(|v| ScrollCoast::from_fling(gesture.kind, v));
                }
                ScrollEnd::Tap => {
                    self.scroll_coast = None;
                    self.resolve_scroll_tap(gesture.kind, finger.px, finger.py, outbox);
                }
            },
            Surface::PunchPad {
                index,
                start_py,
                dragged,
            } => {
                let moved = dragged || (finger.py - start_py).abs() >= TOUCH_SCROLL_THRESH_PX;
                if moved {
                    self.set_punch_amount(index, finger.py, outbox);
                } else {
                    self.toggle_punch_arm(index, outbox);
                }
            }
            Surface::PunchLock { releasing } => {
                if !releasing && self.punch_grabbing {
                    self.punch_grabbing = false;
                    self.each_keys_punch_source(outbox, |o, src| o.punch_grab(src, false));
                    self.punch_locked = true;
                    self.sync_punch_bank();
                    self.status_line = format!(
                        "{} GRAB locked",
                        jambox_core::PunchSource::from_u8(self.punch_source).label()
                    );
                }
            }
            Surface::Phrase { .. }
            | Surface::SynthSlider { .. }
            | Surface::FmSlider { .. }
            | Surface::BrSlider { .. }
            | Surface::EngSlider { .. }
            | Surface::SpaceSlider { .. }
            | Surface::SpacePad
            | Surface::KitSlider { .. }
            | Surface::FxSlider { .. }
            | Surface::EffectDetailSlider { .. }
            | Surface::MixBus { .. }
            | Surface::EnvSlider { .. }
            | Surface::HomeTileDrag { .. }
            | Surface::MixPad { .. }
            | Surface::WaveSlider { .. }
            | Surface::DjSlider { .. }
            | Surface::UiTap => {}
        }
    }
    pub fn cancel_all(&mut self, outbox: &mut Outbox) {
        let active: Vec<i32> = self
            .fingers
            .iter()
            .filter(|f| f.active)
            .map(|f| f.id)
            .collect();
        for id in active {
            self.finger_up(id, outbox);
        }
    }
    pub(in crate::model) fn show_pads_edit_chrome(&mut self) {
        let y = crate::layout::HUD_H
            + (crate::layout::SCREEN_H - crate::layout::HUD_H - crate::layout::NAV_H)
            - 56;
        // Compact row so NAME fits beside REC / V±.
        self.layout.pads_clear = Rect {
            x: 8,
            y,
            w: 56,
            h: 48,
        };
        self.layout.pads_trig = Rect {
            x: 68,
            y,
            w: 68,
            h: 48,
        };
        self.layout.pads_mode = Rect {
            x: 140,
            y,
            w: 56,
            h: 48,
        };
        self.layout.pads_voice = Rect {
            x: 200,
            y,
            w: 60,
            h: 48,
        };
        self.layout.pads_synth = Rect {
            x: 264,
            y,
            w: 56,
            h: 48,
        };
        self.layout.pads_channel = Rect {
            x: 324,
            y,
            w: 52,
            h: 48,
        };
        self.layout.pads_name = Rect {
            x: 380,
            y,
            w: 56,
            h: 48,
        };
        self.layout.pads_rec = Rect {
            x: 440,
            y,
            w: 52,
            h: 48,
        };
        self.layout.pads_vol_down = Rect {
            x: 496,
            y,
            w: 44,
            h: 48,
        };
        self.layout.pads_vol_up = Rect {
            x: 544,
            y,
            w: 44,
            h: 48,
        };
        // OUT lives on the play footer; hide while edit chrome uses that strip.
        self.layout.pads_out.w = 0;
    }
    pub(in crate::model) fn hide_pads_edit_chrome(&mut self) {
        self.layout.pads_clear.w = 0;
        self.layout.pads_trig.w = 0;
        self.layout.pads_mode.w = 0;
        self.layout.pads_voice.w = 0;
        self.layout.pads_synth.w = 0;
        self.layout.pads_channel.w = 0;
        self.layout.pads_name.w = 0;
        self.layout.pads_rec.w = 0;
        self.layout.pads_vol_down.w = 0;
        self.layout.pads_vol_up.w = 0;
        let y = crate::layout::HUD_H
            + (crate::layout::SCREEN_H - crate::layout::HUD_H - crate::layout::NAV_H)
            - 56;
        self.layout.pads_out = Rect {
            x: 540,
            y,
            w: 120,
            h: 48,
        };
    }
    pub(in crate::model) fn push_pad_rec(&mut self, on: bool, channel: u8, note: u8, velocity: u8) {
        let Some(started) = self.pad_rec_started else {
            return;
        };
        self.push_pad_rec_at(on, channel, note, velocity, started.elapsed().as_secs_f64());
    }
    pub(in crate::model) fn push_pad_rec_at(&mut self, on: bool, channel: u8, note: u8, velocity: u8, t: f64) {
        if self.pads_recording.is_none() {
            return;
        }
        if self.pad_rec_started.is_none() {
            return;
        }
        self.pad_rec_events.push(PadRecEvent {
            t: t.max(0.0),
            on,
            ch: channel & 0x0f,
            note: note & 0x7f,
            vel: if on { velocity.max(1).min(127) } else { 0 },
        });
    }
    pub fn set_eng_slider_unit(&mut self, index: usize, unit: f32, outbox: &mut Outbox) {
        let index = index % jambox_core::CLIPPER_PARAM_COUNT;
        self.eng_params[index] = unit.clamp(0.0, 1.0);
        outbox.synth(
            "clipper_param",
            jambox_core::pack_clipper_param(index, self.eng_params[index]),
        );
    }
    pub(in crate::model) fn apply_space_pad(&mut self, px: i32, py: i32, outbox: &mut Outbox) {
        let (cx, cy, radius) = self.layout.space_pad_circle();
        let r = radius.max(1) as f32;
        let x = (px - cx) as f32 / r;
        let y = (cy - py) as f32 / r;
        let (azim, dist) = jambox_core::space_pad_to_polar(x, y);
        if let Some(azim) = azim {
            self.space.set(jambox_core::SPACE_UI_AZIM, azim);
            outbox.synth(
                "space_param",
                jambox_core::pack_space_param(jambox_core::SPACE_UI_AZIM, azim),
            );
        }
        self.space.set(jambox_core::SPACE_UI_DIST, dist);
        outbox.synth(
            "space_param",
            jambox_core::pack_space_param(jambox_core::SPACE_UI_DIST, dist),
        );
        self.status_line = format!(
            "SOURCE {}  {}",
            self.space.value_text(jambox_core::SPACE_UI_AZIM),
            self.space.value_text(jambox_core::SPACE_UI_DIST)
        );
        self.mark_dirty();
    }
    pub(in crate::model) fn apply_space_slider(&mut self, index: usize, px: i32, py: i32, outbox: &mut Outbox) {
        let track = self.layout.space_slider(index);
        let Some(value) = Self::horizontal_slider_t(track, px, py) else {
            return;
        };
        self.set_space_slider_unit(index, value, outbox);
    }
    pub(in crate::model) fn set_space_slider_unit(&mut self, index: usize, value: f32, outbox: &mut Outbox) {
        if index >= Layout::SPACE_SLIDER_COUNT {
            return;
        }
        let value = value.clamp(0.0, 1.0);
        if index == jambox_core::SPACE_UI_LEVEL {
            self.synth_params[2] = value;
            outbox.synth("level", value);
        } else {
            self.space.set(index, value);
            outbox.synth("space_param", jambox_core::pack_space_param(index, value));
        }
        self.status_line = format!(
            "{} {}",
            jambox_core::SPACE_SLIDER_LABELS[index],
            self.space_slider_text(index)
        );
        self.mark_dirty();
    }
    pub(in crate::model) fn apply_eng_slider(&mut self, slider: usize, px: i32, py: i32, outbox: &mut Outbox) {
        let track = self.layout.br_slider(slider);
        let Some(value) = Self::horizontal_slider_t(track, px, py) else {
            return;
        };
        self.set_eng_slider_unit(slider, value, outbox);
    }
    pub(in crate::model) fn apply_br_slider(&mut self, slider: usize, px: i32, py: i32, outbox: &mut Outbox) {
        let Some(param) = self.br_slider_param_index(slider) else {
            return;
        };
        let track = self.layout.br_slider(slider);
        let Some(value) = Self::horizontal_slider_t(track, px, py) else {
            return;
        };
        self.set_br_slider_unit(slider, value, outbox);
        let _ = param;
    }
    pub(in crate::model) fn set_br_slider_unit(&mut self, slider: usize, value: f32, outbox: &mut Outbox) {
        let Some(param) = self.br_slider_param_index(slider) else {
            return;
        };
        let value = value.clamp(0.0, 1.0);
        self.br_params[param] = value;
        outbox.synth("br_param", jambox_core::pack_br_param(param, value));
        let page = self.br_page % jambox_core::BR_PAGE_LABELS.len();
        let label = jambox_core::BR_SLIDER_LABELS[page][slider];
        self.status_line = if param == 8 {
            format!("{label} {}", jambox_core::br_filter_display(value))
        } else if param == 10 || param == 15 {
            format!("{label} {}", jambox_core::br_pitch_display(value))
        } else if (param == 0 || param == 3) && !jambox_core::br_unison_gate_open(self.br_params[2]) {
            format!("{label} {:.2} — raise UNISON", value)
        } else {
            format!("{label} {:.2}", value)
        };
        self.mark_dirty();
    }
    pub(in crate::model) fn connect_fm(&mut self, from: usize, to: usize, amount: f32, outbox: &mut Outbox) {
        let from = from % jambox_core::FM_OP_COUNT;
        let to = to % jambox_core::FM_OP_COUNT;
        if self.fm_matrix[from][to] > 0.02 {
            self.erase_fm_link(from, to, outbox);
            return;
        }
        self.remember_fm();
        let amount = amount.clamp(0.25, 0.95);
        self.fm_matrix[from][to] = amount;
        self.fm_user_live = false;
        self.fm_user_index = None;
        outbox.synth("fm_connect", jambox_core::pack_fm_link(from, to, amount));
        self.status_line = if from == to {
            format!("{} feedback · tap ring to erase", jambox_core::OP_NAMES[from])
        } else {
            format!(
                "{} → {} · tap wire to erase",
                jambox_core::OP_NAMES[from],
                jambox_core::OP_NAMES[to]
            )
        };
        self.mark_dirty();
    }
    pub(in crate::model) fn erase_fm_link(&mut self, from: usize, to: usize, outbox: &mut Outbox) {
        let from = from % jambox_core::FM_OP_COUNT;
        let to = to % jambox_core::FM_OP_COUNT;
        if self.fm_matrix[from][to] <= 0.02 {
            return;
        }
        self.remember_fm();
        self.fm_matrix[from][to] = 0.0;
        self.fm_user_live = false;
        self.fm_user_index = None;
        self.push_fm_params(outbox);
        self.status_line = if from == to {
            format!("erased {} feedback", jambox_core::OP_NAMES[from])
        } else {
            format!(
                "erased {} → {}",
                jambox_core::OP_NAMES[from],
                jambox_core::OP_NAMES[to]
            )
        };
        self.mark_dirty();
    }
    pub(in crate::model) fn clear_fm_links(&mut self, outbox: &mut Outbox) {
        self.remember_fm();
        self.fm_user_live = false;
        self.fm_user_index = None;
        self.fm_matrix = [[0.0; jambox_core::FM_OP_COUNT]; jambox_core::FM_OP_COUNT];
        outbox.synth("fm_clear", 1.0);
        self.status_line = "links cleared".into();
        self.mark_dirty();
    }
    pub(in crate::model) fn delete_selected_fm_patch(&mut self, outbox: &mut Outbox) {
        let Some(index) = self.fm_user_index.filter(|&i| i < self.fm_patches.len()) else {
            self.status_line = "select a saved patch to delete".into();
            self.mark_dirty();
            return;
        };
        if !self.fm_user_live {
            self.status_line = "select a saved patch to delete".into();
            self.mark_dirty();
            return;
        }
        let name = self.fm_patches[index].name.clone();
        self.fm_patches.remove(index);
        self.fm_user = self.fm_patches.last().map(|p| p.patch);
        if let Some(cur) = self.fm_user_index {
            if cur == index {
                self.fm_user_live = false;
                self.fm_user_index = None;
                // Fall back to the active recipe so the board isn't orphaned.
                self.apply_fm_patch(self.fm_recipe);
                self.push_fm_params(outbox);
            } else if cur > index {
                self.fm_user_index = Some(cur - 1);
            }
        }
        self.status_line = format!("deleted {name}");
        self.mark_dirty();
    }
    pub(in crate::model) fn undo_fm(&mut self, outbox: &mut Outbox) {
        let Some(patch) = self.fm_undo.pop() else {
            self.status_line = "nothing to undo".into();
            self.mark_dirty();
            return;
        };
        self.fm_recipe = patch.recipe;
        self.fm_user_live = patch.user_live;
        self.fm_user_index = patch.user_index;
        self.fm_patch_name = patch.name;
        self.apply_fm_snapshot(patch.patch);
        self.push_fm_params(outbox);
        self.status_line = "undid last FM edit".into();
        self.mark_dirty();
    }
    pub(in crate::model) fn open_fm_patches(&mut self) {
        self.fm_name_open = false;
        self.fm_patches_open = true;
        self.fm_patch_scroll = 0;
        self.status_line = "patches · tap to load · DEL removes saved".into();
        self.mark_dirty();
    }
    pub(in crate::model) fn open_fm_name(&mut self) {
        self.fm_patches_open = false;
        self.fm_name_open = true;
        self.fm_name_buf = self.fm_patch_name.clone();
        self.status_line = "name this patch".into();
        self.mark_dirty();
    }
    pub(in crate::model) fn type_fm_name(&mut self, index: u8) {
        let label = crate::layout::fm_name_key_label(index as usize);
        match label {
            "DEL" => {
                self.fm_name_buf.pop();
            }
            "SP" => {
                if !self.fm_name_buf.is_empty()
                    && !self.fm_name_buf.ends_with(' ')
                    && self.fm_name_buf.len() < 12
                {
                    self.fm_name_buf.push(' ');
                }
            }
            "" => {}
            other => {
                if self.fm_name_buf.len() < 12 {
                    self.fm_name_buf.push_str(other);
                }
            }
        }
        self.mark_dirty();
    }
    pub(in crate::model) fn commit_fm_name(&mut self) {
        let name = clean_fm_patch_name(&self.fm_name_buf);
        let body = self.fm_snapshot();
        if let Some(index) = self.fm_patches.iter().position(|p| p.name == name) {
            self.fm_patches[index].patch = body;
            self.fm_user_index = Some(index);
        } else if self.fm_patches.len() >= 32 {
            self.status_line = "patch list is full".into();
            self.mark_dirty();
            return;
        } else {
            self.fm_patches.push(session::FmNamedPatch {
                name: name.clone(),
                patch: body,
            });
            self.fm_user_index = Some(self.fm_patches.len() - 1);
        }
        self.fm_patch_name = name;
        self.fm_user_live = true;
        self.fm_user = Some(body);
        self.fm_name_open = false;
        self.status_line = format!("saved {}", self.fm_patch_name);
        self.mark_dirty();
    }
    pub(in crate::model) fn load_fm_patch_index(&mut self, index: usize, outbox: &mut Outbox) {
        if index < jambox_core::FM_RECIPE_COUNT {
            self.select_fm_recipe(index, outbox);
            return;
        }
        let user = index - jambox_core::FM_RECIPE_COUNT;
        let Some(named) = self.fm_patches.get(user).cloned() else {
            return;
        };
        self.remember_fm();
        self.apply_fm_snapshot(named.patch);
        self.fm_user_live = true;
        self.fm_user_index = Some(user);
        self.fm_patch_name = named.name;
        self.fm_user = Some(named.patch);
        self.push_fm_params(outbox);
        self.status_line = self.fm_patch_name.clone();
        self.mark_dirty();
    }
    pub(in crate::model) fn finish_fm_draw(&mut self, from: usize, px: i32, py: i32, outbox: &mut Outbox) {
        const TAP_PX: f32 = 24.0;
        let (sx, sy) = self.layout.fm_op_center(from);
        let dist = ((px - sx) as f32).hypot((py - sy) as f32);
        if let Some(to) = self.layout.fm_op_hit(px, py) {
            if dist >= TAP_PX {
                if self.fm_selected != from {
                    self.select_fm_op(from, outbox);
                }
                self.connect_fm(from, to, 0.7, outbox);
                return;
            }
        }
        self.select_fm_op(from, outbox);
    }
    pub(in crate::model) fn toggle_fm_mono(&mut self, outbox: &mut Outbox) {
        self.fm_mono = !self.fm_mono;
        outbox.synth("fm_mono", if self.fm_mono { 1.0 } else { 0.0 });
        self.status_line = if self.fm_mono { "FM MONO on" } else { "FM MONO off" }.into();
        self.mark_dirty();
    }
    pub(in crate::model) fn toggle_acid_mono(&mut self, outbox: &mut Outbox) {
        self.acid_mono = !self.acid_mono;
        outbox.synth("acid_mono", if self.acid_mono { 1.0 } else { 0.0 });
        self.status_line = if self.acid_mono {
            "ACID MONO on"
        } else {
            "ACID MONO off"
        }
        .into();
        self.mark_dirty();
    }
    pub(in crate::model) fn set_fm_slider_unit(&mut self, index: usize, value: f32, outbox: &mut Outbox) {
        if index >= Layout::FM_SLIDER_COUNT {
            return;
        }
        let value = value.clamp(0.0, 1.0);
        if index == 4 {
            self.fm_width = value;
            outbox.synth("fm_width", value);
            self.status_line = format!("FM WIDTH {:.2}", value);
            self.mark_dirty();
            return;
        }
        if index == 5 {
            self.fm_glide = value;
            outbox.synth("fm_glide", value);
            self.status_line = format!("FM GLIDE {:.2}", value);
            self.mark_dirty();
            return;
        }
        self.fm_params[index] = value;
        let op = &mut self.fm_ops[self.fm_selected];
        match index {
            0 => op.ratio = value,
            1 => op.audio = value,
            2 => op.fold = value,
            _ => op.env = value,
        }
        // Always re-select before the knob so ops E/F (4/5) cannot land on a
        // stale engine selection if an earlier batch ended on another op.
        outbox.synth("fm_op", self.fm_selected as f32);
        outbox.synth(Self::FM_PARAM_NAMES[index], value);
        self.status_line = if index == 0 {
            format!("RATIO {}", jambox_core::clang_label(value))
        } else {
            format!("{} {:.2}", Self::FM_PARAM_LABELS[index], value)
        };
        self.mark_dirty();
    }
    pub fn effect_detail_params(effect: usize) -> &'static [(&'static str, &'static str)] {
        match effect {
            0 => &[("drive", "AMOUNT")],
            1 => &[("delay_time", "TIME"), ("delay_fb", "FEEDBACK")],
            2 => &[("reverb_size", "SIZE")],
            3 => &[
                ("flanger_rate", "RATE"),
                ("flanger_depth", "DEPTH"),
                ("flanger_fb", "FEEDBACK"),
            ],
            4 => &[("chorus_rate", "RATE"), ("chorus_depth", "DEPTH")],
            5 => &[
                ("phaser_rate", "RATE"),
                ("phaser_depth", "DEPTH"),
                ("phaser_fb", "FEEDBACK"),
            ],
            _ => &[],
        }
    }
    pub(in crate::model) fn push_fx_param(&mut self, name: &str, value: f32, outbox: &mut Outbox) {
        match self.fx_target {
            FxEditTarget::Bus => outbox.fx_bus(name, value),
            FxEditTarget::Voice => self.push_voice_fx(name, value, outbox),
            FxEditTarget::DrumGroup => outbox.fx_drum_group(name, value),
        }
    }
    pub(in crate::model) fn push_fx_detail_target(&mut self, target: FxEditTarget, outbox: &mut Outbox) {
        let detail = self.fx_detail[target.index()];
        let prev = self.fx_target;
        self.fx_target = target;
        for (name, value) in [
            ("delay_time", detail.delay_time),
            ("delay_fb", detail.delay_fb),
            ("reverb_size", detail.reverb_size),
            ("flanger_rate", detail.flanger_rate),
            ("flanger_depth", detail.flanger_depth),
            ("flanger_fb", detail.flanger_fb),
            ("chorus_rate", detail.chorus_rate),
            ("chorus_depth", detail.chorus_depth),
            ("phaser_rate", detail.phaser_rate),
            ("phaser_depth", detail.phaser_depth),
            ("phaser_fb", detail.phaser_fb),
        ] {
            self.push_fx_param(name, value, outbox);
        }
        self.fx_target = prev;
    }
    pub(in crate::model) fn apply_effect_detail_slider(
        &mut self,
        param_index: usize,
        px: i32,
        py: i32,
        outbox: &mut Outbox,
    ) {
        let Some(effect) = self.effects_edit else {
            return;
        };
        let params = Self::effect_detail_params(effect);
        let Some(&(name, label)) = params.get(param_index) else {
            return;
        };
        let track = self.layout.effects_detail_slider(param_index);
        let Some(value) = Self::horizontal_slider_t(track, px, py) else {
            return;
        };
        if name == "drive" {
            // Drive's only knob is the wet/amount — keep the main row in sync.
            match self.fx_target {
                FxEditTarget::Bus => self.fx_bus[0] = value,
                FxEditTarget::Voice => self.fx_voice[0] = value,
                FxEditTarget::DrumGroup => self.fx_drum[0] = value,
            }
            self.push_fx_param("drive", value, outbox);
            self.status_line = format!("{} drive {:.2}", self.fx_target.label(), value);
            self.mark_dirty();
            return;
        }
        let ti = self.fx_target.index();
        if !self.fx_detail[ti].set(name, value) {
            return;
        }
        if name == "flanger_rate" && self.fx_target == FxEditTarget::Voice {
            self.fx_flanger_rate = value;
        }
        self.push_fx_param(name, value, outbox);
        self.status_line = format!(
            "{} {} {:.2}",
            self.fx_target.label(),
            label.to_ascii_lowercase(),
            value
        );
        self.mark_dirty();
    }
    pub fn effect_detail_value(&self, name: &str) -> f32 {
        if name == "drive" {
            return match self.fx_target {
                FxEditTarget::Bus => self.fx_bus[0],
                FxEditTarget::Voice => self.fx_voice[0],
                FxEditTarget::DrumGroup => self.fx_drum[0],
            };
        }
        self.fx_detail[self.fx_target.index()]
            .get(name)
            .unwrap_or(0.0)
    }
    pub(in crate::model) fn selected_kit_note(&self) -> u8 {
        let cell = phrases::PHRASE_GRID_CELLS[self.kit_selected.min(15)];
        self.controller_profile.note_for_phrase_cell(cell)
    }
    pub fn selected_drum_model(&self) -> DrumModel {
        drum_model_for_note(self.selected_kit_note())
    }
    pub(in crate::model) fn focus_kit_pad_for_note(&mut self, channel: u8, note: u8) {
        if channel != DRUM_CHANNEL || self.mode != UiMode::Drums {
            return;
        }
        let Some(index) = (0..16).find(|&i| {
            let cell = phrases::PHRASE_GRID_CELLS[i];
            self.controller_profile.note_for_phrase_cell(cell) == note
        }) else {
            return;
        };
        if self.kit_selected != index || self.kit_all_drums {
            self.kit_selected = index;
            self.kit_all_drums = false;
            if self.kit_edit_open {
                self.kit_wave_dirty = true;
            }
            self.mark_dirty();
        }
    }
    pub(in crate::model) fn edit_source_macros(&self) -> [f32; 5] {
        self.drum_macros[self.selected_drum_model().index()]
    }
    pub fn edit_drum_macros(&self) -> [f32; 5] {
        if self.kit_all_drums {
            self.drum_group_macros
        } else {
            self.edit_source_macros()
        }
    }
    pub(in crate::model) fn recording_origin(&self) -> Option<Instant> {
        if self.seq.is_recording() {
            self.seq.rec_origin()
        } else if self.pads_recording.is_some() {
            self.pad_rec_started
        } else {
            None
        }
    }
    pub(in crate::model) fn record_bpm(&self) -> f32 {
        if self.seq.is_recording() {
            self.seq.bpm
        } else {
            self.bpm
        }
    }
    pub(in crate::model) fn lock_repeat_owner(note: u8) -> u32 {
        hw_repeat_owner(note)
    }
    pub(in crate::model) fn set_drum_repeat_slots(&mut self, slots: &[u8]) {
        for (i, choice) in self.drum_repeat.iter_mut().enumerate() {
            *choice = slots
                .get(i)
                .map_or(RepeatDivisionChoice::Off, |&s| RepeatDivisionChoice::from_slot(s));
        }
    }
    pub(in crate::model) fn sync_drum_repeat_map(&mut self, outbox: &mut Outbox) {
        outbox.drum_repeat_map(self.drum_repeat_slots(), self.drum_repeat_lock);
    }
    pub(in crate::model) fn repeat_voice_active(&self, index: usize) -> bool {
        self.repeat_held[index] > 0 || self.repeat_latched[index]
    }
    pub(in crate::model) fn arm_repeat_voice(&mut self, note: u8, now: Instant) {
        let index = drum_model_for_note(note).index();
        self.repeat_capture_note[index] = note;
        self.repeat_capture_due[index] = None;
        let Some(origin) = self.recording_origin() else {
            return;
        };
        let Some(interval) = self
            .drum_repeat_for_note(note)
            .interval_secs(self.record_bpm())
        else {
            return;
        };
        if interval <= 0.0 {
            return;
        }
        let t = now.saturating_duration_since(origin).as_secs_f64();
        let next = (t / interval).floor() * interval + interval;
        self.repeat_capture_due[index] = Some(origin + Duration::from_secs_f64(next.max(0.0)));
    }
    pub(in crate::model) fn record_repeat_note_on_at(&mut self, note: u8, velocity: u8, at: Instant) {
        let Some(interval) = self
            .drum_repeat_for_note(note)
            .interval_secs(self.record_bpm())
            .filter(|i| *i > 0.0)
        else {
            self.seq.push_note(true, DRUM_CHANNEL, note, velocity);
            self.push_pad_rec(true, DRUM_CHANNEL, note, velocity);
            return;
        };
        if let Some(origin) = self.recording_origin() {
            let t = at.saturating_duration_since(origin).as_secs_f64();
            let snapped = (t / interval).floor() * interval;
            if self.seq.is_recording() {
                self.seq
                    .push_note_at(true, DRUM_CHANNEL, note, velocity, snapped.max(0.0));
            }
            if self.pads_recording.is_some() {
                self.push_pad_rec_at(true, DRUM_CHANNEL, note, velocity, snapped.max(0.0));
            }
        } else {
            self.seq.push_note(true, DRUM_CHANNEL, note, velocity);
            self.push_pad_rec(true, DRUM_CHANNEL, note, velocity);
        }
    }
    pub(in crate::model) fn hold_repeat_voice(&mut self, note: u8, now: Instant) {
        let index = drum_model_for_note(note).index();
        self.repeat_held[index] = self.repeat_held[index].saturating_add(1);
        if self.repeat_held[index] == 1 && !self.repeat_latched[index] {
            self.arm_repeat_voice(note, now);
        }
    }
    pub(in crate::model) fn release_repeat_voice(&mut self, index: usize) {
        self.repeat_held[index] = self.repeat_held[index].saturating_sub(1);
        if !self.repeat_voice_active(index) {
            self.repeat_capture_due[index] = None;
        }
    }
    pub(in crate::model) fn stop_repeat_voice(&mut self, index: usize, outbox: &mut Outbox) {
        let note = self.repeat_capture_note[index];
        if note > 0 || self.repeat_latched[index] {
            outbox.repeat(
                Self::lock_repeat_owner(note),
                RepeatPhase::Up,
                note,
                DRUM_CHANNEL,
                110,
                self.drum_repeat_for_note(note).as_wire(),
            );
        }
        self.repeat_latched[index] = false;
        self.repeat_held[index] = 0;
        self.repeat_capture_due[index] = None;
    }
    pub(in crate::model) fn clear_drum_repeats(&mut self, outbox: &mut Outbox) {
        for index in 0..DRUM_MODEL_COUNT {
            if self.repeat_voice_active(index) {
                self.stop_repeat_voice(index, outbox);
            }
        }
        self.repeat_held = [0; DRUM_MODEL_COUNT];
        self.repeat_latched = [false; DRUM_MODEL_COUNT];
        self.repeat_capture_due = [None; DRUM_MODEL_COUNT];
    }
    pub(in crate::model) fn toggle_drum_repeat_lock(&mut self, outbox: &mut Outbox) {
        self.drum_repeat_lock = !self.drum_repeat_lock;
        if !self.drum_repeat_lock {
            for index in 0..DRUM_MODEL_COUNT {
                if self.repeat_latched[index] && self.repeat_held[index] == 0 {
                    self.stop_repeat_voice(index, outbox);
                } else {
                    self.repeat_latched[index] = false;
                }
            }
        }
        self.sync_drum_repeat_map(outbox);
        self.status_line = if self.drum_repeat_lock {
            "REPEAT LOCK — tap a pad to latch the grid".into()
        } else {
            "REPEAT HOLD — keep the pad down".into()
        };
        self.push_log(self.status_line.clone());
        self.mark_dirty();
    }
    pub(in crate::model) fn begin_screen_drum(&mut self, note: u8, gesture: u32, outbox: &mut Outbox) -> bool {
        let repeat = self.drum_repeat_for_note(note);
        let index = drum_model_for_note(note).index();
        if !repeat.is_on() {
            outbox.note_on(DRUM_CHANNEL, note, 110);
            self.seq.push_note(true, DRUM_CHANNEL, note, 110);
            self.push_pad_rec(true, DRUM_CHANNEL, note, 110);
            return false;
        }
        if self.drum_repeat_lock && self.repeat_latched[index] {
            self.stop_repeat_voice(index, outbox);
            self.status_line = format!("{} repeat off", drum_model_for_note(note).name());
            return false;
        }
        let owner = if self.drum_repeat_lock {
            Self::lock_repeat_owner(note)
        } else {
            gesture
        };
        outbox.repeat(
            owner,
            RepeatPhase::Down,
            note,
            DRUM_CHANNEL,
            110,
            repeat.as_wire(),
        );
        let now = Instant::now();
        self.record_repeat_note_on_at(note, 110, now);
        self.hold_repeat_voice(note, now);
        if self.drum_repeat_lock {
            self.repeat_latched[index] = true;
        }
        true
    }
    pub(in crate::model) fn release_screen_drum(
        &mut self,
        note: u8,
        gesture: u32,
        repeating: bool,
        outbox: &mut Outbox,
    ) {
        let index = drum_model_for_note(note).index();
        if repeating && !(self.drum_repeat_lock && self.repeat_latched[index]) {
            outbox.repeat(
                gesture,
                RepeatPhase::Up,
                note,
                DRUM_CHANNEL,
                110,
                self.drum_repeat_for_note(note).as_wire(),
            );
        } else if !repeating {
            outbox.note_off(DRUM_CHANNEL, note);
        }
        if repeating {
            self.release_repeat_voice(index);
        }
        self.seq.push_note(false, DRUM_CHANNEL, note, 0);
        self.push_pad_rec(false, DRUM_CHANNEL, note, 0);
    }
    pub(in crate::model) fn record_repeat_hit(&mut self, note: u8, at: Instant) {
        if self.seq.is_recording() {
            if let Some(origin) = self.seq.rec_origin() {
                let t = at.saturating_duration_since(origin).as_secs_f64();
                self.seq.push_note_at(false, DRUM_CHANNEL, note, 0, t);
                self.seq.push_note_at(true, DRUM_CHANNEL, note, 110, t);
            }
        }
        if self.pads_recording.is_some() {
            if let Some(origin) = self.pad_rec_started {
                let t = at.saturating_duration_since(origin).as_secs_f64();
                self.push_pad_rec_at(false, DRUM_CHANNEL, note, 0, t);
                self.push_pad_rec_at(true, DRUM_CHANNEL, note, 110, t);
            }
        }
    }
    pub(in crate::model) fn capture_held_repeats_at(&mut self, now: Instant) {
        if !self.seq.is_recording() && self.pads_recording.is_none() {
            return;
        }
        let Some(grid_origin) = self.recording_origin() else {
            return;
        };
        let bpm = self.record_bpm();
        let mut hits = Vec::new();
        for index in 0..DRUM_MODEL_COUNT {
            if !self.repeat_voice_active(index) {
                self.repeat_capture_due[index] = None;
                continue;
            }
            let note = self.repeat_capture_note[index];
            if note == 0 {
                continue;
            }
            let Some(interval) = self.drum_repeat_for_note(note).interval_secs(bpm) else {
                self.repeat_capture_due[index] = None;
                continue;
            };
            if interval <= 0.0 {
                self.repeat_capture_due[index] = None;
                continue;
            }
            if self.repeat_capture_due[index].is_none() {
                let t = now.saturating_duration_since(grid_origin).as_secs_f64();
                let next = (t / interval).floor() * interval + interval;
                self.repeat_capture_due[index] =
                    Some(grid_origin + Duration::from_secs_f64(next.max(0.0)));
            }
            let mut due = match self.repeat_capture_due[index] {
                Some(due) => due,
                None => continue,
            };
            let mut n = 0u32;
            while due <= now && n < 32 {
                hits.push((note, due));
                due += Duration::from_secs_f64(interval);
                n += 1;
            }
            self.repeat_capture_due[index] = Some(due);
        }
        for (note, due) in hits {
            self.record_repeat_hit(note, due);
        }
    }
    pub fn edit_drum_repeat(&self) -> RepeatDivisionChoice {
        if self.kit_all_drums {
            self.drum_repeat[0]
        } else {
            self.drum_repeat[self.selected_drum_model().index()]
        }
    }
    pub fn edit_drum_repeat_mixed(&self) -> bool {
        self.kit_all_drums && self.drum_repeat.iter().any(|d| *d != self.drum_repeat[0])
    }
    pub fn note_repeat_button_label(&self) -> String {
        if self.edit_drum_repeat_mixed() {
            "NOTE REPEAT: MIXED".into()
        } else {
            format!("NOTE REPEAT: {}", self.edit_drum_repeat().label())
        }
    }
    pub(in crate::model) fn open_kit_edit(&mut self) {
        self.kit_repeat_open = false;
        self.kit_edit_open = true;
        self.kit_wave_dirty = true;
        let name = if self.kit_all_drums {
            "ALL DRUMS".to_string()
        } else {
            self.selected_drum_model().name().replace('_', " ")
        };
        self.status_line = format!("{name} — sliders reshape this voice");
        self.mark_dirty();
    }
    pub(in crate::model) fn open_kit_repeat(&mut self) {
        self.kit_edit_open = false;
        self.kit_repeat_open = true;
        let name = if self.kit_all_drums {
            "ALL DRUMS".to_string()
        } else {
            self.selected_drum_model().name().replace('_', " ")
        };
        self.status_line = format!("{name} — note repeat");
        self.mark_dirty();
    }
    pub(in crate::model) fn apply_drum_repeat(&mut self, choice: RepeatDivisionChoice, outbox: &mut Outbox) {
        if self.kit_all_drums {
            self.drum_repeat = [choice; DRUM_MODEL_COUNT];
            self.status_line = format!("ALL DRUMS note repeat {}", choice.label());
        } else {
            let model = self.selected_drum_model().index();
            self.drum_repeat[model] = choice;
            self.status_line = format!(
                "{} note repeat {}",
                self.selected_drum_model().name().replace('_', " "),
                choice.label()
            );
        }
        self.kit_repeat_open = false;
        self.sync_drum_repeat_map(outbox);
        if !choice.is_on() {
            let models = if self.kit_all_drums {
                (0..DRUM_MODEL_COUNT).collect::<Vec<_>>()
            } else {
                vec![self.selected_drum_model().index()]
            };
            for index in models {
                if self.repeat_voice_active(index) {
                    self.stop_repeat_voice(index, outbox);
                }
            }
        }
        self.mark_dirty();
    }
    pub(in crate::model) fn audition_selected_drum(&mut self, outbox: &mut Outbox) {
        let note = self.selected_kit_note();
        outbox.note_on(DRUM_CHANNEL, note, 110);
        outbox.note_off(DRUM_CHANNEL, note);
        self.status_line = format!(
            "play {}",
            self.selected_drum_model().name().replace('_', " ")
        );
        self.mark_dirty();
    }
    pub(in crate::model) fn apply_kit_slider(
        &mut self,
        index: usize,
        py: i32,
        moving: bool,
        locked_drum: Option<u8>,
        outbox: &mut Outbox,
    ) {
        if index >= Self::DRUM_MACRO_NAMES.len() {
            return;
        }
        let track = self.layout.kit_edit_slider(index);
        let Some(value) = Self::vertical_slider_t(track, py) else {
            return;
        };
        let all_drums = locked_drum.is_none();
        let prev = if all_drums {
            self.drum_group_macros[index]
        } else {
            let model = locked_drum.unwrap_or(0) as usize % DRUM_MODEL_COUNT;
            self.drum_macros[model][index]
        };
        if !Self::accept_slider_value(prev, value, moving) {
            return;
        }
        self.apply_kit_slider_value(index, value, locked_drum, outbox);
    }
    pub(in crate::model) fn apply_kit_slider_value(
        &mut self,
        index: usize,
        value: f32,
        locked_drum: Option<u8>,
        outbox: &mut Outbox,
    ) {
        if index >= Self::DRUM_MACRO_NAMES.len() {
            return;
        }
        let value = value.clamp(0.0, 1.0);
        let all_drums = locked_drum.is_none();
        let name = Self::DRUM_MACRO_NAMES[index];
        if all_drums {
            self.kit_all_drums = true;
            self.drum_group_macros[index] = value;
            for pad in self.drum_macros.iter_mut() {
                pad[index] = value;
            }
            outbox.synth(name, value);
            self.status_line = format!("ALL DRUMS {} {:.2}", Self::DRUM_MACRO_LABELS[index], value);
        } else {
            let model = locked_drum.unwrap_or(0) as usize % DRUM_MODEL_COUNT;
            self.drum_macros[model][index] = value;
            outbox.synth_drum(name, value, Some(model as u8));
            self.status_line = format!(
                "{} {} {:.2}",
                DrumModel::from_index(model).name().replace('_', " "),
                Self::DRUM_MACRO_LABELS[index],
                value
            );
        }
        self.kit_wave_dirty = true;
        self.mark_dirty();
    }
    pub(in crate::model) fn rebuild_kit_wave(&mut self) {
        let m = self.edit_drum_macros();
        let macros = DrumMacros {
            tone: m[0],
            noise: m[1],
            pitch: m[2],
            decay: m[3],
            level: m[4],
        };
        let mut buf = [0.0f32; DRUM_PREVIEW_SAMPLES];
        DrumKit::preview(
            self.selected_drum_model(),
            macros,
            DRUM_PREVIEW_SR,
            7,
            &mut buf,
        );
        downsample_wave(&buf, &mut self.kit_wave);
        self.kit_wave_dirty = false;
        self.mark_dirty();
    }
    pub(in crate::model) fn apply_fx_slider(
        &mut self,
        index: usize,
        px: i32,
        py: i32,
        moving: bool,
        outbox: &mut Outbox,
    ) {
        if index >= Layout::FX_SLIDER_COUNT {
            return;
        }
        let track = self.layout.settings_fx_slider(index);
        let Some(value) = Self::horizontal_slider_t(track, px, py) else {
            return;
        };
        let prev = match self.fx_target {
            FxEditTarget::Bus => self.fx_bus[index],
            FxEditTarget::Voice => self.fx_voice[index],
            FxEditTarget::DrumGroup => self.fx_drum[index],
        };
        if !Self::accept_slider_value(prev, value, moving) {
            return;
        }
        self.set_fx_slider_unit(index, value, outbox);
    }
    pub(in crate::model) fn set_fx_slider_unit(&mut self, index: usize, value: f32, outbox: &mut Outbox) {
        if index >= Layout::FX_INSERT_COUNT {
            return;
        }
        let value = value.clamp(0.0, 1.0);
        let name = Self::FX_PARAM_NAMES[index];
        match self.fx_target {
            FxEditTarget::Bus => {
                self.fx_bus[index] = value;
                outbox.fx_bus(name, value);
                self.status_line = format!("bus {name} {:.2}", value);
            }
            FxEditTarget::Voice => {
                self.apply_voice_insert_fx(index, name, value, outbox);
                self.status_line = format!(
                    "voice {} {} {:.2}",
                    self.fx_voice_scope.label(),
                    name,
                    value
                );
            }
            FxEditTarget::DrumGroup => {
                self.fx_drum[index] = value;
                outbox.fx_drum_group(name, value);
                self.status_line = format!("drums {name} {:.2}", value);
            }
        }
        self.mark_dirty();
    }
    pub fn punch_active(&self) -> bool {
        self.punch_locked || self.punch_grabbing || self.punch_armed.iter().any(|on| *on)
    }
    pub(in crate::model) fn clear_punch(&mut self, outbox: &mut Outbox) {
        for i in 0..Layout::PUNCH_PAD_COUNT {
            if self.punch_armed[i] {
                self.push_punch_fx_amount(i as u8, 0.0, outbox);
            }
            self.punch_armed[i] = false;
        }
        if self.punch_locked || self.punch_grabbing {
            self.punch_locked = false;
            self.punch_grabbing = false;
            self.each_keys_punch_source(outbox, |o, src| o.punch_lock(src, false));
        }
        self.sync_punch_bank();
        self.status_line = format!(
            "{} punch off",
            jambox_core::PunchSource::from_u8(self.punch_source).label()
        );
    }
    pub(in crate::model) fn set_punch_pads_fx(&mut self, enabled: bool, outbox: &mut Outbox) {
        self.punch_pads_fx = enabled;
        if !enabled {
            self.punch_aftertouch_pad = None;
        } else if self.mode == UiMode::Fx {
            // Order: map first, then pads flag — steal needs both.
            outbox.knob_map("punch");
        }
        outbox.punch_pads(enabled);
        self.status_line = if enabled {
            "pads → FX".into()
        } else {
            "pads → kit (ch10)".into()
        };
        self.mark_dirty();
    }
    pub(in crate::model) fn apply_phrase_pad_midi(&mut self, notice: &MidiNotice, outbox: &mut Outbox) -> bool {
        if self.mode != UiMode::Pads || self.pads_edit {
            return false;
        }
        let kind = notice.kind.to_ascii_lowercase();
        if kind != "note_on" && kind != "noteon" {
            return false;
        }
        if notice.velocity.unwrap_or(0) == 0 {
            return true;
        }
        let note = notice.note.unwrap_or(255);
        let profile = self.profile_for_notice(notice);
        let Some(cell) = profile.is_phrase_pad_hit(notice.channel, note) else {
            return false;
        };
        self.toggle_phrase(cell, outbox);
        true
    }
    pub(in crate::model) fn apply_punch_midi(&mut self, notice: &MidiNotice, outbox: &mut Outbox) -> bool {
        if self.mode != UiMode::Fx {
            return false;
        }
        let kind = notice.kind.to_ascii_lowercase();
        // Knobs often share the keys channel. Pad toggles: wire ch10 only.
        let profile = self.profile_for_notice(notice);
        if kind == "control_change" || kind == "cc" {
            let Some(index) = profile.punch_index_for_knob(notice.control.unwrap_or(255)) else {
                return false;
            };
            let raw = notice.value.unwrap_or(0).min(127) as u8;
            let unit =
                midi_core::apply_knob_cc(profile.knob_encoding, self.punch_amount[index], raw);
            self.set_punch_amount_unit(index, unit, outbox);
            return true;
        }
        if kind == "channel_pressure" || kind == "aftertouch" {
            // Channel AT has no note — only the last touched punch pad, never a
            // broadcast. DRUMS mode (pads play kit) never moves FX pad levels.
            if !self.punch_aftertouch || !self.punch_pads_fx {
                return false;
            }
            let Some(index) = self.punch_aftertouch_pad else {
                return false;
            };
            let unit = (notice.value.unwrap_or(0) as f32 / 127.0).clamp(0.0, 1.0);
            self.set_punch_amount_unit(index, unit, outbox);
            return true;
        }
        if !self.punch_pads_fx {
            return false;
        }
        let note = notice.note.unwrap_or(255);
        if !profile.is_fx_pad_hit(notice.channel, note) {
            return false;
        }
        if kind == "note_on" || kind == "noteon" {
            if notice.velocity.unwrap_or(0) == 0 {
                return true;
            }
            if let Some(index) = profile.punch_index_for_pad(note) {
                self.punch_aftertouch_pad = Some(index);
                self.toggle_punch_arm(index, outbox);
                return true;
            }
        }
        if kind == "note_off" || kind == "noteoff" {
            return true;
        }
        if kind == "poly_pressure" || kind == "polypressure" || kind == "polyaftertouch" {
            if !profile.is_fx_pad_hit(notice.channel, note) {
                return false;
            }
            let Some(index) = profile.punch_index_for_pad(note) else {
                return false;
            };
            self.punch_aftertouch_pad = Some(index);
            if !self.punch_aftertouch {
                // Still consume so the FX page does not leak pad pressure elsewhere.
                return true;
            }
            let unit = (notice.value.unwrap_or(0) as f32 / 127.0).clamp(0.0, 1.0);
            self.set_punch_amount_unit(index, unit, outbox);
            return true;
        }
        false
    }
    pub(in crate::model) fn set_punch_amount(&mut self, index: usize, py: i32, outbox: &mut Outbox) {
        if index >= Layout::PUNCH_PAD_COUNT {
            return;
        }
        let amount = self.layout.punch_amount_at(index, py);
        self.set_punch_amount_unit(index, amount, outbox);
    }
    pub(in crate::model) fn set_punch_amount_unit(&mut self, index: usize, amount: f32, outbox: &mut Outbox) {
        if index >= Layout::PUNCH_PAD_COUNT {
            return;
        }
        let amount = amount.clamp(0.0, 1.0);
        self.punch_amount[index] = amount;
        self.sync_punch_bank();
        if self.punch_armed[index] {
            self.push_punch_fx_amount(index as u8, amount, outbox);
        }
        let division = if self.punch_grid_mode == jambox_core::PunchGridMode::Beat
            && jambox_core::punch_slot_has_grid(index)
        {
            format!(" {}", jambox_core::punch_grid_label(amount))
        } else {
            String::new()
        };
        self.status_line = format!(
            "{} {}{} {:.0}%{}",
            jambox_core::PunchSource::from_u8(self.punch_source).label(),
            jambox_core::PUNCH_LABELS[index],
            division,
            amount * 100.0,
            if self.punch_armed[index] { " on" } else { "" }
        );
    }
    pub(in crate::model) fn toggle_punch_arm(&mut self, index: usize, outbox: &mut Outbox) {
        if index >= Layout::PUNCH_PAD_COUNT {
            return;
        }
        self.punch_armed[index] = !self.punch_armed[index];
        let amount = if self.punch_armed[index] {
            self.punch_amount[index]
        } else {
            0.0
        };
        self.sync_punch_bank();
        self.push_punch_fx_amount(index as u8, amount, outbox);
        self.status_line = format!(
            "{} {} {} {:.0}%",
            jambox_core::PunchSource::from_u8(self.punch_source).label(),
            jambox_core::PUNCH_LABELS[index],
            if self.punch_armed[index] { "on" } else { "off" },
            self.punch_amount[index] * 100.0
        );
    }
    pub(in crate::model) fn is_punch_destroy_param(name: &str) -> bool {
        matches!(
            name,
            "punch_slice" | "punch_crush" | "punch_rpt" | "punch_tape" | "punch_drop"
        )
    }
    pub(in crate::model) fn punch_destroy_slot(name: &str) -> Option<usize> {
        match name {
            "punch_slice" => Some(jambox_core::PUNCH_SLICE as usize),
            "punch_crush" => Some(jambox_core::PUNCH_CRUSH as usize),
            "punch_rpt" => Some(jambox_core::PUNCH_RPT as usize),
            "punch_tape" => Some(jambox_core::PUNCH_TAPE as usize),
            "punch_drop" => Some(jambox_core::PUNCH_DROP as usize),
            _ => None,
        }
    }
    pub(in crate::model) fn set_punch_source(&mut self, source: u8) {
        self.sync_punch_bank();
        self.punch_source = jambox_core::PunchSource::from_u8(source).as_u8();
        let s = self.punch_source as usize;
        self.punch_amount = self.punch_bank[s];
        self.punch_armed = self.punch_armed_bank[s];
        self.punch_locked = self.punch_locked_bank[s];
        self.punch_grabbing = self.punch_grabbing_bank[s];
        self.status_line = format!(
            "punch buffer {}",
            jambox_core::PunchSource::from_u8(self.punch_source).label()
        );
        self.mark_dirty();
    }
    pub(in crate::model) fn cycle_punch_source(&mut self) {
        self.set_punch_source(
            jambox_core::PunchSource::from_u8(self.punch_source)
                .next()
                .as_u8(),
        );
    }
    pub(in crate::model) fn cycle_punch_rpt_mode(&mut self, outbox: &mut Outbox) {
        self.punch_rpt_mode = self.punch_rpt_mode.next();
        outbox.punch_rpt_mode(self.punch_rpt_mode.as_u8());
        self.status_line = match self.punch_rpt_mode {
            jambox_core::PunchRptMode::Refresh => {
                "RPT↻ — each hit loops what you just heard".into()
            }
            jambox_core::PunchRptMode::Hold => "RPTH — keeps that loop until CLEAR".into(),
        };
        self.mark_dirty();
    }
    pub(in crate::model) fn cycle_punch_grid(&mut self, outbox: &mut Outbox) {
        self.punch_grid_mode = self.punch_grid_mode.next();
        outbox.punch_grid(self.punch_grid_mode.as_u8());
        self.status_line = match self.punch_grid_mode {
            jambox_core::PunchGridMode::Beat => "BEAT — 1/4 1/8 1/16 1/32".into(),
            jambox_core::PunchGridMode::Smooth => {
                "SMOOTH — full capture at the bottom, shorter toward the top".into()
            }
        };
        self.mark_dirty();
    }
    pub(in crate::model) fn cycle_fx_target(&mut self) {
        self.fx_target = match self.fx_target {
            FxEditTarget::Bus => FxEditTarget::Voice,
            FxEditTarget::Voice => FxEditTarget::DrumGroup,
            FxEditTarget::DrumGroup => FxEditTarget::Bus,
        };
        self.status_line = match self.fx_target {
            FxEditTarget::Bus => "FX target: BUS".into(),
            FxEditTarget::Voice => format!(
                "FX target: VOICE — {}",
                self.fx_voice_scope.label()
            ),
            FxEditTarget::DrumGroup => "FX target: DRUM GROUP".into(),
        };
        self.mark_dirty();
    }
    pub(in crate::model) fn cycle_fx_voice_scope(&mut self) {
        self.fx_target = FxEditTarget::Voice;
        let i = session::VoiceFxScope::ALL
            .iter()
            .position(|s| *s == self.fx_voice_scope)
            .unwrap_or(0);
        self.fx_voice_scope =
            session::VoiceFxScope::ALL[(i + 1) % session::VoiceFxScope::ALL.len()];
        self.status_line = format!("VOICE FX → {}", self.fx_voice_scope.label());
        self.mark_dirty();
    }
    pub fn voice_fx_sliders(&self) -> &[f32; 6] {
        match self.fx_voice_scope {
            session::VoiceFxScope::Seq => &self.fx_seq,
            session::VoiceFxScope::Live | session::VoiceFxScope::Both => &self.fx_voice,
        }
    }
    pub(in crate::model) fn apply_voice_insert_fx(&mut self, index: usize, name: &str, value: f32, outbox: &mut Outbox) {
        if self.fx_voice_scope.includes_live() {
            self.fx_voice[index] = value;
        }
        if self.fx_voice_scope.includes_seq() {
            self.fx_seq[index] = value;
        }
        self.push_scoped_voice_fx(name, value, outbox);
    }
    pub(in crate::model) fn push_scoped_voice_fx(&mut self, name: &str, value: f32, outbox: &mut Outbox) {
        if self.fx_voice_scope.includes_live() {
            let a = self.morph_a;
            let b = self.morph_b;
            outbox.fx_voice(a, name, value);
            if b != a {
                outbox.fx_voice(b, name, value);
            }
        }
        if self.fx_voice_scope.includes_seq() {
            outbox.fx_clip(SEQ_CLIP_SLOT, name, value);
        }
    }
    pub(in crate::model) fn push_scoped_voice_punch_fx(&self, slot: u8, amount: f32, outbox: &mut Outbox) {
        if self.fx_voice_scope.includes_live() {
            outbox.punch_fx(jambox_core::PunchSource::Keys.as_u8(), slot, amount);
        }
        if self.fx_voice_scope.includes_seq() {
            outbox.punch_fx(jambox_core::PunchSource::Seq.as_u8(), slot, amount);
        }
    }
    pub(in crate::model) fn push_legacy_keys_punch_fx(&self, slot: u8, amount: f32, outbox: &mut Outbox) {
        outbox.punch_fx(jambox_core::PunchSource::Keys.as_u8(), slot, amount);
        outbox.punch_fx(jambox_core::PunchSource::Seq.as_u8(), slot, amount);
    }
    pub(in crate::model) fn push_punch_fx_amount(&self, slot: u8, amount: f32, outbox: &mut Outbox) {
        if self.punch_source == jambox_core::PunchSource::Keys.as_u8() {
            if self.fx_target == FxEditTarget::Voice {
                self.push_scoped_voice_punch_fx(slot, amount, outbox);
            } else {
                self.push_legacy_keys_punch_fx(slot, amount, outbox);
            }
        } else {
            outbox.punch_fx(self.punch_source, slot, amount);
        }
    }
    pub(in crate::model) fn each_keys_punch_source<F: Fn(&mut Outbox, u8)>(&self, outbox: &mut Outbox, f: F) {
        if self.punch_source == jambox_core::PunchSource::Keys.as_u8() {
            if self.fx_target == FxEditTarget::Voice {
                if self.fx_voice_scope.includes_live() {
                    f(outbox, jambox_core::PunchSource::Keys.as_u8());
                }
                if self.fx_voice_scope.includes_seq() {
                    f(outbox, jambox_core::PunchSource::Seq.as_u8());
                }
            } else {
                f(outbox, jambox_core::PunchSource::Keys.as_u8());
                f(outbox, jambox_core::PunchSource::Seq.as_u8());
            }
        } else {
            f(outbox, self.punch_source);
        }
    }
    pub(in crate::model) fn sync_punch_bank(&mut self) {
        let s = (self.punch_source as usize).min(2);
        self.punch_bank[s] = self.punch_amount;
        self.punch_armed_bank[s] = self.punch_armed;
        self.punch_locked_bank[s] = self.punch_locked;
        self.punch_grabbing_bank[s] = self.punch_grabbing;
    }
    pub(in crate::model) fn mix_slider_value(track: Rect, py: i32) -> f32 {
        let y = 1.0 - ((py - track.y) as f32 / track.h.max(1) as f32);
        y.clamp(0.0, 1.0)
    }
    pub(in crate::model) fn apply_mix_bus(&mut self, index: usize, py: i32, outbox: &mut Outbox) {
        let track = self.layout.mix_bus_slider(index);
        let t = Self::mix_slider_value(track, py);
        self.apply_mix_bus_unit(index, t, outbox);
    }
    pub(in crate::model) fn apply_env_slider(&mut self, index: usize, py: i32, outbox: &mut Outbox) {
        let track = self.layout.env_slider(index);
        let Some(t) = Self::vertical_slider_t(track, py) else {
            return;
        };
        self.set_env_slider_unit(index, t, outbox);
    }
    pub(in crate::model) fn set_env_slider_unit(&mut self, index: usize, t: f32, outbox: &mut Outbox) {
        let t = t.clamp(0.0, 1.0);
        match index % Layout::ENV_SLIDER_COUNT {
            0 => {
                self.synth_params[3] = t;
                outbox.synth("attack", t);
                self.status_line = format!("ATTACK {:.2}", t);
            }
            1 => {
                self.env_decay = t;
                outbox.synth("decay", t);
                self.status_line = format!("DECAY {:.2}", t);
            }
            2 => {
                self.env_sustain = t;
                outbox.synth("sustain_level", t);
                self.status_line = format!("SUSTAIN {:.2}", t);
            }
            _ => {
                self.synth_params[4] = t;
                outbox.synth("release", t);
                self.status_line = format!("RELEASE {:.2}", t);
            }
        }
        self.mark_dirty();
    }
    pub(in crate::model) fn apply_mix_cc(&mut self, notice: &MidiNotice) -> bool {
        let profile = self.profile_for_notice(notice);
        if !profile.faders_on_channel(notice.channel) {
            return false;
        }
        let Some(index) = profile.fader_index(notice.control.unwrap_or(255)) else {
            return false;
        };
        let t = (notice.value.unwrap_or(0) as f32 / 127.0).clamp(0.0, 1.0);
        let mut out = Outbox::new();
        self.apply_mix_bus_unit(index, t, &mut out);
        // Engine already applied the CC; keep the MIX page in sync only.
        let _ = out.take();
        true
    }
    pub(in crate::model) fn apply_mix_bus_unit(&mut self, index: usize, t: f32, outbox: &mut Outbox) {
        let t = t.clamp(0.0, 1.0);
        match index {
            Layout::MIX_LIVE => {
                self.synth_params[2] = t;
                outbox.synth("level", t);
                self.status_line = format!("KEYS {:.2}", t);
            }
            Layout::MIX_KIT => {
                self.drum_level = t;
                outbox.synth("drum_level", t);
                self.status_line = format!("DRUMS {:.2}", t);
            }
            Layout::MIX_SEQ_DRUM => {
                let gain = (t * 2.0).clamp(0.0, 2.0);
                self.seq_drum_level = gain;
                outbox.clip_gain(SEQ_DRUM_MIX_SLOT, gain);
                self.status_line = format!("SEQ DRM {:.2}", gain);
            }
            Layout::MIX_SEQ_KEY => {
                let gain = (t * 2.0).clamp(0.0, 2.0);
                self.seq_level = gain;
                outbox.clip_gain(SEQ_CLIP_SLOT, gain);
                self.status_line = format!("SEQ KEY {:.2}", gain);
            }
            Layout::MIX_SEQ_KAOSS => {
                let gain = (t * 2.0).clamp(0.0, 2.0);
                self.seq_kaoss_level = gain;
                outbox.clip_gain(SEQ_KAOSS_MIX_SLOT, gain);
                self.status_line = format!("SEQ KSS {:.2}", gain);
            }
            Layout::MIX_MIC => {
                self.input_level = t;
                outbox.synth("input_level", t);
                self.status_line = format!("MIC {:.2}", t);
            }
            _ => return,
        }
        self.mark_dirty();
    }
    pub(in crate::model) fn apply_mix_pad(&mut self, index: usize, py: i32, outbox: &mut Outbox) {
        if index >= 16 || self.phrases[index].empty {
            return;
        }
        let track = self.layout.mix_pad_cell(index);
        let t = Self::mix_slider_value(track, py);
        let gain = (t * 2.0).clamp(0.1, 2.0);
        self.phrases[index].gain = gain;
        outbox.clip_gain(index as u8, gain);
        let dir = phrases::phrases_dir_from_env();
        let _ = phrases::save_pad(&dir, index, &self.phrases[index], self.bpm);
        self.status_line = format!("{} {:.1}", phrases::pad_label(index), gain);
        self.mark_dirty();
    }
    pub(in crate::model) fn push_voice_fx(&mut self, name: &str, value: f32, outbox: &mut Outbox) {
        self.push_scoped_voice_fx(name, value, outbox);
    }
    pub(in crate::model) fn nudge_vibrato_depth(&mut self, delta_semis: f32, outbox: &mut Outbox) {
        self.vibrato_depth = (self.vibrato_depth + delta_semis).clamp(0.0, 2.0);
        outbox.synth("vibrato_depth", self.vibrato_depth / 2.0);
        // Tk: bumping depth with wheel-gate off arms always-on so it is audible.
        if self.vibrato_always < 0.01 && delta_semis > 0.0 {
            self.vibrato_always = 1.0;
            outbox.synth("vibrato_always", 1.0);
        }
        self.status_line = format!("vib depth {:.2} st", self.vibrato_depth);
        self.mark_dirty();
    }
    pub(in crate::model) fn nudge_vibrato_rate(&mut self, delta_hz: f32, outbox: &mut Outbox) {
        self.vibrato_rate = (self.vibrato_rate + delta_hz).clamp(1.0, 9.0);
        outbox.synth(
            "vibrato_rate",
            ((self.vibrato_rate - 1.0) / 8.0).clamp(0.0, 1.0),
        );
        self.status_line = format!("vib rate {:.1} Hz", self.vibrato_rate);
        self.mark_dirty();
    }
    pub(in crate::model) fn toggle_vibrato_always(&mut self, outbox: &mut Outbox) {
        self.vibrato_always = if self.vibrato_always > 0.01 { 0.0 } else { 1.0 };
        outbox.synth("vibrato_always", self.vibrato_always);
        self.status_line = if self.vibrato_always > 0.01 {
            "Vibrato ON (screen control)".into()
        } else {
            "Vibrato follows mod wheel".into()
        };
        self.mark_dirty();
    }
    pub(in crate::model) fn restore_borrowed_vibrato(&mut self, outbox: &mut Outbox) {
        if !self.kaoss_vib_borrowed {
            return;
        }
        self.vibrato_depth = self.kaoss_vib_saved_depth;
        self.vibrato_rate = self.kaoss_vib_saved_rate;
        self.vibrato_always = self.kaoss_vib_saved_always;
        self.kaoss_vib_borrowed = false;
        self.push_vibrato_params(outbox);
    }
    pub(in crate::model) fn push_vibrato_params(&self, outbox: &mut Outbox) {
        outbox.synth("vibrato_always", self.vibrato_always);
        outbox.synth("vibrato_depth", self.vibrato_depth / 2.0);
        outbox.synth(
            "vibrato_rate",
            ((self.vibrato_rate - 1.0) / 8.0).clamp(0.0, 1.0),
        );
    }
    pub(in crate::model) fn tap_ui(&mut self, slot: usize, id: i32, gesture: u32, px: i32, py: i32) {
        self.fingers[slot] = Finger {
            active: true,
            id,
            gesture,
            x: 0.0,
            y: 0.0,
            px,
            py,
            surface: Surface::UiTap,
            gate_on: false,
        };
    }
    pub(in crate::model) fn emit_gesture_cc(&mut self, cc: u8, value: u8, outbox: &mut Outbox) {
        if !self.kaoss_out.includes_usb() {
            return;
        }
        let cc = cc & 0x7f;
        let value = value & 0x7f;
        if self.kaoss_gesture_cc[cc as usize] == Some(value) {
            return;
        }
        self.kaoss_gesture_cc[cc as usize] = Some(value);
        outbox.midi_emit(
            "cc",
            self.kaoss_channel,
            None,
            None,
            Some(cc),
            Some(u16::from(value)),
        );
    }
    pub(in crate::model) fn emit_gesture_pressure(&mut self, value: u8, outbox: &mut Outbox) {
        if !self.kaoss_out.includes_usb() {
            return;
        }
        let value = value & 0x7f;
        if self.kaoss_gesture_pressure == Some(value) {
            return;
        }
        self.kaoss_gesture_pressure = Some(value);
        outbox.midi_emit(
            "channel_pressure",
            self.kaoss_channel,
            None,
            None,
            None,
            Some(u16::from(value)),
        );
    }
    pub(in crate::model) fn apply_named_param(&mut self, name: &str, value: f32, outbox: &mut Outbox) {
        let mut v = value.clamp(0.0, 1.0);
        // Kaoss delay time / flanger rate snap to beat divisions from transport BPM.
        if name == "delay_time" {
            let label = tempo_fx_grid_label(v);
            v = tempo_fx_delay_unit(v, self.bpm);
            self.status_line = format!("DELAY {} @ {:.0}", label, self.bpm);
        } else if name == "flanger_rate" {
            let label = tempo_fx_grid_label(v);
            v = tempo_fx_flanger_rate_unit(v, self.bpm);
            self.status_line = format!("FL RATE {} @ {:.0}", label, self.bpm);
        }
        if Self::is_pad_fx_param(name) {
            self.push_kaoss_fx(name, v, outbox);
            return;
        }
        outbox.synth(name, v);
        if name == "width" {
            self.synth_width = v;
        }
        if name == "vibrato_rate" {
            // Engine maps 0..1 to 1–9 Hz. MIDI vibrato uses the Hz field.
            self.borrow_vibrato_for_kaoss();
            self.vibrato_rate = 1.0 + v * 8.0;
        }
        if let Some(i) = Self::synth_param_index(name) {
            self.synth_params[i] = v;
            if i == 0 {
                self.sync_wave_bank();
            }
        }
    }
    pub(in crate::model) fn emit_expr_wheel(&mut self, wheel: u16, outbox: &mut Outbox) {
        let mut mask = 0u16;
        if self.kaoss_out.includes_usb() {
            mask |= 1u16 << (self.kaoss_channel & 0x0f);
        }
        for ch in 0..16 {
            if self.midi_held[ch] > 0 {
                mask |= 1u16 << ch;
            }
        }
        for ch in 0..16u8 {
            if mask & (1u16 << ch) == 0 {
                continue;
            }
            if self.kaoss_expr_wheel[ch as usize] == wheel {
                continue;
            }
            outbox.midi_emit("pitch_bend", ch, None, None, None, Some(wheel));
            self.kaoss_expr_wheel[ch as usize] = wheel;
        }
    }
    pub(in crate::model) fn apply_fx_mix_sextet(&mut self, voice: [f32; 6], drum: [f32; 6], outbox: &mut Outbox) {
        for i in 0..6 {
            let live_changed =
                self.fx_voice_scope.includes_live() && (self.fx_voice[i] - voice[i]).abs() > 0.0005;
            let seq_changed =
                self.fx_voice_scope.includes_seq() && (self.fx_seq[i] - voice[i]).abs() > 0.0005;
            if live_changed {
                self.fx_voice[i] = voice[i];
            }
            if seq_changed {
                self.fx_seq[i] = voice[i];
            }
            if live_changed || seq_changed {
                self.push_scoped_voice_fx(Self::FX_PARAM_NAMES[i], voice[i], outbox);
            }
            if (self.fx_drum[i] - drum[i]).abs() > 0.0005 {
                self.fx_drum[i] = drum[i];
                outbox.fx_drum_group(Self::FX_PARAM_NAMES[i], drum[i]);
            }
        }
    }
    pub(in crate::model) fn voice_fx_slider_index(name: &str) -> Option<usize> {
        match name {
            "drive" => Some(0),
            "delay_mix" => Some(1),
            "reverb_mix" => Some(2),
            "flanger_mix" => Some(3),
            "chorus_mix" => Some(4),
            "phaser_mix" => Some(5),
            _ => None,
        }
    }
    pub(in crate::model) fn is_pad_fx_param(name: &str) -> bool {
        matches!(
            name,
            "drive"
                | "delay_mix"
                | "delay_time"
                | "delay_fb"
                | "reverb_mix"
                | "reverb_size"
                | "flanger_mix"
                | "chorus_mix"
                | "phaser_mix"
                | "flanger_rate"
                | "flanger_depth"
                | "flanger_fb"
        )
    }
    pub(crate) fn transpose_synth_key(&self, c4_note: u8) -> u8 {
        let deg = c4_note.saturating_sub(Layout::SYNTH_KEY_BASE);
        self.synth_key_base().saturating_add(deg).min(127)
    }
    pub(in crate::model) fn nudge_synth_octave(&mut self, delta: i8) {
        let next =
            (self.synth_octave + delta).clamp(Layout::SYNTH_OCTAVE_MIN, Layout::SYNTH_OCTAVE_MAX);
        if next == self.synth_octave {
            return;
        }
        self.synth_octave = next;
        self.status_line = format!("keyboard {}", Self::c_note_label(self.synth_key_base()));
        self.mark_dirty();
    }
    pub(in crate::model) fn c_note_label(midi: u8) -> String {
        let octave = (midi as i32 / 12) - 1;
        format!("C{octave}")
    }
    pub(in crate::model) fn open_synth_pick(&mut self, pick_a: bool) {
        self.synth_vib_open = false;
        self.synth_pick_a = Some(pick_a);
        self.synth_pick_scroll = 0;
        self.status_line = if pick_a {
            "pick wave A · drag to scroll".into()
        } else {
            "pick wave B · drag to scroll".into()
        };
    }
    pub(in crate::model) fn open_vib_menu(&mut self) {
        self.synth_pick_a = None;
        self.synth_vib_open = true;
        self.status_line = format!(
            "VIB {:.2} st · {:.1} Hz · {}",
            self.vibrato_depth,
            self.vibrato_rate,
            if self.vibrato_always > 0.01 {
                "ON"
            } else {
                "WHEEL"
            }
        );
        self.mark_dirty();
    }
    pub(in crate::model) fn home_grid(&self) -> crate::scroll::GridScroll {
        self.layout.home_grid_for(self.home_tile_order.len())
    }
    pub(in crate::model) fn reorder_home_tile(&mut self, from: usize, to: usize) {
        let len = self.home_tile_order.len();
        if from >= len || to >= len || from == to {
            return;
        }
        let mode = self.home_tile_order.remove(from);
        self.home_tile_order.insert(to, mode);
        self.status_line = format!(
            "{} → slot {}",
            crate::layout::home_tile_meta(mode)
                .map(|(t, _)| t)
                .unwrap_or("TILE"),
            to + 1
        );
    }
    pub(in crate::model) fn scroll_offset(&self, kind: ScrollKind) -> i32 {
        match kind {
            ScrollKind::SynthMorphPick => self.synth_pick_scroll,
            ScrollKind::KaossPicker => self.kaoss_picker_scroll,
            ScrollKind::KaossSettings => self.kaoss_settings_scroll,
            ScrollKind::Home => self.home_scroll,
            ScrollKind::Log => self.log_scroll as i32,
            ScrollKind::FmPatches => self.fm_patch_scroll,
            ScrollKind::SettingsPicker => self.settings_picker_scroll,
        }
    }
    pub(in crate::model) fn set_scroll_offset(&mut self, kind: ScrollKind, value: i32) {
        match kind {
            ScrollKind::SynthMorphPick => {
                let grid = self.layout.synth_voice_grid(self.wave_names.len());
                self.synth_pick_scroll = grid.clamp_scroll(value);
            }
            ScrollKind::KaossPicker => {
                if let Some(kind) = self.kaoss_picker {
                    let n = crate::kaoss_ui::picker_count(
                        kind,
                        self.kaoss_show_all,
                        self.kaoss_prog_filter,
                    );
                    let grid = self.layout.kaoss_picker_grid(kind, n, self.kaoss_show_all);
                    self.kaoss_picker_scroll = grid.clamp_scroll(value);
                }
            }
            ScrollKind::KaossSettings => {
                self.kaoss_settings_scroll =
                    value.clamp(0, self.layout.kaoss_settings_max_scroll());
            }
            ScrollKind::Home => {
                let max = self
                    .layout
                    .home_max_scroll(self.home_tile_order.len());
                self.home_scroll = value.clamp(0, max);
            }
            ScrollKind::Log => {
                let list = self.layout.log_list_scroll(self.log_lines.len());
                self.log_scroll = list.clamp_scroll(value.max(0) as usize);
            }
            ScrollKind::FmPatches => {
                let n = jambox_core::FM_RECIPE_COUNT + self.fm_patches.len();
                let grid = self.layout.fm_patch_grid(n);
                self.fm_patch_scroll = grid.clamp_scroll(value);
            }
            ScrollKind::SettingsPicker => {
                if let Some(kind) = self.settings_picker {
                    let n = self.settings_picker_count(kind);
                    let grid = self.layout.settings_picker_grid(n);
                    self.settings_picker_scroll = grid.clamp_scroll(value);
                }
            }
        }
        self.mark_dirty();
    }
    pub(in crate::model) fn apply_scroll_drag(
        &mut self,
        kind: ScrollKind,
        start_py: i32,
        py: i32,
        scroll_at_start: i32,
    ) {
        match kind {
            ScrollKind::SynthMorphPick
            | ScrollKind::KaossPicker
            | ScrollKind::KaossSettings
            | ScrollKind::Home
            | ScrollKind::FmPatches
            | ScrollKind::SettingsPicker => {
                let delta = start_py - py;
                self.set_scroll_offset(kind, scroll_at_start + delta);
            }
            ScrollKind::Log => {
                let list = self.layout.log_list_scroll(self.log_lines.len());
                let next = scroll::ListScroll::scroll_from_drag(
                    scroll_at_start as usize,
                    start_py,
                    py,
                    list.row_h,
                    list.max_scroll(),
                );
                if next != self.log_scroll {
                    self.log_scroll = next;
                    self.mark_dirty();
                }
            }
        }
    }
    pub(in crate::model) fn resolve_scroll_tap(&mut self, kind: ScrollKind, px: i32, py: i32, outbox: &mut Outbox) {
        match kind {
            ScrollKind::SynthMorphPick => {
                let grid = self.layout.synth_voice_grid(self.wave_names.len());
                if let Some(index) = grid.index_at(px, py, self.synth_pick_scroll) {
                    self.assign_morph_endpoint(index, outbox);
                }
            }
            ScrollKind::KaossPicker => {
                if let Some(picker) = self.kaoss_picker {
                    let n = crate::kaoss_ui::picker_count(
                        picker,
                        self.kaoss_show_all,
                        self.kaoss_prog_filter,
                    );
                    let grid = self
                        .layout
                        .kaoss_picker_grid(picker, n, self.kaoss_show_all);
                    if let Some(index) = grid.index_at(px, py, self.kaoss_picker_scroll) {
                        self.apply_kaoss_picker(index, outbox);
                    }
                }
            }
            ScrollKind::Log => {}
            ScrollKind::KaossSettings => {
                let hit = self.layout.kaoss_settings_control_at(
                    px,
                    py,
                    self.kaoss_settings_scroll,
                );
                self.apply_kaoss_settings_control(hit, outbox);
            }
            ScrollKind::Home => {
                let edit = self.layout.home_edit_btn(self.home_scroll);
                if edit.intersects(self.layout.content) && edit.contains(px, py) {
                    self.home_edit = !self.home_edit;
                    self.status_line = if self.home_edit {
                        "drag tiles — top = first".into()
                    } else {
                        "home layout saved".into()
                    };
                    if !self.home_edit {
                        self.mark_dirty();
                    }
                    return;
                }
                let grid = self.home_grid();
                if let Some(index) = grid.index_at(px, py, self.home_scroll) {
                    if let Some(mode) = self.home_tile_order.get(index).copied() {
                        self.push_nav_history(mode);
                        self.switch_mode(mode, outbox);
                    }
                }
            }
            ScrollKind::FmPatches => {
                let n = jambox_core::FM_RECIPE_COUNT + self.fm_patches.len();
                let grid = self.layout.fm_patch_grid(n);
                if let Some(index) = grid.index_at(px, py, self.fm_patch_scroll) {
                    self.load_fm_patch_index(index, outbox);
                }
            }
            ScrollKind::SettingsPicker => {
                if let Some(kind) = self.settings_picker {
                    let n = self.settings_picker_count(kind);
                    let grid = self.layout.settings_picker_grid(n);
                    if let Some(index) = grid.index_at(px, py, self.settings_picker_scroll) {
                        self.apply_settings_picker(index, outbox);
                    }
                }
            }
        }
    }
    pub(in crate::model) fn save_voice_as(&mut self, outbox: &mut Outbox) {
        self.ensure_library_loaded();
        let name_a = self
            .wave_names
            .get(self.morph_a as usize)
            .cloned()
            .unwrap_or_else(|| "a".into());
        let name_b = self
            .wave_names
            .get(self.morph_b as usize)
            .cloned()
            .unwrap_or_else(|| "b".into());
        let morph = self.synth_params[0];
        let drive = self.fx_bus[0];
        let tone = self.synth_params[1];
        let delay_mix = self.fx_bus[1];
        let reverb_mix = self.fx_bus[2];
        let flanger_mix = self.fx_voice[3];
        let existing = self.wave_names.clone();
        let morph_a = self.morph_a as usize;
        let morph_b = self.morph_b as usize;
        let Some(bank) = self.wave_bank.as_mut() else {
            self.status_line = "SAVE AS failed — no wave bank".into();
            return;
        };
        bank.set_morph_pair(morph_a, morph_b);
        bank.set_morph(morph);
        match voice_bake::save_as(
            bank,
            &existing,
            &name_a,
            &name_b,
            morph,
            drive,
            tone,
            delay_mix,
            reverb_mix,
            flanger_mix,
        ) {
            Ok(baked) => {
                self.wave_names = waves::list_wave_names(&waves::waves_dirs_from_env());
                if !self.wave_names.iter().any(|n| n == &baked.name) {
                    self.wave_names.push(baked.name.clone());
                }
                let idx = self
                    .wave_names
                    .iter()
                    .position(|n| n == &baked.name)
                    .unwrap_or(baked.index);
                self.morph_a = idx as u16;
                self.morph_b = idx as u16;
                self.synth_params[0] = 0.0;
                outbox.morph_pair(self.morph_a, self.morph_b);
                outbox.synth("morph", 0.0);
                self.sync_wave_bank();
                self.synth_pick_a = None;
                self.status_line = format!("saved {}", baked.name);
                self.push_log(format!(
                    "SAVE AS {} → {} + {} (dly={} rvb={})",
                    baked.name,
                    baked
                        .wav_path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("?"),
                    baked
                        .fx_path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("?"),
                    (delay_mix * 127.0) as i32,
                    (reverb_mix * 127.0) as i32,
                ));
                self.mark_dirty();
            }
            Err(e) => {
                self.status_line = format!("SAVE AS failed: {e}");
                self.push_log(format!("SAVE AS failed: {e}"));
            }
        }
    }
    pub(in crate::model) fn swap_morph_pair(&mut self, outbox: &mut Outbox) {
        std::mem::swap(&mut self.morph_a, &mut self.morph_b);
        self.synth_params[0] = 1.0 - self.synth_params[0];
        outbox.morph_pair(self.morph_a, self.morph_b);
        outbox.synth("morph", self.synth_params[0]);
        self.push_voice_fx("flanger_mix", self.fx_voice[3], outbox);
        self.sync_wave_bank();
        self.status_line = format!(
            "swap {} ↔ {}",
            self.wave_label(self.morph_a),
            self.wave_label(self.morph_b)
        );
    }
    pub(in crate::model) fn assign_morph_endpoint(&mut self, index: usize, outbox: &mut Outbox) {
        if index >= self.wave_names.len() {
            return;
        }
        let pick_a = self.synth_pick_a.unwrap_or(true);
        if pick_a {
            self.morph_a = index as u16;
        } else {
            self.morph_b = index as u16;
        }
        outbox.morph_pair(self.morph_a, self.morph_b);
        self.push_voice_fx("flanger_mix", self.fx_voice[3], outbox);
        self.sync_wave_bank();
        self.status_line = format!(
            "{} = {}",
            if pick_a { "A" } else { "B" },
            self.wave_label(index as u16)
        );
    }
    pub(in crate::model) fn load_preset(&mut self, index: usize, outbox: &mut Outbox) {
        self.preset_selected = index.min(7);
        let dir = presets::presets_dir_from_env();
        let Some(p) = presets::load_slot(&dir, self.preset_selected) else {
            self.status_line = format!("slot {} empty — SAVE first", self.preset_selected + 1);
            return;
        };
        self.synth_params = [p.morph, p.tone, p.level, p.attack, p.release];
        self.env_decay = p.env_decay.clamp(0.0, 1.0);
        self.env_sustain = p.env_sustain.clamp(0.0, 1.0);
        self.morph_a = p.morph_a;
        self.morph_b = p.morph_b;
        outbox.morph_pair(p.morph_a, p.morph_b);
        outbox.synth("morph", p.morph);
        outbox.synth("tone", p.tone);
        outbox.synth("level", p.level);
        outbox.synth("attack", p.attack);
        outbox.synth("decay", self.env_decay);
        outbox.synth("sustain_level", self.env_sustain);
        outbox.synth("release", p.release);
        self.sync_wave_bank();
        self.apply_preset_drum_repeat(&p, outbox);
        if let Some(files) = p.phrases.as_deref() {
            let bpm = p.bpm.unwrap_or(self.bpm).clamp(40.0, 240.0);
            self.bpm = bpm;
            self.seq.bpm = bpm;
            outbox.tempo(bpm);
            self.apply_preset_phrases(files, bpm, outbox);
            let n = self.phrases.iter().filter(|pad| !pad.empty).count();
            self.status_line = format!("loaded {} · {} pads", p.name, n);
        } else {
            self.status_line = format!("loaded {}", p.name);
        }
    }
    pub(in crate::model) fn apply_preset_drum_repeat(&mut self, p: &PresetSnapshot, outbox: &mut Outbox) {
        if p.drum_repeat.is_none() && p.drum_repeat_lock.is_none() {
            return;
        }
        if let Some(slots) = p.drum_repeat.as_deref() {
            self.set_drum_repeat_slots(slots);
        }
        if let Some(lock) = p.drum_repeat_lock {
            self.drum_repeat_lock = lock;
        }
        for index in 0..DRUM_MODEL_COUNT {
            if self.repeat_voice_active(index) && !self.drum_repeat[index].is_on() {
                self.stop_repeat_voice(index, outbox);
            }
        }
        self.sync_drum_repeat_map(outbox);
        self.mark_dirty();
    }
    pub(in crate::model) fn apply_preset_phrases(
        &mut self,
        files: &[Option<phrases::PhraseFile>],
        bpm: f32,
        outbox: &mut Outbox,
    ) {
        self.phrases = phrases::bank_from_snapshot(files, bpm);
        self.phrase_playing = [false; 16];
        self.phrases_loaded = true;
        let dir = phrases::phrases_dir_from_env();
        let _ = phrases::persist_bank(&dir, &self.phrases, bpm);
        for slot in 0..16 {
            outbox.clip_stop(slot as u8, "off");
            self.send_phrase_clip(slot, outbox);
        }
    }
    pub(in crate::model) fn save_preset(&mut self, index: usize) {
        let index = index.min(7);
        let dir = presets::presets_dir_from_env();
        let name = presets::load_slot(&dir, index)
            .map(|existing| existing.name)
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| format!("SLOT {}", index + 1));
        let phrases = phrases::snapshot_bank(&self.phrases, self.bpm);
        let n = phrases.iter().filter(|pad| pad.is_some()).count();
        let preset = PresetSnapshot {
            version: 3,
            name,
            morph: self.synth_params[0],
            tone: self.synth_params[1],
            level: self.synth_params[2],
            attack: self.synth_params[3],
            env_decay: self.env_decay,
            env_sustain: self.env_sustain,
            release: self.synth_params[4],
            morph_a: self.morph_a,
            morph_b: self.morph_b,
            bpm: Some(self.bpm),
            phrases: Some(phrases),
            drum_repeat: Some(self.drum_repeat_save_slots()),
            drum_repeat_lock: Some(self.drum_repeat_lock),
        };
        if presets::save_slot(&dir, index, &preset) {
            self.preset_occupied[index] = true;
            self.preset_selected = index;
            self.status_line = format!("saved {} · {} pads", preset.name, n);
        } else {
            self.status_line = "preset save failed".into();
        }
    }
    pub(in crate::model) fn delete_preset(&mut self, index: usize) {
        let dir = presets::presets_dir_from_env();
        let index = index.min(7);
        if presets::delete_slot(&dir, index) {
            self.preset_occupied[index] = false;
            self.status_line = format!("slot {} deleted", index + 1);
        } else {
            self.status_line = "preset delete failed".into();
        }
    }
    pub(in crate::model) fn factory_reset_synth(&mut self, outbox: &mut Outbox) {
        self.synth_params = [0.5, 0.5, 0.8, 0.05, 0.3];
        self.env_decay = 0.35;
        self.env_sustain = 1.0;
        self.release_drift = 0.5;
        self.drum_level = 1.0;
        self.input_level = 0.0;
        self.sweep = 0.5;
        self.synth_width = 0.6;
        self.vibrato_always = 0.0;
        self.vibrato_depth = 0.5;
        self.vibrato_rate = 5.0;
        self.morph_a = 0;
        self.morph_b = 1;
        outbox.morph_pair(self.morph_a, self.morph_b);
        outbox.synth("morph", self.synth_params[0]);
        outbox.synth("tone", self.synth_params[1]);
        outbox.synth("level", self.synth_params[2]);
        outbox.synth("drum_level", self.drum_level);
        outbox.synth("input_level", self.input_level);
        outbox.synth("sweep", self.sweep);
        outbox.synth("width", self.synth_width);
        outbox.synth("attack", self.synth_params[3]);
        outbox.synth("decay", self.env_decay);
        outbox.synth("sustain_level", self.env_sustain);
        outbox.synth("release", self.synth_params[4]);
        outbox.synth("release_drift", self.release_drift);
        self.push_vibrato_params(outbox);
        self.sync_wave_bank();
        self.status_line = "synth factory defaults".into();
        self.mark_dirty();
    }
    pub(in crate::model) fn open_pad_name(&mut self) {
        if !self.pads_edit {
            self.status_line = "switch to EDIT first".into();
            return;
        }
        let index = self.pads_selected.min(15);
        if self.phrases[index].empty {
            self.status_line = format!("{} empty — nothing to name", phrases::pad_label(index));
            return;
        }
        self.pad_name_open = true;
        self.pad_name_buf = self.phrases[index].name.clone();
        self.status_line = format!("name {}", phrases::pad_label(index));
        self.mark_dirty();
    }
    pub(in crate::model) fn type_pad_name(&mut self, index: u8) {
        let label = crate::layout::fm_name_key_label(index as usize);
        match label {
            "DEL" => {
                self.pad_name_buf.pop();
            }
            "SP" => {
                if !self.pad_name_buf.is_empty()
                    && !self.pad_name_buf.ends_with(' ')
                    && self.pad_name_buf.len() < 12
                {
                    self.pad_name_buf.push(' ');
                }
            }
            "" => {}
            other => {
                if self.pad_name_buf.len() < 12 {
                    self.pad_name_buf.push_str(other);
                }
            }
        }
        self.mark_dirty();
    }
    pub(in crate::model) fn commit_pad_name(&mut self) {
        let index = self.pads_selected.min(15);
        if self.phrases[index].empty {
            self.pad_name_open = false;
            self.status_line = format!("{} empty", phrases::pad_label(index));
            self.mark_dirty();
            return;
        }
        self.phrases[index].name = phrases::clean_pad_name(&self.pad_name_buf);
        let dir = phrases::phrases_dir_from_env();
        let _ = phrases::save_pad(&dir, index, &self.phrases[index], self.bpm);
        self.pad_name_open = false;
        self.status_line = phrases::pad_title(index, &self.phrases[index]);
        self.mark_dirty();
    }
    pub(in crate::model) fn hit_chords_overlay(&self, px: i32, py: i32) -> Hit {
        if self.layout.chords_overlay_close().contains(px, py) {
            return Hit::ChordsOverlayClose;
        }
        match self.chords_overlay {
            Some(ChordsOverlay::Key) => {
                for pc in 0..12u8 {
                    if self
                        .layout
                        .chords_overlay_cell(pc as usize, 12)
                        .contains(px, py)
                    {
                        return Hit::ChordsKeyPick(pc);
                    }
                }
            }
            Some(ChordsOverlay::Changes) => {
                let n = chords::PROGRESSIONS.len();
                for i in 0..n {
                    if self.layout.chords_overlay_cell(i, n).contains(px, py) {
                        return Hit::ChordsChangesPick(i);
                    }
                }
            }
            None => {}
        }
        Hit::ChordsOverlayClose
    }
    pub(in crate::model) fn chords_press_button(
        &mut self,
        gesture: u32,
        col: usize,
        row: QualityRow,
        outbox: &mut Outbox,
    ) {
        if let Some(slot) = self.chords_held.iter().position(|(g, _, _)| g.is_none()) {
            self.chords_held[slot] = (Some(gesture), col, row);
        }
        // GT911 (and two-finger lifts) often re-down the leftover contact as a
        // new id. During the combo-lift window that is still the same m7/M7,
        // not a new single-button chord.
        if self.chords_combo_grace > 0.0 && self.chords_held_is_subset_of_current() {
            self.chords_combo_grace = CHORDS_COMBO_RELEASE_S;
            return;
        }
        self.chords_sync_from_held(outbox);
    }
    pub(in crate::model) fn chords_release_button(
        &mut self,
        gesture: u32,
        _col: usize,
        _row: QualityRow,
        outbox: &mut Outbox,
    ) {
        for slot in &mut self.chords_held {
            if slot.0 == Some(gesture) {
                *slot = (None, 0, QualityRow::Maj);
            }
        }
        // Staggered lift of a combo (Gm7 = min+7, etc.): don't let whichever
        // finger came up last rewrite the strum-pad chord to Gm or G7.
        if self.chords_current_is_combo() && self.chords_held_is_subset_of_current() {
            if self.chords_combo_grace <= 0.0 {
                self.chords_combo_grace = CHORDS_COMBO_RELEASE_S;
            }
            if !self.chords_hold && !self.chords_contact_held() {
                self.chords_block_off(outbox);
            }
            return;
        }
        if self.chords_hold {
            // Memory: keep last resolved chord sounding until a new one is chosen.
            return;
        }
        self.chords_sync_from_held(outbox);
        if !self.chords_contact_held() {
            self.chords_block_off(outbox);
        }
    }
    pub(in crate::model) fn chords_contact_held(&self) -> bool {
        self.chords_held.iter().any(|(g, _, _)| g.is_some())
            || self.fingers.iter().any(|f| {
                f.active
                    && matches!(
                        f.surface,
                        Surface::ChordsButton { .. } | Surface::ChordsPalette { .. }
                    )
            })
    }
    pub(in crate::model) fn chords_held_list(&self) -> Vec<(usize, QualityRow)> {
        self.chords_held
            .iter()
            .filter_map(|(g, col, row)| g.map(|_| (*col, *row)))
            .collect()
    }
    pub(in crate::model) fn chords_current_is_combo(&self) -> bool {
        self.chords_current.map(chords::is_combo).unwrap_or(false)
    }
    pub(in crate::model) fn chords_held_is_subset_of_current(&self) -> bool {
        let Some(spec) = self.chords_current else {
            return false;
        };
        chords::held_is_subset_of(&self.chords_held_list(), spec)
    }
    pub(in crate::model) fn tick_chords_combo_grace(&mut self, dt: f32, outbox: &mut Outbox) {
        if self.chords_combo_grace <= 0.0 {
            return;
        }
        self.chords_combo_grace = (self.chords_combo_grace - dt).max(0.0);
        if self.chords_combo_grace > 0.0 {
            return;
        }
        // Window closed: leftover button(s) still down → they meant that chord.
        if !self.chords_held_list().is_empty() {
            self.chords_sync_from_held(outbox);
        }
    }
    pub fn chords_held_buttons(&self) -> Vec<(usize, QualityRow)> {
        if self.chords_combo_grace > 0.0 {
            if let Some(spec) = self.chords_current {
                return chords::lit_buttons_for_chord(spec);
            }
        }
        self.chords_held_list()
    }
    pub(in crate::model) fn chords_sync_from_held(&mut self, outbox: &mut Outbox) {
        let held = self.chords_held_list();
        if let Some(spec) = chords::resolve_held(&held) {
            self.chords_select(spec, true, outbox);
        }
    }
    pub(in crate::model) fn chords_fingered_edge(&mut self, channel: u8, note: u8, on: bool, outbox: &mut Outbox) {
        if self.mode != UiMode::Chords || channel == DRUM_CHANNEL {
            return;
        }
        if on {
            if !self.chords_fingered.contains(&note) {
                self.chords_fingered.push(note);
            }
            if let Some(spec) = chords::recognize_fingered(&self.chords_fingered) {
                if self.chords_current != Some(spec) {
                    self.chords_select(spec, false, outbox);
                    self.mark_dirty();
                }
            }
        } else {
            self.chords_fingered.retain(|n| *n != note);
        }
    }
    pub(in crate::model) fn chords_select(&mut self, spec: ChordSpec, play_block: bool, outbox: &mut Outbox) {
        self.chords_combo_grace = 0.0;
        self.chords_current = Some(spec);
        self.status_line = spec.name();
        if play_block {
            self.chords_block_on(spec, outbox);
        }
    }
    pub(in crate::model) fn chords_block_on(&mut self, spec: ChordSpec, outbox: &mut Outbox) {
        self.chords_block_off(outbox);
        let base = chords::block_base_for_octave(self.chords_octave);
        let notes = spec.block_notes_at(base);
        self.chords_block = notes;
        for note in notes.into_iter().flatten() {
            self.chords_note_on(note, 110, outbox);
        }
    }
    pub(in crate::model) fn set_chords_key(&mut self, new_key: u8, outbox: &mut Outbox) {
        let new_key = new_key.min(11);
        let old_key = self.chords_key;
        if new_key == old_key {
            self.chords_overlay = None;
            self.status_line = format!("key {}", chords::KEY_NAMES[new_key as usize]);
            self.mark_dirty();
            return;
        }
        let delta = ((new_key as i16 - old_key as i16).rem_euclid(12)) as u8;
        self.chords_key = new_key;
        self.push_scale_lock(outbox);
        if let Some(spec) = self.chords_current {
            self.chords_current = Some(spec.transpose(delta));
        }
        for slot in &mut self.chords_palette {
            *slot = slot.map(|spec| spec.transpose(delta));
        }
        self.chords_overlay = None;
        self.status_line = format!("key {}", chords::KEY_NAMES[new_key as usize]);
        self.mark_dirty();
        if self.chords_block.iter().any(|n| n.is_some()) {
            if let Some(spec) = self.chords_current {
                self.chords_block_on(spec, outbox);
            }
        }
        if let Some(slot) = self
            .fingers
            .iter()
            .position(|f| f.active && matches!(f.surface, Surface::ChordsStrum))
        {
            let y = self.fingers[slot].y;
            self.chords_strum_note = None;
            self.chords_strum_to(y, outbox);
        }
    }
    pub(in crate::model) fn chords_block_off(&mut self, outbox: &mut Outbox) {
        let notes = self.chords_block;
        self.chords_block = [None; 4];
        for note in notes.into_iter().flatten() {
            self.chords_release_if_free(note, outbox);
        }
    }
    pub(in crate::model) fn nudge_chords_octave(&mut self, delta: i8, outbox: &mut Outbox) {
        let next = (self.chords_octave + delta).clamp(chords::OCTAVE_MIN, chords::OCTAVE_MAX);
        if next == self.chords_octave {
            return;
        }
        self.chords_octave = next;
        self.status_line = format!(
            "chords {}",
            Self::c_note_label(chords::block_base_for_octave(next))
        );
        self.mark_dirty();
        if self.chords_block.iter().any(|n| n.is_some()) {
            if let Some(spec) = self.chords_current {
                self.chords_block_on(spec, outbox);
            }
        }
        if let Some(slot) = self
            .fingers
            .iter()
            .position(|f| f.active && matches!(f.surface, Surface::ChordsStrum))
        {
            let y = self.fingers[slot].y;
            self.chords_strum_note = None;
            self.chords_strum_to(y, outbox);
        }
    }
    pub(in crate::model) fn chords_strum_to(&mut self, y: f32, outbox: &mut Outbox) {
        let Some(spec) = self.chords_current else {
            return;
        };
        let base = chords::strum_base_for_octave(self.chords_octave);
        let strings = spec.strum_strings_at(base);
        let note = chords::string_at(y, strings.as_slice());
        if self.chords_strum_note == Some(note) {
            return;
        }
        if let Some(prev) = self.chords_strum_note.take() {
            self.chords_release_if_free(prev, outbox);
        }
        self.chords_strum_note = Some(note);
        self.chords_note_on(note, 118, outbox);
    }
    pub(in crate::model) fn chords_strum_off(&mut self, outbox: &mut Outbox) {
        if let Some(note) = self.chords_strum_note.take() {
            self.chords_release_if_free(note, outbox);
        }
    }
    pub(in crate::model) fn chords_release_if_free(&mut self, note: u8, outbox: &mut Outbox) {
        if self.chords_block.contains(&Some(note)) || self.chords_strum_note == Some(note) {
            return;
        }
        self.chords_note_off(note, outbox);
    }
    pub(in crate::model) fn chords_palette_tap(&mut self, slot: usize, outbox: &mut Outbox) {
        if slot >= PALETTE_SLOTS {
            return;
        }
        if self.chords_arm {
            self.chords_palette[slot] = self.chords_current;
            self.chords_arm = false;
            self.status_line = match self.chords_current {
                Some(c) => format!("palette {} ← {}", slot + 1, c.name()),
                None => format!("palette {} empty", slot + 1),
            };
            return;
        }
        if let Some(spec) = self.chords_palette[slot] {
            self.chords_select(spec, true, outbox);
        } else if let Some(spec) = self.chords_current {
            self.chords_palette[slot] = Some(spec);
            self.status_line = format!("palette {} ← {}", slot + 1, spec.name());
        }
    }
    pub(in crate::model) fn chords_palette_press(&mut self, slot: usize, outbox: &mut Outbox) {
        if let Some(spec) = self.chords_palette.get(slot).copied().flatten() {
            self.chords_select(spec, true, outbox);
        }
    }
    pub(in crate::model) fn chords_palette_release(&mut self, outbox: &mut Outbox) {
        if self.chords_hold {
            // Latch like the Omnichord memory / grid HOLD path.
            return;
        }
        if !self.chords_contact_held() {
            self.chords_block_off(outbox);
        }
    }
    pub(in crate::model) fn load_changes(&mut self, index: usize) {
        let Some(prog) = chords::PROGRESSIONS.get(index) else {
            return;
        };
        self.chords_palette = chords::progression_in_key(prog, self.chords_key);
        self.chords_current = self.chords_palette.iter().copied().flatten().next();
        self.status_line = format!(
            "{} in {}",
            prog.name,
            chords::KEY_NAMES[self.chords_key as usize]
        );
        self.mark_dirty();
    }
    pub(in crate::model) fn chords_note_on(&mut self, note: u8, vel: u8, outbox: &mut Outbox) {
        if self.chords_out.includes_local() {
            outbox.note_on(0, note, vel);
        }
        if self.chords_out.includes_usb() {
            outbox.midi_emit("note_on", 0, Some(note), Some(vel), None, None);
        }
        self.seq.push_note(true, 0, note, vel);
        self.push_pad_rec(true, 0, note, vel);
    }
    pub(in crate::model) fn chords_note_off(&mut self, note: u8, outbox: &mut Outbox) {
        if self.chords_out.includes_local() {
            outbox.note_off(0, note);
        }
        if self.chords_out.includes_usb() {
            outbox.midi_emit("note_off", 0, Some(note), Some(0), None, None);
        }
        self.seq.push_note(false, 0, note, 0);
        self.push_pad_rec(false, 0, note, 0);
    }
    pub(crate) fn delete_selected_song(&mut self) {
        if self.song_selected >= self.song_files.len() {
            self.status_line = "no song selected".into();
            return;
        }
        let path = self.song_files[self.song_selected].clone();
        if songs::delete_song(&path) {
            self.refresh_song_list();
            self.status_line = "song deleted".into();
        } else {
            self.status_line = "song delete failed".into();
        }
    }
    pub(crate) fn select_song(&mut self, idx: usize, outbox: &mut Outbox) {
        if idx >= self.song_files.len() {
            return;
        }
        self.song_selected = idx;
        let path = self.song_files[idx].clone();
        self.apply_song_file_tempo(&path, outbox);
        if let Some((events, length_ticks, _)) = songs::load_smf_as_clip(&path) {
            self.arm_song_viz(&path, &events, length_ticks);
        }
        self.status_line = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("song")
            .to_string();
        self.mark_dirty();
    }
    pub(in crate::model) fn apply_song_file_tempo(&mut self, path: &std::path::Path, outbox: &mut Outbox) {
        let Some(bpm) = songs::load_smf_bpm(path) else {
            return;
        };
        self.bpm = bpm.clamp(40.0, 240.0);
        self.seq.bpm = self.bpm;
        outbox.tempo(self.bpm);
    }
    pub(crate) fn play_selected_song(&mut self, outbox: &mut Outbox) {
        let Some(path) = self.song_files.get(self.song_selected).cloned() else {
            self.status_line = "no songs in songs/".into();
            return;
        };
        let Some((events, length_ticks, bpm)) = songs::load_smf_as_clip(&path) else {
            self.status_line = "could not parse SMF".into();
            return;
        };
        self.arm_song_viz(&path, &events, length_ticks);
        outbox.tempo(bpm);
        let mode = if self.song_loop { "loop" } else { "oneshot" };
        // Imported SMF has no baked take tone. Follow the live brightness knob
        // (1.0 bypasses the key filter and makes wavetable songs sound scratchy).
        let tone = self.synth_params[1].clamp(0.0, 1.0);
        outbox.clip_load(SONG_CLIP_SLOT, length_ticks, mode, events, tone);
        outbox.clip_gain(SONG_CLIP_SLOT, self.seq_level);
        outbox.clip_gain(SEQ_DRUM_MIX_SLOT, self.seq_drum_level);
        outbox.clip_launch(SONG_CLIP_SLOT, self.clip_quantize.wire());
        self.song_playing = true;
        self.bpm = bpm.clamp(40.0, 240.0);
        self.seq.bpm = self.bpm;
        self.start_song_clock();
        self.status_line = format!(
            "play {}",
            path.file_name().and_then(|n| n.to_str()).unwrap_or("song")
        );
    }
    pub(in crate::model) fn arm_song_viz(
        &mut self,
        path: &std::path::Path,
        events: &[WireClipEvent],
        length_ticks: u32,
    ) {
        self.song_viz_notes = song_viz::pair_notes(events, length_ticks);
        self.song_viz_length = length_ticks.max(1);
        self.song_viz_name = path
            .file_stem()
            .and_then(|n| n.to_str())
            .unwrap_or("song")
            .replace('-', " ")
            .replace('_', " ");
    }
    pub(in crate::model) fn load_selected_song_viz(&mut self) -> bool {
        let Some(path) = self.song_files.get(self.song_selected).cloned() else {
            return false;
        };
        let Some((events, length_ticks, _)) = songs::load_smf_as_clip(&path) else {
            return false;
        };
        self.arm_song_viz(&path, &events, length_ticks);
        true
    }
    pub(crate) fn toggle_song_viz(&mut self) {
        if self.song_viz_open {
            self.close_song_viz();
            return;
        }
        if self.song_viz_notes.is_empty() && !self.load_selected_song_viz() {
            self.status_line = if self.song_files.is_empty() {
                "no songs in songs/".into()
            } else {
                "could not parse SMF".into()
            };
            return;
        }
        self.song_viz_open = true;
        self.status_line = "song visualizer".into();
        self.mark_dirty();
    }
    pub(in crate::model) fn close_song_viz(&mut self) {
        self.song_viz_open = false;
        self.status_line = if self.song_playing {
            "song playing".into()
        } else {
            "SONGS".into()
        };
        self.mark_dirty();
    }
    pub(in crate::model) fn start_song_clock(&mut self) {
        self.song_elapsed_ticks = 0.0;
        self.song_origin = Some(Instant::now() + self.song_launch_delay());
    }
    pub(crate) fn stop_song_clock(&mut self) {
        self.song_playing = false;
        self.song_origin = None;
        self.song_elapsed_ticks = 0.0;
    }
    pub(in crate::model) fn song_launch_delay(&self) -> Duration {
        match self.clip_quantize {
            ClipQuantize::Off => Duration::ZERO,
            q => {
                let sr = self.audio_sample_rate();
                let bpm = self.bpm.max(20.0) as f64;
                let beat = 60.0 / bpm * sr;
                let grid = match q {
                    ClipQuantize::Beat => beat,
                    ClipQuantize::Bar => beat * 4.0,
                    ClipQuantize::Off => return Duration::ZERO,
                };
                if grid <= 1.0 {
                    return Duration::ZERO;
                }
                let pos = self.status.position as f64;
                let next = (pos / grid).ceil() * grid;
                let wait = ((next - pos) / sr).clamp(0.0, 8.0);
                Duration::from_secs_f64(wait)
            }
        }
    }
    pub(in crate::model) fn tick_song_playhead(&mut self, dt: f32) {
        let _ = dt;
        if !self.song_playing {
            return;
        }
        let Some(origin) = self.song_origin else {
            return;
        };
        if Instant::now() < origin {
            self.song_elapsed_ticks = 0.0;
            return;
        }
        let ticks_per_sec = (self.bpm.max(20.0) as f64) / 60.0 * (phrases::PPQ as f64);
        self.song_elapsed_ticks = origin.elapsed().as_secs_f64() * ticks_per_sec;
        let length = self.song_viz_length.max(1) as f64;
        if self.song_loop {
            self.song_elapsed_ticks %= length;
        } else if self.song_elapsed_ticks >= length {
            self.stop_song_clock();
        }
        if self.song_viz_open && !self.screensaver.active {
            let _ = self.screensaver.poke();
        }
    }
    pub fn song_viz_notes(&self) -> &[VizNote] {
        &self.song_viz_notes
    }
    pub fn song_viz_length(&self) -> u32 {
        self.song_viz_length
    }
    pub fn song_viz_name(&self) -> &str {
        &self.song_viz_name
    }
    pub fn song_playhead_tick(&self) -> u32 {
        self.song_elapsed_ticks.max(0.0) as u32
    }
    pub(in crate::model) fn paint_cells(&mut self) {
        let t = self.kaoss_viz_time;
        let mut finger_buf = [(0.0_f32, 0.0_f32); MAX_FINGERS];
        let n = self.copy_kaoss_fingers(&mut finger_buf);
        let fingers = &finger_buf[..n];
        let hold = self.kaoss_hold && self.kaoss_touching;
        let gate_flash = self.kaoss_gate_flash();
        let hue_shift = crate::kaoss_viz::program_hue(kaoss_ui::program(self.kaoss_program).id);
        let rainbow = crate::kaoss_viz::pad_color_is_rainbow(self.kaoss_mono_color);
        let solid = crate::kaoss_viz::pad_color_hs(self.kaoss_mono_color);
        for row in 0..LED_ROWS {
            for col in 0..LED_COLS {
                let excit = self.cell_amp[row][col];
                self.cells[row][col] = if rainbow {
                    crate::kaoss_viz::pad_led_rgb(
                        col, row, t, fingers, excit, hold, gate_flash, hue_shift,
                    )
                } else {
                    let (h, s) = solid.unwrap_or((0.93, 0.88));
                    crate::kaoss_viz::pad_led_mono(col, row, t, excit, hold, gate_flash, h, s)
                };
            }
        }
    }
}

pub(in crate::model) fn downsample_wave(src: &[f32], dst: &mut [f32]) {
    let points = dst.len();
    if points == 0 || src.is_empty() {
        return;
    }
    let bucket = src.len() as f32 / points as f32;
    for i in 0..points {
        let a = ((i as f32) * bucket) as usize;
        let mut b = (((i + 1) as f32) * bucket) as usize;
        if b <= a {
            b = a + 1;
        }
        let b = b.min(src.len());
        let chunk = &src[a..b];
        let v = if (i & 1) == 0 {
            chunk.iter().copied().fold(f32::NEG_INFINITY, f32::max)
        } else {
            chunk.iter().copied().fold(f32::INFINITY, f32::min)
        };
        dst[i] = if v.is_finite() {
            v.clamp(-1.0, 1.0)
        } else {
            0.0
        };
    }
}
