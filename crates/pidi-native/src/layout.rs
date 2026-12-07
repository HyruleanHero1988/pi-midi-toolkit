//! 800×480 hit-testing. Coordinates are pixels unless noted as 0..1 pad space.

use crate::mode::UiMode;

pub const SCREEN_W: i32 = 800;
pub const SCREEN_H: i32 = 480;
/// Bottom strip removed — Tk chrome lives in the top bar (`HUD_H`).
pub const NAV_H: i32 = 0;
/// Nav button row: PiDI brand + HOME/POWER/REC + jam tabs.
pub const NAV_BAR_H: i32 = 52;
/// Live readout strip under the nav row (BPM, gate, slot, …).
pub const STATUS_H: i32 = 24;
/// Total top chrome height (nav + status).
pub const HUD_H: i32 = NAV_BAR_H + STATUS_H;

/// Jam-mode tabs on the right of the top chrome (Tk order + chords + FM).
/// BR is home-grid only — not here — so REC and the jam row stay clear on 800×480.
pub const JAM_MODES: [UiMode; 6] = [
    UiMode::Synth,
    UiMode::Fm,
    UiMode::Seq,
    UiMode::Pads,
    UiMode::Kaoss,
    UiMode::Chords,
];

/// Home grid entries (5-col). LOG / PORTS live under Settings.
/// Shipping order is the default; users can reorder via Home EDIT.
pub const HOME_TILES: [(UiMode, &'static str, u32); 22] = [
    (UiMode::Synth, "SYNTH", 0x458588),
    (UiMode::Fm, "FM", 0x8ec07c),
    (UiMode::Br, "BR", 0x7c6f64),
    (UiMode::Eng, "ENGINES", 0x6d2a8a),
    (UiMode::Space, "3D SPACE", 0x076678),
    (UiMode::Drums, "DRUMS", 0x98971a),
    (UiMode::Seq, "SEQ", 0xb16286),
    (UiMode::Pads, "PADS", 0xd79921),
    (UiMode::Kaoss, "KAOSS", 0xfe8019),
    (UiMode::Chords, "CHORDS", 0xcc241d),
    (UiMode::Arp, "ARP", 0xd65d0e),
    (UiMode::Songs, "SONGS", 0x689d6a),
    (UiMode::Library, "LIBRARY", 0x83a598),
    (UiMode::Presets, "PRESETS", 0x7399a1),
    (UiMode::Fx, "FX", 0xb16286),
    (UiMode::Effects, "EFFECTS", 0x8ec07c),
    (UiMode::Mix, "MIX", 0xfabd2f),
    (UiMode::Env, "ENV", 0xd3869b),
    (UiMode::Map, "MAP", 0x458588),
    (UiMode::Wave, "WAVE", 0x5c6a5e),
    (UiMode::Dj, "DJ", 0xaf3a03),
    (UiMode::Settings, "SETTINGS", 0x665c54),
];

/// Default home-tile order (shipping layout).
pub fn default_home_tile_order() -> Vec<UiMode> {
    HOME_TILES.iter().map(|(mode, _, _)| *mode).collect()
}

/// Title + color for a home-tile mode, if it is on the launcher.
pub fn home_tile_meta(mode: UiMode) -> Option<(&'static str, u32)> {
    HOME_TILES
        .iter()
        .find(|(m, _, _)| *m == mode)
        .map(|(_, title, color)| (*title, *color))
}

/// Session/wire name for a home tile (`"synth"`, `"settings"`, …).
/// Derived from the tile title so new `HOME_TILES` entries work automatically.
pub fn home_tile_wire(mode: UiMode) -> Option<String> {
    home_tile_meta(mode).map(|(title, _)| title.to_ascii_lowercase())
}

/// Parse a saved home-tile name back to a mode.
pub fn parse_home_tile(raw: &str) -> Option<UiMode> {
    let key = raw.trim().to_ascii_lowercase();
    if key.is_empty() {
        return None;
    }
    HOME_TILES
        .iter()
        .find(|(_, title, _)| title.eq_ignore_ascii_case(&key))
        .map(|(mode, _, _)| *mode)
        .or_else(|| {
            // Short chrome labels from UiMode::label.
            match key.as_str() {
                "syn" => Some(UiMode::Synth),
                "kit" => Some(UiMode::Drums),
                "pad" => Some(UiMode::Pads),
                "kao" => Some(UiMode::Kaoss),
                "chd" => Some(UiMode::Chords),
                "sng" => Some(UiMode::Songs),
                "lib" | "library" => Some(UiMode::Library),
                "pre" => Some(UiMode::Presets),
                "efx" | "effects" => Some(UiMode::Effects),
                "wav" | "viz" => Some(UiMode::Wave),
                "set" => Some(UiMode::Settings),
                "envelope" | "adsr" => Some(UiMode::Env),
                _ => None,
            }
        })
}

/// Keep saved order for known tiles; append any new shipping tiles at the end;
/// drop unknowns so removed modes disappear.
pub fn merge_home_tile_order(saved: &[UiMode]) -> Vec<UiMode> {
    let defaults = default_home_tile_order();
    let mut out = Vec::with_capacity(defaults.len());
    for mode in saved {
        if defaults.contains(mode) && !out.contains(mode) {
            out.push(*mode);
        }
    }
    for mode in defaults {
        if !out.contains(&mode) {
            out.push(mode);
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hit {
    Nav(UiMode),
    Kaoss {
        x: f32,
        y: f32,
    },
    Drum {
        index: usize,
        note: u8,
    },
    Division(usize),
    PhrasePad(usize),
    StopAllClips,
    PadsPlayView,
    PadsEditView,
    PadsClearArm,
    PadsTrig,
    PadsModeArm,
    PadsRec,
    PadsVolUp,
    PadsVolDown,
    PadsVoice,
    PadsName,
    PadsNameOk,
    PadsNameCancel,
    PadsNameKey(u8),
    PadsChannel,
    PadsSynth,
    PadsOut,
    ClipQuantize,
    HomeTile(UiMode),
    /// Toggle home-tile layout editor (EDIT / DONE).
    HomeEdit,
    /// Grab a home tile in editor mode to drag-reorder.
    HomeTileReorder(usize),
    Power,
    PowerShutdown,
    PowerReboot,
    PowerScreenOff,
    PowerBlankCycle,
    NavBack,
    SynthSlider(usize),
    SynthKey {
        note: u8,
    },
    SynthWaveA,
    SynthWaveB,
    SynthSwap,
    SynthVib,
    SynthVibAlways,
    SynthVibDepthUp,
    SynthVibDepthDown,
    SynthVibRateUp,
    SynthVibRateDown,
    SynthPickDone,
    SynthSaveAs,
    SynthOctUp,
    SynthOctDown,
    /// Tap the synth or FM scope square: live master mix, or the calculated wave.
    ScopeMode,
    FmRecipe(usize),
    FmOp(usize),
    FmSlider(usize),
    BrSlider(usize),
    EngPrev,
    EngNext,
    EngSlider(usize),
    BrPage(usize),
    BrPreset(usize),
    SpaceSlider(usize),
    SpacePad,
    FmClear,
    FmUndo,
    FmSave,
    /// Toggle mono (legato glide) on the FM voice.
    FmMono,
    FmUser,
    /// Open the patch list.
    FmPatches,
    FmPatchDone,
    /// Delete the selected saved FM patch (user slots only).
    FmPatchDelete,
    /// Empty area of the FM operator graph (tap a drawn wire to erase it).
    FmGraphBg,
    FmNameOk,
    FmNameCancel,
    FmNameKey(u8),
    ScrollArea(crate::scroll::ScrollKind),
    DrumMacro(usize),
    KitAllDrums,
    KitWave,
    KitNoteRepeat,
    KitRepeatLock,
    KitPlay,
    KitSlider(usize),
    MapThruOn,
    MapThruOff,
    MapRefresh,
    MapIn,
    MapOut,
    MapTest,
    MapInRow(usize),
    MapOutRow(usize),
    /// Input or output channel cell (0–15) on the MAP utility.
    MapChannel(u8),
    MapChannelDone,
    MapChannelClear,
    KaossProg,
    /// Instant PROG favorite slot (0..KAOSS_FAV_SLOTS-1).
    KaossFav(u8),
    KaossScale,
    KaossKey,
    KaossOct,
    KaossOctUp,
    KaossOctDown,
    KaossHold,
    KaossFxHold,
    /// Cycle KAOSS↔Punch link (OFF → RPT → … → CRUSH). Pad stays the instrument;
    /// Punch stays the rack — right strip sculpts the linked slot.
    KaossPunchLink,
    KaossGate,
    KaossFull,
    KaossBpmUp,
    KaossBpmDown,
    KaossBpmUp5,
    KaossBpmDown5,
    KaossBpmUp10,
    KaossBpmDown10,
    /// Footer tempo control. Opens the exclusive BPM sheet.
    KaossBpm,
    /// Current tempo on the BPM sheet. Opens the numpad.
    KaossBpmValue,
    KaossBpmDone,
    KaossBpmDigit(u8),
    KaossBpmBackspace,
    KaossBpmOk,
    KaossBpmCancel,
    KaossShowAll,
    KaossChannel,
    KaossSettings,
    KaossWipeFx,
    /// KAOSS SET pad-FX destination: 0 = voice, 1 = drums, 2 = both.
    KaossFxDest(u8),
    KaossViz,
    KaossOut,
    KaossAxes,
    KaossGridLines,
    KaossVizCells,
    KaossVizGlow,
    KaossColor,
    KaossColorPick(usize),
    KaossColorDone,
    KaossOutPick(usize),
    KaossChannelPick(u8),
    KaossGridWidthUp,
    KaossGridWidthDown,
    KaossPicker(usize),
    KaossPickerClose,
    /// PROG picker filter chip (NOTE / FX / MIDI / ALL).
    KaossProgFilter(crate::kaoss_ui::KaossProgramFilter),
    SeqRec,
    SeqPlay,
    SeqKeep,
    SeqDrop,
    SeqUndo,
    SeqLenDouble,
    SeqLenHalve,
    SeqExtend,
    SeqCue,
    SeqStop,
    SeqClear,
    SeqBpmUp,
    SeqBpmDown,
    SeqToPad,
    SeqAllOff,
    SeqBackboneGridMode,
    SeqBackboneGrid {
        step: usize,
        model: usize,
    },
    /// SEQ REC capture filter segment: 0 = DRUMS, 1 = VOICE, 2 = BOTH.
    SeqRecSource(u8),
    PresetSlot(usize),
    PresetLoad,
    PresetSave,
    PresetDelete,
    PresetFactory,
    SongRow(usize),
    SongPlay,
    SongStop,
    SongViz,
    SongVizClose,
    SongLoop,
    SongDelete,
    SongBpmUp,
    SongBpmDown,
    SongSaveSeq,
    SongOut,
    LibraryRow(usize),
    LibraryBtn(usize),
    /// LIBRARY page strip under the list (`[<]`).
    LibraryPagePrev,
    /// LIBRARY page strip under the list (`[>]`).
    LibraryPageNext,
    /// DJ: open the track picker for deck 0 (A) / 1 (B); double-tap restarts.
    DjLoad(u8),
    /// DJ: drag on a deck's waveform to seek.
    DjScrub(u8),
    /// DJ: cycle the next loop's length.
    DjLoopChip(u8),
    DjSlider(usize),
    /// DJ 2×4 grid, same cell order as the MPK Bank A pads.
    DjPad(usize),
    DjPickerRow(usize),
    DjPickerUp,
    DjPickerDown,
    DjPickerCancel,
    SettingsPanic,
    SettingsAllOff,
    SettingsAudio,
    SettingsAudioIn,
    FxTarget,
    FxVoiceScope,
    FxSlider(usize),
    /// EFFECTS page: open fine-tune sheet for insert effect `0..5`.
    EffectEdit(usize),
    /// EFFECTS edit sheet: close / DONE.
    EffectEditClose,
    /// EFFECTS edit sheet: secondary param slider index.
    EffectDetailSlider(usize),
    PunchPad(usize),
    PunchClear,
    PunchLock,
    PunchPads,
    PunchSource,
    PunchSet,
    PunchPrio,
    PunchRptMode,
    PunchGrid,
    /// FX SET: pad aftertouch drives punch pad amount.
    PunchAftertouch,
    /// FX SET: mix pre-FX (dry) audio alongside the wet punch chain.
    PunchDry,
    MixBus(usize),
    MixPad(usize),
    /// ADSR fader on the ENV page (0=A, 1=D, 2=S, 3=R).
    EnvSlider(usize),
    SettingsWifi,
    SettingsWifiUsb,
    SettingsUpdate,
    SettingsFont,
    SettingsLog,
    SettingsMap,
    SettingsProbe,
    SettingsPowerWarn,
    SettingsFullVel,
    SettingsScale,
    SettingsKaossYBend,
    SettingsKaossYVel,
    /// Cell inside a Settings option sheet (scale / Y bend / Y vel).
    SettingsPickerPick(usize),
    SettingsPickerDone,
    SettingsMidi,
    MidiClose,
    MidiSource(usize),
    MidiDest(usize),
    MidiRange(usize),
    UpdateClose,
    UpdateCheck,
    UpdateApply,
    WifiClose,
    WifiScan,
    WifiRejoin,
    WifiScrollUp,
    WifiScrollDown,
    WifiRow(usize),
    WifiKbCancel,
    WifiKbShow,
    WifiKbKey {
        row: usize,
        col: usize,
    },
    LogClear,
    LogAllOff,
    ChordsButton {
        col: usize,
        row: usize,
    },
    ChordsStrum {
        y: f32,
    },
    ChordsPalette {
        slot: usize,
    },
    ChordsOut,
    ChordsHold,
    ChordsKey,
    ChordsChanges,
    ChordsArm,
    ChordsOctDown,
    ChordsOctUp,
    ChordsKeyPick(u8),
    ChordsChangesPick(usize),
    ChordsOverlayClose,
    ArpOrder(usize),
    ArpLatch,
    /// Leave-with-latch: keys/chords keep feeding the arp (vs play-over).
    ArpFeedOutside,
    ArpDivision,
    ArpOctDown,
    ArpOctUp,
    ArpGate,
    ArpOut,
    ArpStep(usize),
    ArpIntervalUp,
    ArpIntervalDown,
    ArpAdd,
    ArpDel,
    ArpKeyOctDown,
    ArpKeyOctUp,
    WaveVizSetup,
    WaveVizDone,
    WaveVizHistory,
    WaveVizBypass,
    WaveVizOrient(usize),
    /// `signal` 0..2 is left/right/sub. `3` is the sub cutoff slider.
    /// `param` 0 offset, 1 thickness, 2 amplitude, 3 red, 4 green, 5 blue.
    WaveVizSlider {
        signal: usize,
        param: u8,
    },
    None,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn contains(self, px: i32, py: i32) -> bool {
        px >= self.x && py >= self.y && px < self.x + self.w && py < self.y + self.h
    }

    /// Axis-aligned intersection, or `None` if the rects do not overlap.
    pub fn intersection(self, other: Rect) -> Option<Rect> {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = (self.x + self.w).min(other.x + other.w);
        let y1 = (self.y + self.h).min(other.y + other.h);
        if x1 > x0 && y1 > y0 {
            Some(Rect {
                x: x0,
                y: y0,
                w: x1 - x0,
                h: y1 - y0,
            })
        } else {
            None
        }
    }

    pub fn intersects(self, other: Rect) -> bool {
        self.intersection(other).is_some()
    }

    pub fn pad_xy(self, px: i32, py: i32) -> (f32, f32) {
        let x = (px - self.x) as f32 / self.w.max(1) as f32;
        let y = 1.0 - (py - self.y) as f32 / self.h.max(1) as f32;
        (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Layout {
    pub hud: Rect,
    pub content: Rect,
    pub nav: Rect,
    pub status_bar: Rect,
    pub kaoss: Rect,
    pub drums: Rect,
    pub divisions: Rect,
    pub phrase_grid: Rect,
    pub stop_all: Rect,
    pub pads_out: Rect,
    pub pads_play: Rect,
    pub pads_edit: Rect,
    pub pads_clear: Rect,
    pub pads_trig: Rect,
    pub pads_mode: Rect,
    pub pads_rec: Rect,
    pub pads_vol_down: Rect,
    pub pads_vol_up: Rect,
    pub pads_voice: Rect,
    pub pads_name: Rect,
    pub pads_channel: Rect,
    pub pads_synth: Rect,
    pub pads_qnt: Rect,
    pub synth_sliders: Rect,
    pub synth_keys: Rect,
    pub synth_scope: Rect,
    pub kit_scope: Rect,
    pub kit_grid: Rect,
    pub kit_macros: Rect,
    pub kit_divisions: Rect,
    pub kit_all: Rect,
    pub kit_wave: Rect,
    pub kit_note_repeat: Rect,
    pub kit_repeat_lock: Rect,
    pub synth_wave_a: Rect,
    pub synth_wave_b: Rect,
    pub synth_swap: Rect,
    pub synth_vib: Rect,
    pub synth_pick_done: Rect,
    pub synth_pick_prev: Rect,
    pub synth_pick_next: Rect,
    pub synth_pick_grid: Rect,
    pub synth_save_as: Rect,
    pub synth_oct_down: Rect,
    pub synth_oct_up: Rect,
    pub synth_pick_save_as: Rect,
    pub map_thru_on: Rect,
    pub map_thru_off: Rect,
    pub map_refresh: Rect,
    pub map_in: Rect,
    pub map_out: Rect,
    pub map_test: Rect,
    pub kaoss_prog: Rect,
    /// Strip of instant PROG favorite slots between pad and footer.
    pub kaoss_favs: Rect,
    pub kaoss_scale: Rect,
    pub kaoss_key: Rect,
    pub kaoss_oct: Rect,
    pub kaoss_oct_down: Rect,
    pub kaoss_oct_up: Rect,
    pub kaoss_hold: Rect,
    pub kaoss_fx_hold: Rect,
    /// Footer: link a Punch rack slot for the pad's right-edge strip.
    pub kaoss_punch_link: Rect,
    pub kaoss_gate: Rect,
    pub kaoss_full: Rect,
    /// Single footer control that opens the tempo sheet.
    pub kaoss_bpm: Rect,
    pub kaoss_show_all: Rect,
    pub kaoss_channel: Rect,
    pub kaoss_wipe_fx: Rect,
    pub kaoss_viz: Rect,
    pub kaoss_out: Rect,
    pub kaoss_settings_btn: Rect,
    pub settings_log: Rect,
    pub settings_map: Rect,
    pub settings_probe: Rect,
    pub settings_power_warn: Rect,
    pub settings_full_vel: Rect,
    pub settings_scale: Rect,
    pub settings_kaoss_y_bend: Rect,
    pub settings_kaoss_y_vel: Rect,
    pub settings_midi: Rect,
    pub seq_rec: Rect,
    pub seq_play: Rect,
    pub seq_keep: Rect,
    pub seq_drop: Rect,
    pub seq_undo: Rect,
    pub seq_len_double: Rect,
    pub seq_len_halve: Rect,
    pub seq_extend: Rect,
    pub seq_cue: Rect,
    pub seq_stop: Rect,
    pub seq_clear: Rect,
    pub seq_to_pad: Rect,
    pub seq_all_off: Rect,
    pub seq_bpm_up: Rect,
    pub seq_bpm_down: Rect,
    pub seq_drums: Rect,
    pub seq_qnt: Rect,
    pub seq_grid_mode: Rect,
    /// Three-segment DRUMS | VOICE | BOTH capture filter (full bar).
    pub seq_rec_source: Rect,
    pub preset_grid: Rect,
    pub preset_load: Rect,
    pub preset_save: Rect,
    pub preset_delete: Rect,
    pub preset_factory: Rect,
    pub song_list: Rect,
    pub song_play: Rect,
    pub song_stop: Rect,
    pub song_viz: Rect,
    pub song_loop: Rect,
    pub song_delete: Rect,
    pub song_bpm_up: Rect,
    pub song_bpm_down: Rect,
    pub song_save_seq: Rect,
    pub song_out: Rect,
    pub settings_panic: Rect,
    pub settings_all_off: Rect,
    pub settings_audio: Rect,
    pub settings_audio_in: Rect,
    pub settings_fx_target: Rect,
    pub settings_fx_voice_scope: Rect,
    pub settings_fx: Rect,
    pub settings_wifi: Rect,
    pub settings_wifi_usb: Rect,
    pub settings_font: Rect,
    pub settings_update: Rect,
    pub log_clear: Rect,
    pub log_all_off: Rect,
    pub chords_toolbar: Rect,
    /// Root-name strip (F C G …) between the toolbar and the MAJ/min/7 grid.
    pub chords_root_strip: Rect,
    pub chords_grid: Rect,
    pub chords_strum: Rect,
    pub chords_palette: Rect,
    pub power_blank_cycle: Rect,
    pub power_shutdown: Rect,
    pub power_reboot: Rect,
    pub power_screen_off: Rect,
    pub update_close: Rect,
    pub update_check: Rect,
    pub update_apply: Rect,
    /// When false, SYNTH/FM sliders and scopes grow into the piano strip.
    pub show_on_screen_keys: bool,
    /// Phrase / kit MIDI notes for screen cells 0..15 (controller profile).
    pub pad_notes: [u8; 16],
}

impl Default for Layout {
    fn default() -> Self {
        Self::new()
    }
}

impl Layout {
    fn power_menu_rects(content: Rect) -> (Rect, Rect, Rect, Rect) {
        let pad = 10;
        let header_h = 52;
        let footer_h = 68;
        let body_top = content.y + header_h;
        let body_h = content.h - header_h - footer_h;
        let blank_cycle = Rect {
            x: content.x + content.w - 200,
            y: content.y + 8,
            w: 190,
            h: 44,
        };
        let shutdown = Rect {
            x: content.x + pad,
            y: body_top + pad,
            w: content.w - pad * 2,
            h: body_h / 2 - pad - 3,
        };
        let reboot = Rect {
            x: content.x + pad,
            y: body_top + body_h / 2 + 3,
            w: content.w - pad * 2,
            h: body_h / 2 - pad - 3,
        };
        let screen_off = Rect {
            x: content.x + pad,
            y: content.y + content.h - footer_h + 8,
            w: content.w - pad * 2,
            h: footer_h - 16,
        };
        (blank_cycle, shutdown, reboot, screen_off)
    }

    fn update_panel_rects(content: Rect) -> (Rect, Rect, Rect) {
        let pad = 12;
        let btn_h = 72;
        let close = Rect {
            x: content.x + content.w - 160 - pad,
            y: content.y + 10,
            w: 160,
            h: 48,
        };
        let check = Rect {
            x: content.x + pad,
            y: content.y + content.h - btn_h - pad,
            w: (content.w - pad * 3) / 2,
            h: btn_h,
        };
        let apply = Rect {
            x: check.x + check.w + pad,
            y: check.y,
            w: check.w,
            h: btn_h,
        };
        (close, check, apply)
    }

    pub fn new() -> Self {
        let content_h = SCREEN_H - HUD_H - NAV_H;
        let content = Rect {
            x: 0,
            y: HUD_H,
            w: SCREEN_W,
            h: content_h,
        };
        let (power_blank_cycle, power_shutdown, power_reboot, power_screen_off) =
            Self::power_menu_rects(content);
        let (update_close, update_check, update_apply) = Self::update_panel_rects(content);
        Self {
            hud: Rect {
                x: 0,
                y: 0,
                w: SCREEN_W,
                h: HUD_H,
            },
            content,
            // Top chrome (Tk): brand / home / power / jam tabs.
            nav: Rect {
                x: 0,
                y: 0,
                w: SCREEN_W,
                h: NAV_BAR_H,
            },
            status_bar: Rect {
                x: 0,
                y: NAV_BAR_H,
                w: SCREEN_W,
                h: STATUS_H,
            },
            // Full-width Kaoss pad like Tk (drums live on SEQ / kit, not here).
            // Leave headroom above footer chrome so axis labels (drawn after
            // button fills) never sit on PROG/KEY/GATE controls. Default play
            // pad grows to the Scale/Key row; fav strip only appears while the
            // program picker is open (`apply_kaoss_prog_favs`).
            kaoss: Rect {
                x: 8,
                y: HUD_H + 8,
                w: SCREEN_W - 16,
                h: content_h - 120,
            },
            drums: Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            },
            divisions: Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            },
            // Two-row footer. HOLD NOTE / HOLD FX need scale-2 text
            // (9 and 7 glyphs × 12px) so those buttons are wider than PROG/KEY.
            kaoss_prog: Rect {
                x: 8,
                y: HUD_H + content_h - 100,
                w: 124,
                h: 44,
            },
            kaoss_favs: Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            },
            kaoss_scale: Rect {
                x: 136,
                y: HUD_H + content_h - 100,
                w: 160,
                h: 44,
            },
            kaoss_key: Rect {
                x: 300,
                y: HUD_H + content_h - 100,
                w: 92,
                h: 44,
            },
            kaoss_oct_down: Rect {
                x: 396,
                y: HUD_H + content_h - 100,
                w: 44,
                h: 44,
            },
            kaoss_oct: Rect {
                x: 442,
                y: HUD_H + content_h - 100,
                w: 68,
                h: 44,
            },
            kaoss_oct_up: Rect {
                x: 512,
                y: HUD_H + content_h - 100,
                w: 44,
                h: 44,
            },
            kaoss_hold: Rect {
                x: 560,
                y: HUD_H + content_h - 100,
                w: 124,
                h: 44,
            },
            kaoss_fx_hold: Rect {
                x: 688,
                y: HUD_H + content_h - 100,
                w: 104,
                h: 44,
            },
            // Bottom row: GATE · BPM · FULL · SET · PUNCH-link (rack, not PROG).
            kaoss_gate: Rect {
                x: 8,
                y: HUD_H + content_h - 52,
                w: 148,
                h: 44,
            },
            kaoss_bpm: Rect {
                x: 164,
                y: HUD_H + content_h - 52,
                w: 140,
                h: 44,
            },
            kaoss_show_all: Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            },
            kaoss_viz: Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            },
            kaoss_wipe_fx: Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            },
            kaoss_channel: Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            },
            kaoss_out: Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            },
            kaoss_full: Rect {
                x: 312,
                y: HUD_H + content_h - 52,
                w: 148,
                h: 44,
            },
            kaoss_settings_btn: Rect {
                x: 468,
                y: HUD_H + content_h - 52,
                w: 180,
                h: 44,
            },
            kaoss_punch_link: Rect {
                x: 656,
                y: HUD_H + content_h - 52,
                w: 136,
                h: 44,
            },
            phrase_grid: Rect {
                x: 16,
                y: HUD_H + 56,
                w: 640,
                h: content_h - 120,
            },
            stop_all: Rect {
                x: 668,
                y: HUD_H + content_h - 56,
                w: 116,
                h: 48,
            },
            pads_out: Rect {
                x: 540,
                y: HUD_H + content_h - 56,
                w: 120,
                h: 48,
            },
            pads_clear: Rect {
                x: 16,
                y: HUD_H + content_h - 56,
                w: 72,
                h: 48,
            },
            pads_trig: Rect {
                x: 92,
                y: HUD_H + content_h - 56,
                w: 72,
                h: 48,
            },
            pads_mode: Rect {
                x: 168,
                y: HUD_H + content_h - 56,
                w: 64,
                h: 48,
            },
            pads_rec: Rect {
                x: 236,
                y: HUD_H + content_h - 56,
                w: 64,
                h: 48,
            },
            pads_voice: Rect {
                x: 304,
                y: HUD_H + content_h - 56,
                w: 72,
                h: 48,
            },
            pads_name: Rect {
                x: 0,
                y: HUD_H + content_h - 56,
                w: 0,
                h: 48,
            },
            pads_channel: Rect {
                x: 380,
                y: HUD_H + content_h - 56,
                w: 64,
                h: 48,
            },
            pads_synth: Rect {
                x: 448,
                y: HUD_H + content_h - 56,
                w: 64,
                h: 48,
            },
            pads_vol_down: Rect {
                x: 392,
                y: HUD_H + 8,
                w: 56,
                h: 40,
            },
            pads_vol_up: Rect {
                x: 452,
                y: HUD_H + 8,
                w: 56,
                h: 40,
            },
            pads_play: Rect {
                x: 520,
                y: HUD_H + 8,
                w: 120,
                h: 40,
            },
            pads_edit: Rect {
                x: 648,
                y: HUD_H + 8,
                w: 136,
                h: 40,
            },
            pads_qnt: Rect {
                x: 16,
                y: HUD_H + 8,
                w: 112,
                h: 40,
            },
            synth_sliders: Rect {
                x: 24,
                y: HUD_H + 72,
                w: 536,
                h: 240,
            },
            synth_scope: Rect {
                x: 568,
                y: HUD_H + 72,
                w: 208,
                h: 240,
            },
            kit_scope: Rect {
                x: 24,
                y: HUD_H + 36,
                w: 752,
                h: 128,
            },
            kit_grid: Rect {
                x: 24,
                y: HUD_H + 36,
                w: 752,
                h: content_h - 92,
            },
            kit_macros: Rect {
                x: 24,
                y: HUD_H + 172,
                w: 752,
                h: content_h - 240,
            },
            kit_divisions: Rect {
                x: 24,
                y: HUD_H + 56,
                w: 752,
                h: 250,
            },
            kit_note_repeat: Rect {
                x: 24,
                y: HUD_H + content_h - 48,
                w: 240,
                h: 44,
            },
            kit_repeat_lock: Rect {
                x: 272,
                y: HUD_H + content_h - 48,
                w: 72,
                h: 44,
            },
            kit_wave: Rect {
                x: 352,
                y: HUD_H + content_h - 48,
                w: 196,
                h: 44,
            },
            kit_all: Rect {
                x: 556,
                y: HUD_H + content_h - 48,
                w: 220,
                h: 44,
            },
            synth_keys: Rect {
                x: 24,
                y: HUD_H + 316,
                w: 752,
                h: content_h - 324,
            },
            synth_wave_a: Rect {
                x: 16,
                y: HUD_H + 12,
                w: 180,
                h: 48,
            },
            synth_wave_b: Rect {
                x: 204,
                y: HUD_H + 12,
                w: 180,
                h: 48,
            },
            synth_swap: Rect {
                x: 392,
                y: HUD_H + 12,
                w: 72,
                h: 48,
            },
            synth_vib: Rect {
                x: 472,
                y: HUD_H + 12,
                w: 100,
                h: 48,
            },
            synth_save_as: Rect {
                x: 580,
                y: HUD_H + 12,
                w: 92,
                h: 48,
            },
            synth_oct_down: Rect {
                x: 680,
                y: HUD_H + 12,
                w: 52,
                h: 48,
            },
            synth_oct_up: Rect {
                x: 736,
                y: HUD_H + 12,
                w: 52,
                h: 48,
            },
            synth_pick_grid: Rect {
                x: 16,
                y: HUD_H + 56,
                w: 768,
                h: content_h - 120,
            },
            synth_pick_prev: Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            },
            synth_pick_next: Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            },
            synth_pick_save_as: Rect {
                x: 16,
                y: HUD_H + content_h - 56,
                w: 200,
                h: 48,
            },
            synth_pick_done: Rect {
                x: 228,
                y: HUD_H + content_h - 56,
                w: 556,
                h: 48,
            },
            map_in: Rect {
                x: 16,
                y: HUD_H + 72,
                w: 384,
                h: 56,
            },
            map_out: Rect {
                x: 408,
                y: HUD_H + 72,
                w: 376,
                h: 56,
            },
            map_test: Rect {
                x: 536,
                y: HUD_H + 136,
                w: 248,
                h: 44,
            },
            map_thru_on: Rect {
                x: 16,
                y: SCREEN_H - 68,
                w: 248,
                h: 56,
            },
            map_thru_off: Rect {
                x: 276,
                y: SCREEN_H - 68,
                w: 248,
                h: 56,
            },
            map_refresh: Rect {
                x: 536,
                y: SCREEN_H - 68,
                w: 248,
                h: 56,
            },
            // Sequencer only — drums live on the dedicated DRUM KIT page.
            seq_rec: Rect {
                x: 12,
                y: HUD_H + 56,
                w: 384,
                h: 78,
            },
            seq_play: Rect {
                x: 404,
                y: HUD_H + 56,
                w: 384,
                h: 78,
            },
            seq_keep: Rect {
                x: 12,
                y: HUD_H + 142,
                w: 252,
                h: 52,
            },
            seq_drop: Rect {
                x: 274,
                y: HUD_H + 142,
                w: 252,
                h: 52,
            },
            seq_undo: Rect {
                x: 536,
                y: HUD_H + 142,
                w: 252,
                h: 52,
            },
            seq_len_double: Rect {
                x: 12,
                y: HUD_H + 202,
                w: 168,
                h: 44,
            },
            seq_len_halve: Rect {
                x: 188,
                y: HUD_H + 202,
                w: 168,
                h: 44,
            },
            seq_extend: Rect {
                x: 364,
                y: HUD_H + 202,
                w: 220,
                h: 44,
            },
            seq_cue: Rect {
                x: 592,
                y: HUD_H + 202,
                w: 196,
                h: 44,
            },
            seq_stop: Rect {
                x: 12,
                y: HUD_H + 254,
                w: 120,
                h: 44,
            },
            seq_clear: Rect {
                x: 140,
                y: HUD_H + 254,
                w: 100,
                h: 44,
            },
            seq_to_pad: Rect {
                x: 248,
                y: HUD_H + 254,
                w: 120,
                h: 44,
            },
            seq_all_off: Rect {
                x: 376,
                y: HUD_H + 254,
                w: 120,
                h: 44,
            },
            seq_bpm_down: Rect {
                x: 504,
                y: HUD_H + 254,
                w: 136,
                h: 44,
            },
            seq_bpm_up: Rect {
                x: 648,
                y: HUD_H + 254,
                w: 140,
                h: 44,
            },
            seq_drums: Rect {
                x: 12,
                y: HUD_H + 198,
                w: SCREEN_W - 24,
                h: SCREEN_H - (HUD_H + 198) - 20,
            },
            seq_qnt: Rect {
                x: 12,
                y: HUD_H + 306,
                w: 160,
                h: 44,
            },
            seq_grid_mode: Rect {
                x: 180,
                y: HUD_H + 306,
                w: 120,
                h: 44,
            },
            seq_rec_source: Rect {
                x: 308,
                y: HUD_H + 306,
                w: 480,
                h: 44,
            },
            preset_grid: Rect {
                x: 24,
                y: HUD_H + 24,
                w: 752,
                h: 280,
            },
            preset_save: Rect {
                x: 24,
                y: HUD_H + 320,
                w: 160,
                h: 64,
            },
            preset_load: Rect {
                x: 196,
                y: HUD_H + 320,
                w: 160,
                h: 64,
            },
            preset_delete: Rect {
                x: 368,
                y: HUD_H + 320,
                w: 160,
                h: 64,
            },
            preset_factory: Rect {
                x: 540,
                y: HUD_H + 320,
                w: 236,
                h: 64,
            },
            song_list: Rect {
                x: 24,
                y: HUD_H + 8,
                w: 520,
                h: content_h - 16,
            },
            song_play: Rect {
                x: 560,
                y: HUD_H + 8,
                w: 216,
                h: 54,
            },
            song_stop: Rect {
                x: 560,
                y: HUD_H + 70,
                w: 216,
                h: 54,
            },
            song_loop: Rect {
                x: 560,
                y: HUD_H + 132,
                w: 100,
                h: 46,
            },
            song_delete: Rect {
                x: 668,
                y: HUD_H + 132,
                w: 108,
                h: 46,
            },
            song_bpm_down: Rect {
                x: 560,
                y: HUD_H + 186,
                w: 100,
                h: 46,
            },
            song_bpm_up: Rect {
                x: 668,
                y: HUD_H + 186,
                w: 108,
                h: 46,
            },
            song_viz: Rect {
                x: 560,
                y: HUD_H + 240,
                w: 216,
                h: 58,
            },
            song_save_seq: Rect {
                x: 560,
                y: HUD_H + 306,
                w: 216,
                h: 42,
            },
            song_out: Rect {
                x: 560,
                y: HUD_H + 356,
                w: 216,
                h: 42,
            },
            settings_panic: Rect {
                x: 24,
                y: HUD_H + 24,
                w: 240,
                h: 72,
            },
            settings_all_off: Rect {
                x: 280,
                y: HUD_H + 24,
                w: 240,
                h: 72,
            },
            settings_audio: Rect {
                x: 536,
                y: HUD_H + 24,
                w: 116,
                h: 72,
            },
            settings_audio_in: Rect {
                x: 660,
                y: HUD_H + 24,
                w: 116,
                h: 72,
            },
            settings_midi: Rect {
                x: 24,
                y: HUD_H + 116,
                w: 116,
                h: 80,
            },
            settings_kaoss_y_bend: Rect {
                x: 148,
                y: HUD_H + 116,
                w: 118,
                h: 80,
            },
            settings_kaoss_y_vel: Rect {
                x: 274,
                y: HUD_H + 116,
                w: 118,
                h: 80,
            },
            settings_full_vel: Rect {
                x: 408,
                y: HUD_H + 116,
                w: 180,
                h: 80,
            },
            settings_scale: Rect {
                x: 596,
                y: HUD_H + 116,
                w: 180,
                h: 80,
            },
            // EFFECTS mode owns these rects (insert rack).
            // Full content width; FX (punch) uses the punch_* helpers separately.
            settings_fx_target: Rect {
                x: 16,
                y: HUD_H + 10,
                w: 130,
                h: 44,
            },
            settings_fx_voice_scope: Rect {
                x: 154,
                y: HUD_H + 10,
                w: 130,
                h: 44,
            },
            settings_fx: Rect {
                x: 16,
                y: HUD_H + 60,
                w: SCREEN_W - 32,
                h: 340,
            },
            settings_wifi: Rect {
                x: 280,
                y: HUD_H + 220,
                w: 116,
                h: 72,
            },
            settings_wifi_usb: Rect {
                x: 404,
                y: HUD_H + 220,
                w: 116,
                h: 72,
            },
            settings_font: Rect {
                x: 536,
                y: HUD_H + 220,
                w: 240,
                h: 72,
            },
            settings_update: Rect {
                x: 536,
                y: HUD_H + 308,
                w: 240,
                h: 72,
            },
            settings_log: Rect {
                x: 24,
                y: HUD_H + 220,
                w: 240,
                h: 72,
            },
            settings_map: Rect {
                x: 24,
                y: HUD_H + 308,
                w: 240,
                h: 72,
            },
            settings_probe: Rect {
                x: 280,
                y: HUD_H + 308,
                w: 116,
                h: 72,
            },
            settings_power_warn: Rect {
                x: 404,
                y: HUD_H + 308,
                w: 116,
                h: 72,
            },
            log_clear: Rect {
                x: 24,
                y: HUD_H + content_h - 56,
                w: 200,
                h: 48,
            },
            log_all_off: Rect {
                x: 240,
                y: HUD_H + content_h - 56,
                w: 200,
                h: 48,
            },
            chords_toolbar: Rect {
                x: 8,
                y: HUD_H + 6,
                w: SCREEN_W - 16,
                h: 44,
            },
            chords_root_strip: Rect {
                x: 8,
                y: HUD_H + 60,
                w: 560,
                h: 18,
            },
            chords_grid: Rect {
                x: 8,
                y: HUD_H + 82,
                w: 560,
                h: 150,
            },
            // 2×4 progressions sit in the former tall strumpad column.
            chords_palette: Rect {
                x: 576,
                y: HUD_H + 82,
                w: 216,
                h: 150,
            },
            // Wide Omnichord-style plate under the fifths grid.
            chords_strum: Rect {
                x: 8,
                y: HUD_H + 240,
                w: SCREEN_W - 16,
                h: 160,
            },
            power_blank_cycle,
            power_shutdown,
            power_reboot,
            power_screen_off,
            update_close,
            update_check,
            update_apply,
            show_on_screen_keys: true,
            pad_notes: midi_core::mpk_phrase_notes(),
        }
    }

    pub fn midi_close(&self) -> Rect {
        self.update_close
    }

    pub fn midi_source_row(&self, index: usize) -> Rect {
        let i = (index % 3) as i32;
        Rect {
            x: self.content.x + 16,
            y: self.content.y + 68 + i * 54,
            w: self.content.w - 32,
            h: 48,
        }
    }

    /// Bipolar / distance toggle on a stick row. Zero-width for aftertouch,
    /// which has no stick travel.
    pub fn midi_range_cell(&self, index: usize) -> Rect {
        let row = self.midi_source_row(index);
        let has_range = index % midi_core::MidiSource::ALL.len() < 2;
        Rect {
            x: row.x + row.w - 200 - 164,
            y: row.y + 6,
            w: if has_range { 152 } else { 0 },
            h: row.h - 12,
        }
    }

    pub fn midi_dest_cell(&self, index: usize) -> Rect {
        let i = index % midi_core::MidiDest::ALL.len();
        let col = (i % 4) as i32;
        let row = (i / 4) as i32;
        let top = self.content.y + 240;
        let w = (self.content.w - 32) / 4;
        let h = 44;
        Rect {
            x: self.content.x + 16 + col * w,
            y: top + row * (h + 4),
            w: w - 8,
            h,
        }
    }

    pub fn hit_midi_panel(&self, px: i32, py: i32) -> Hit {
        if self.midi_close().contains(px, py) {
            return Hit::MidiClose;
        }
        for i in 0..midi_core::MidiSource::ALL.len() {
            let range = self.midi_range_cell(i);
            if range.w > 0 && range.contains(px, py) {
                return Hit::MidiRange(i);
            }
            if self.midi_source_row(i).contains(px, py) {
                return Hit::MidiSource(i);
            }
        }
        for i in 0..midi_core::MidiDest::ALL.len() {
            if self.midi_dest_cell(i).contains(px, py) {
                return Hit::MidiDest(i);
            }
        }
        Hit::None
    }

    pub fn hit_update_panel(&self, px: i32, py: i32) -> Hit {
        if self.update_close.contains(px, py) {
            return Hit::UpdateClose;
        }
        if self.update_check.contains(px, py) {
            return Hit::UpdateCheck;
        }
        if self.update_apply.contains(px, py) {
            return Hit::UpdateApply;
        }
        Hit::None
    }

    pub fn wifi_close(&self) -> Rect {
        Rect {
            x: self.content.x + self.content.w - 160 - 12,
            y: self.content.y + 10,
            w: 160,
            h: 48,
        }
    }

    pub fn wifi_status_y(&self) -> i32 {
        self.content.y + 66
    }

    pub fn wifi_row(&self, index: usize) -> Rect {
        let y0 = self.content.y + 96;
        Rect {
            x: self.content.x + 12,
            y: y0 + (index as i32) * 56,
            w: self.content.w - 100,
            h: 52,
        }
    }

    pub fn wifi_scroll_up(&self) -> Rect {
        Rect {
            x: self.content.x + self.content.w - 80,
            y: self.content.y + 96,
            w: 68,
            h: 100,
        }
    }

    pub fn wifi_scroll_down(&self) -> Rect {
        Rect {
            x: self.content.x + self.content.w - 80,
            y: self.content.y + 204,
            w: 68,
            h: 100,
        }
    }

    pub fn wifi_scan_btn(&self) -> Rect {
        let pad = 12;
        let btn_h = 64;
        Rect {
            x: self.content.x + pad,
            y: self.content.y + self.content.h - btn_h - pad,
            w: (self.content.w - pad * 3) / 2,
            h: btn_h,
        }
    }

    pub fn wifi_rejoin_btn(&self) -> Rect {
        let scan = self.wifi_scan_btn();
        Rect {
            x: scan.x + scan.w + 12,
            y: scan.y,
            w: scan.w,
            h: scan.h,
        }
    }

    pub fn hit_wifi_panel(&self, px: i32, py: i32) -> Hit {
        if self.wifi_close().contains(px, py) {
            return Hit::WifiClose;
        }
        if self.wifi_scan_btn().contains(px, py) {
            return Hit::WifiScan;
        }
        if self.wifi_rejoin_btn().contains(px, py) {
            return Hit::WifiRejoin;
        }
        if self.wifi_scroll_up().contains(px, py) {
            return Hit::WifiScrollUp;
        }
        if self.wifi_scroll_down().contains(px, py) {
            return Hit::WifiScrollDown;
        }
        for i in 0..crate::wifi::LIST_VISIBLE {
            if self.wifi_row(i).contains(px, py) {
                return Hit::WifiRow(i);
            }
        }
        Hit::None
    }

    /// Password keyboard geometry over the content area.
    pub fn wifi_kb_cancel(&self) -> Rect {
        Rect {
            x: self.content.x + self.content.w - 140 - 8,
            y: self.content.y + 8,
            w: 140,
            h: 40,
        }
    }

    pub fn wifi_kb_show(&self) -> Rect {
        Rect {
            x: self.content.x + self.content.w - 300,
            y: self.content.y + 56,
            w: 100,
            h: 40,
        }
    }

    pub fn wifi_kb_entry(&self) -> Rect {
        Rect {
            x: self.content.x + 12,
            y: self.content.y + 56,
            w: self.content.w - 330,
            h: 40,
        }
    }

    pub fn wifi_kb_grid_origin(&self) -> (i32, i32, i32, i32) {
        // x, y, key_w, key_h
        let x = self.content.x + 8;
        let y = self.content.y + 108;
        let key_w = (self.content.w - 16) / crate::wifi::KB_COLS;
        let key_h = 52;
        (x, y, key_w, key_h)
    }

    pub fn wifi_kb_key(&self, row: usize, col_start: i32, span: u8) -> Rect {
        let (ox, oy, kw, kh) = self.wifi_kb_grid_origin();
        Rect {
            x: ox + col_start * kw,
            y: oy + (row as i32) * kh,
            w: kw * i32::from(span) - 2,
            h: kh - 2,
        }
    }

    pub fn hit_wifi_keyboard(&self, px: i32, py: i32, sym: bool, shift: bool) -> Hit {
        if self.wifi_kb_cancel().contains(px, py) {
            return Hit::WifiKbCancel;
        }
        if self.wifi_kb_show().contains(px, py) {
            return Hit::WifiKbShow;
        }
        let rows = if sym {
            crate::wifi::keyboard_sym_rows()
        } else {
            crate::wifi::keyboard_abc_rows(shift)
        };
        for (ri, row) in rows.iter().enumerate() {
            let mut col = 0i32;
            for (ci, (_label, action, span)) in row.iter().enumerate() {
                let cell = self.wifi_kb_key(ri, col, *span);
                if *action != "pad" && cell.contains(px, py) {
                    return Hit::WifiKbKey { row: ri, col: ci };
                }
                col += i32::from(*span);
            }
        }
        Hit::None
    }

    pub fn hit_power_menu(&self, px: i32, py: i32) -> Hit {
        if self.power_blank_cycle.contains(px, py) {
            return Hit::PowerBlankCycle;
        }
        if self.power_shutdown.contains(px, py) {
            return Hit::PowerShutdown;
        }
        if self.power_reboot.contains(px, py) {
            return Hit::PowerReboot;
        }
        if self.power_screen_off.contains(px, py) {
            return Hit::PowerScreenOff;
        }
        Hit::None
    }

    /// Instant PROG favorites between pad and footer — only while the program
    /// picker is open. When hidden, the pad expands down to the Scale/Key row
    /// with the same 12px clearance used by `layout_audit_kaoss_pad_clears_footer`.
    pub fn apply_kaoss_prog_favs(&mut self, show: bool) {
        // Fullscreen (or any layout with chrome cleared) owns these rects.
        if self.kaoss_prog.w == 0 {
            return;
        }
        let content_h = SCREEN_H - HUD_H - NAV_H;
        if show {
            self.kaoss = Rect {
                x: 8,
                y: HUD_H + 8,
                w: SCREEN_W - 16,
                h: content_h - 168,
            };
            self.kaoss_favs = Rect {
                x: 8,
                y: HUD_H + content_h - 156,
                w: SCREEN_W - 16,
                h: 36,
            };
        } else {
            self.kaoss = Rect {
                x: 8,
                y: HUD_H + 8,
                w: SCREEN_W - 16,
                h: content_h - 120,
            };
            self.kaoss_favs = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
        }
    }

    /// Performance layout when FULL PAD hides the drum chrome.
    pub fn apply_kaoss_full(&mut self, full: bool) {
        let content_h = SCREEN_H - HUD_H - NAV_H;
        if full {
            // Fill the content area; FULL button hidden (exit via bottom-edge hold).
            self.kaoss = Rect {
                x: 8,
                y: HUD_H + 8,
                w: SCREEN_W - 16,
                h: content_h - 16,
            };
            self.drums = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.divisions = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_prog = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_favs = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_scale = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_key = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_oct_down = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_oct = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_oct_up = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_hold = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_fx_hold = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_punch_link = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_gate = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_bpm = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_show_all = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_viz = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_wipe_fx = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_channel = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_out = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_full = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_settings_btn = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
        } else {
            *self = Self::new();
        }
    }

    pub fn nav_cell(&self, index: usize) -> Rect {
        // Jam tabs on the right of the top chrome.
        self.nav_jam(index)
    }

    pub fn nav_back(&self) -> Rect {
        Rect {
            x: 96,
            y: 6,
            w: 44,
            h: self.nav.h - 12,
        }
    }

    pub fn nav_home(&self) -> Rect {
        Rect {
            x: 146,
            y: 6,
            w: 72,
            h: self.nav.h - 12,
        }
    }

    pub fn nav_power(&self) -> Rect {
        Rect {
            x: 224,
            y: 6,
            w: 72,
            h: self.nav.h - 12,
        }
    }

    /// Global SEQ arm/stop — stays available while recording from other modes.
    pub fn nav_chrome_rec(&self) -> Rect {
        Rect {
            x: 302,
            y: 6,
            w: 92,
            h: self.nav.h - 12,
        }
    }

    pub fn nav_jam(&self, index: usize) -> Rect {
        let n = JAM_MODES.len() as i32;
        let w = if n > 5 { 62 } else { 70 };
        let gap = 4;
        let total = n * w + (n - 1) * gap;
        let x0 = self.nav.w - total - 8;
        Rect {
            x: x0 + (index as i32) * (w + gap),
            y: self.nav.y + 6,
            w,
            h: self.nav.h - 12,
        }
    }

    pub fn home_grid(&self) -> crate::scroll::GridScroll {
        self.home_grid_for(HOME_TILES.len())
    }

    /// Home title + EDIT row height (scrolls with the tile grid).
    pub const HOME_HEADER_H: i32 = 36;

    pub fn home_grid_for(&self, item_count: usize) -> crate::scroll::GridScroll {
        const COLS: usize = 5;
        const VISIBLE_ROWS: i32 = 3;
        let gh = (self.content.h - 40) / VISIBLE_ROWS;
        crate::scroll::GridScroll {
            cols: COLS,
            cell_h: gh,
            item_count,
            // Full content viewport so tiles remain hittable after the header scrolls away.
            viewport: Rect {
                x: self.content.x + 12,
                y: self.content.y,
                w: self.content.w - 24,
                h: self.content.h,
            },
            top_inset: Self::HOME_HEADER_H,
        }
    }

    /// Max scroll so the header can leave the viewport and tiles fill the top.
    pub fn home_max_scroll(&self, item_count: usize) -> i32 {
        self.home_grid_for(item_count).max_scroll()
    }

    pub fn home_row_h(&self) -> i32 {
        (self.content.h - 40) / 3
    }

    pub fn home_tile(&self, index: usize, scroll_y: i32) -> Rect {
        self.home_grid().cell_rect(index, scroll_y)
    }

    /// EDIT / DONE control on the home header (moves with scroll).
    pub fn home_edit_btn(&self, scroll_y: i32) -> Rect {
        Rect {
            x: self.content.x + self.content.w - 148,
            y: self.content.y + 4 - scroll_y,
            w: 136,
            h: 28,
        }
    }

    /// Title baseline for the home header (moves with scroll).
    pub fn home_title_y(&self, scroll_y: i32) -> i32 {
        self.content.y + 10 - scroll_y
    }

    /// Scrollable KAOSS settings panel (Tk ⚙ overlay).
    pub const KAOSS_SET_WIPE_Y: i32 = 52;
    pub const KAOSS_SET_FX_Y: i32 = 108;
    pub const KAOSS_SET_SHOW_ALL_Y: i32 = 164;
    pub const KAOSS_SET_AXES_Y: i32 = 220;
    pub const KAOSS_SET_VIZ_Y: i32 = 288;
    pub const KAOSS_SET_COLOR_Y: i32 = 344;
    pub const KAOSS_SET_GRID_Y: i32 = 412;
    pub const KAOSS_SET_OUT_Y: i32 = 480;
    pub const KAOSS_SET_CHANNEL_Y: i32 = 552;

    pub fn kaoss_settings_content_h(&self) -> i32 {
        // Channel grid sits under the MIDI-channel label.
        Self::KAOSS_SET_CHANNEL_Y + 4 * 44 + 8
    }

    pub fn kaoss_settings_max_scroll(&self) -> i32 {
        (self.kaoss_settings_content_h() - self.content.h).max(0)
    }

    pub fn kaoss_settings_row(&self, y_off: i32, scroll: i32, h: i32) -> Rect {
        Rect {
            x: self.content.x + 8,
            y: self.content.y + y_off - scroll,
            w: self.content.w - 16,
            h,
        }
    }

    pub fn kaoss_settings_half_row(&self, y_off: i32, scroll: i32, left: bool, h: i32) -> Rect {
        let full = self.kaoss_settings_row(y_off, scroll, h);
        let half_w = (full.w - 8) / 2;
        if left {
            Rect { w: half_w, ..full }
        } else {
            Rect {
                x: full.x + half_w + 8,
                w: half_w,
                y: full.y,
                h: full.h,
            }
        }
    }

    pub fn kaoss_settings_third_row(&self, y_off: i32, scroll: i32, index: usize, h: i32) -> Rect {
        let full = self.kaoss_settings_row(y_off, scroll, h);
        let third = (full.w - 16) / 3;
        let i = (index % 3) as i32;
        Rect {
            x: full.x + i * (third + 8),
            y: full.y,
            w: third,
            h: full.h,
        }
    }

    pub fn kaoss_settings_channel(&self, ch: usize, y_off: i32, scroll: i32) -> Rect {
        let cols = 4i32;
        let cell_w = (self.content.w - 16) / cols;
        let cell_h = 44;
        let col = (ch as i32) % cols;
        let row = (ch as i32) / cols;
        Rect {
            x: self.content.x + 8 + col * cell_w + 2,
            y: self.content.y + y_off - scroll + row * cell_h + 2,
            w: cell_w - 4,
            h: cell_h - 4,
        }
    }

    pub fn kaoss_color_pick_cell(&self, index: usize) -> Rect {
        let cols = 4i32;
        let n = crate::kaoss_viz::pad_color_count() as i32;
        let rows = ((n + cols - 1) / cols).max(1);
        let cell_w = (self.content.w - 16) / cols;
        let cell_h = ((self.content.h - 120) / rows).clamp(48, 72);
        let col = (index as i32) % cols;
        let row = (index as i32) / cols;
        Rect {
            x: self.content.x + 8 + col * cell_w + 2,
            y: self.content.y + 56 + row * cell_h + 2,
            w: cell_w - 4,
            h: cell_h - 4,
        }
    }

    pub fn kaoss_color_done(&self) -> Rect {
        Rect {
            x: self.content.x + 8,
            y: self.content.y + self.content.h - 56,
            w: self.content.w - 16,
            h: 48,
        }
    }

    pub fn hit_kaoss_color_picker(&self, px: i32, py: i32) -> Hit {
        for i in 0..crate::kaoss_viz::pad_color_count() {
            if self.kaoss_color_pick_cell(i).contains(px, py) {
                return Hit::KaossColorPick(i);
            }
        }
        if self.kaoss_color_done().contains(px, py) {
            return Hit::KaossColorDone;
        }
        Hit::KaossColorDone
    }

    /// Shared DONE bar for Settings option sheets (scale / Y bend / Y vel).
    pub fn settings_picker_done(&self) -> Rect {
        Rect {
            x: self.content.x + 8,
            y: self.content.y + self.content.h - 56,
            w: self.content.w - 16,
            h: 48,
        }
    }

    pub fn settings_picker_grid(&self, item_count: usize) -> crate::scroll::GridScroll {
        crate::scroll::GridScroll {
            cols: 4,
            cell_h: 64,
            item_count,
            viewport: Rect {
                x: self.content.x + 8,
                y: self.content.y + 44,
                w: self.content.w - 16,
                h: self.content.h - 44 - 64,
            },
            top_inset: 0,
        }
    }

    pub fn hit_settings_picker(&self, px: i32, py: i32, item_count: usize) -> Hit {
        if self.settings_picker_done().contains(px, py) {
            return Hit::SettingsPickerDone;
        }
        let grid = self.settings_picker_grid(item_count);
        if grid.viewport.contains(px, py) {
            return Hit::ScrollArea(crate::scroll::ScrollKind::SettingsPicker);
        }
        Hit::SettingsPickerDone
    }

    /// Press target for the KAOSS settings sheet: always a scroll area so a
    /// drag that starts on a button can steal into scroll (smartphone-like).
    pub fn hit_kaoss_settings(&self, px: i32, py: i32, _scroll: i32) -> Hit {
        if self.content.contains(px, py) {
            Hit::ScrollArea(crate::scroll::ScrollKind::KaossSettings)
        } else {
            Hit::None
        }
    }

    /// Control under `(px, py)` once a scroll gesture resolves as a tap.
    pub fn kaoss_settings_control_at(&self, px: i32, py: i32, scroll: i32) -> Hit {
        if !self.content.contains(px, py) {
            return Hit::None;
        }
        if self
            .kaoss_settings_row(Self::KAOSS_SET_WIPE_Y, scroll, 48)
            .contains(px, py)
        {
            return Hit::KaossWipeFx;
        }
        for i in 0..3u8 {
            if self
                .kaoss_settings_third_row(Self::KAOSS_SET_FX_Y, scroll, i as usize, 48)
                .contains(px, py)
            {
                return Hit::KaossFxDest(i);
            }
        }
        if self
            .kaoss_settings_row(Self::KAOSS_SET_SHOW_ALL_Y, scroll, 48)
            .contains(px, py)
        {
            return Hit::KaossShowAll;
        }
        if self
            .kaoss_settings_half_row(Self::KAOSS_SET_AXES_Y, scroll, true, 48)
            .contains(px, py)
        {
            return Hit::KaossAxes;
        }
        if self
            .kaoss_settings_half_row(Self::KAOSS_SET_AXES_Y, scroll, false, 48)
            .contains(px, py)
        {
            return Hit::KaossGridLines;
        }
        if self
            .kaoss_settings_half_row(Self::KAOSS_SET_VIZ_Y, scroll, true, 48)
            .contains(px, py)
        {
            return Hit::KaossVizCells;
        }
        if self
            .kaoss_settings_half_row(Self::KAOSS_SET_VIZ_Y, scroll, false, 48)
            .contains(px, py)
        {
            return Hit::KaossVizGlow;
        }
        if self
            .kaoss_settings_row(Self::KAOSS_SET_COLOR_Y, scroll, 48)
            .contains(px, py)
        {
            return Hit::KaossColor;
        }
        let grid_row = self.kaoss_settings_row(Self::KAOSS_SET_GRID_Y, scroll, 48);
        let third = (grid_row.w - 16) / 3;
        let minus = Rect {
            x: grid_row.x,
            y: grid_row.y,
            w: third,
            h: grid_row.h,
        };
        let plus = Rect {
            x: grid_row.x + third * 2 + 16,
            y: grid_row.y,
            w: third,
            h: grid_row.h,
        };
        if minus.contains(px, py) {
            return Hit::KaossGridWidthDown;
        }
        if plus.contains(px, py) {
            return Hit::KaossGridWidthUp;
        }
        for i in 0..3 {
            let cell_w = (self.content.w - 16) / 3;
            let r = Rect {
                x: self.content.x + 8 + i * cell_w + 2,
                y: self.content.y + Self::KAOSS_SET_OUT_Y - scroll + 2,
                w: cell_w - 4,
                h: 44,
            };
            if r.contains(px, py) {
                return Hit::KaossOutPick(i as usize);
            }
        }
        for ch in 0..16 {
            if self
                .kaoss_settings_channel(ch, Self::KAOSS_SET_CHANNEL_Y, scroll)
                .contains(px, py)
            {
                return Hit::KaossChannelPick(ch as u8);
            }
        }
        Hit::None
    }

    pub fn drum_cell(&self, index: usize) -> Rect {
        let col = (index % 4) as i32;
        let row_from_bottom = (index / 4) as i32;
        let row_from_top = 3 - row_from_bottom;
        let gw = self.drums.w / 4;
        let gh = self.drums.h / 4;
        Rect {
            x: self.drums.x + col * gw + 2,
            y: self.drums.y + row_from_top * gh + 2,
            w: gw - 4,
            h: gh - 4,
        }
    }

    pub fn division_cell(&self, index: usize) -> Rect {
        let n = 4i32;
        let w = self.kit_divisions.w / n;
        Rect {
            x: self.kit_divisions.x + (index as i32) * w + 2,
            y: self.kit_divisions.y + 4,
            w: w - 4,
            h: self.kit_divisions.h - 8,
        }
    }

    pub fn kaoss_cell(&self, col: usize, row_from_bottom: usize) -> Rect {
        let cw = self.kaoss.w / 12;
        let ch = self.kaoss.h / 7;
        let row_from_top = 6 - row_from_bottom as i32;
        Rect {
            x: self.kaoss.x + col as i32 * cw,
            y: self.kaoss.y + row_from_top * ch,
            w: cw,
            h: ch,
        }
    }

    pub fn phrase_cell(&self, index: usize) -> Rect {
        let col = (index % 4) as i32;
        let row = (index / 4) as i32;
        let gw = self.phrase_grid.w / 4;
        let gh = self.phrase_grid.h / 4;
        Rect {
            x: self.phrase_grid.x + col * gw + 3,
            y: self.phrase_grid.y + row * gh + 3,
            w: gw - 6,
            h: gh - 6,
        }
    }

    /// On-screen rows only (attack/release live on ENV; flanger rate on FX).
    pub const SYNTH_SLIDER_COUNT: usize = 5;
    pub const SPACE_SLIDER_COUNT: usize = jambox_core::SPACE_SLIDER_COUNT;

    fn synth_play_bottom(&self) -> i32 {
        self.synth_keys.y + self.synth_keys.h
    }

    /// Slider / scope height. Grows into the piano strip when keys are hidden.
    pub fn synth_play_h(&self) -> i32 {
        if self.show_on_screen_keys {
            self.synth_sliders.h
        } else {
            (self.synth_play_bottom() - self.synth_sliders.y).max(self.synth_sliders.h)
        }
    }

    pub fn synth_scope_rect(&self) -> Rect {
        let mut r = self.synth_scope;
        r.h = self.synth_play_h();
        r
    }

    /// One column of eight. Each row is the full width left of the scope.
    fn synth_slider_cell(&self, index: usize) -> Rect {
        let index = (index % Self::SYNTH_SLIDER_COUNT) as i32;
        let rows = Self::SYNTH_SLIDER_COUNT as i32;
        let h = self.synth_play_h() / rows;
        Rect {
            x: self.synth_sliders.x,
            y: self.synth_sliders.y + index * h,
            w: self.synth_sliders.w,
            h,
        }
    }

    /// Full row hit target and bar geometry (label drawn inside the fill).
    pub fn synth_slider(&self, index: usize) -> Rect {
        self.synth_slider_cell(index)
    }

    /// Opens the patch list. The label is the current patch name.
    pub fn fm_patch_button(&self) -> Rect {
        Rect {
            x: 12,
            y: self.content.y + 8,
            w: 292,
            h: 44,
        }
    }

    fn fm_tool(&self, slot: i32, w: i32) -> Rect {
        let gap = 8;
        let mut x = 316;
        let widths = [72, 72, 80, 64, 64, 64];
        for i in 0..slot {
            x += widths[i as usize] + gap;
        }
        Rect {
            x,
            y: self.content.y + 8,
            w,
            h: 44,
        }
    }

    pub fn fm_undo(&self) -> Rect {
        self.fm_tool(0, 72)
    }

    pub fn fm_save(&self) -> Rect {
        self.fm_tool(1, 72)
    }

    pub fn fm_clear(&self) -> Rect {
        self.fm_tool(2, 80)
    }

    pub fn fm_oct_down(&self) -> Rect {
        self.fm_tool(3, 64)
    }

    pub fn fm_oct_up(&self) -> Rect {
        self.fm_tool(4, 64)
    }

    pub fn fm_mono(&self) -> Rect {
        self.fm_tool(5, 64)
    }

    pub fn fm_patch_done(&self) -> Rect {
        let gap = 12;
        let total = self.content.w - 32;
        let del_w = 140;
        Rect {
            x: 16,
            y: self.content.y + self.content.h - 56,
            w: total - del_w - gap,
            h: 48,
        }
    }

    /// Red destructive control — same role as song/preset DEL.
    pub fn fm_patch_delete(&self) -> Rect {
        let gap = 12;
        let total = self.content.w - 32;
        let del_w = 140;
        Rect {
            x: 16 + (total - del_w - gap) + gap,
            y: self.content.y + self.content.h - 56,
            w: del_w,
            h: 48,
        }
    }

    pub fn fm_patch_grid(&self, item_count: usize) -> crate::scroll::GridScroll {
        crate::scroll::GridScroll {
            cols: 4,
            cell_h: 64,
            item_count,
            viewport: Rect {
                x: 16,
                y: self.content.y + 44,
                w: self.content.w - 32,
                h: self.content.h - 44 - 64,
            },
            top_inset: 0,
        }
    }

    pub fn fm_name_entry(&self) -> Rect {
        Rect {
            x: 16,
            y: self.content.y + 48,
            w: self.content.w - 32,
            h: 48,
        }
    }

    pub fn fm_name_ok(&self) -> Rect {
        Rect {
            x: 16,
            y: self.content.y + self.content.h - 60,
            w: (self.content.w - 40) / 2,
            h: 48,
        }
    }

    pub fn fm_name_cancel(&self) -> Rect {
        let ok = self.fm_name_ok();
        Rect {
            x: ok.x + ok.w + 8,
            y: ok.y,
            w: ok.w,
            h: ok.h,
        }
    }

    /// Three rows: letters, then space and delete.
    pub fn fm_name_key(&self, index: usize) -> Rect {
        let labels = fm_name_key_labels();
        let mut cursor = 0usize;
        let origin_y = self.content.y + 112;
        let row_h = 62;
        let x0 = 12;
        let width = self.content.w - 24;
        for (row, keys) in labels.iter().enumerate() {
            let n = keys.len() as i32;
            let key_w = width / n;
            for col in 0..keys.len() {
                if cursor == index {
                    return Rect {
                        x: x0 + col as i32 * key_w + 2,
                        y: origin_y + row as i32 * row_h + 2,
                        w: key_w - 4,
                        h: row_h - 6,
                    };
                }
                cursor += 1;
            }
        }
        Rect {
            x: 0,
            y: 0,
            w: 0,
            h: 0,
        }
    }

    fn fm_expanded_h(&self, y: i32, compact: i32, bottom_pad: i32) -> i32 {
        if self.show_on_screen_keys {
            compact
        } else {
            (self.synth_play_bottom() - y - bottom_pad).max(compact)
        }
    }

    /// 2×2 operator graph. Swipe one circle into another to patch.
    pub fn fm_graph(&self) -> Rect {
        let y = self.content.y + 60;
        Rect {
            x: 12,
            y,
            w: 400,
            h: self.fm_expanded_h(y, 170, 0),
        }
    }

    pub const FM_OP_RADIUS: i32 = 32;

    pub fn fm_op_center(&self, index: usize) -> (i32, i32) {
        let g = self.fm_graph();
        // Six ops in a 3×2 grid: A B C on top, D E F below.
        let col = (index % 3) as i32;
        let row = (index / 3) as i32;
        let x = g.x + g.w * (1 + col * 2) / 6;
        let y = g.y + g.h * (1 + row * 2) / 4;
        (x, y)
    }

    /// Largest radius any ring or halo around an operator may reach: half the
    /// spacing to its neighbours, so adjacent operators and their letters can
    /// never be covered by each other's decoration or spill out of the graph.
    pub fn fm_op_extent(&self) -> f32 {
        let g = self.fm_graph();
        ((g.h / 4).min(g.w / 6) - 1) as f32
    }

    pub fn fm_op_hit(&self, px: i32, py: i32) -> Option<usize> {
        let reach = (Self::FM_OP_RADIUS + 12) as f32;
        let reach2 = reach * reach;
        let mut best = None;
        let mut best_d = reach2;
        for index in 0..jambox_core::FM_OP_COUNT {
            let (cx, cy) = self.fm_op_center(index);
            let dx = (px - cx) as f32;
            let dy = (py - cy) as f32;
            let d = dx * dx + dy * dy;
            if d <= best_d {
                best_d = d;
                best = Some(index);
            }
        }
        best
    }

    /// Stroke radius of a feedback ring — must match `stroke_disc` in `draw_fm_graph`.
    pub fn fm_feedback_ring_radius(&self, amount: f32) -> f32 {
        let r = Self::FM_OP_RADIUS as f32;
        (r + 6.0 + amount.clamp(0.0, 1.0) * 10.0).min(self.fm_op_extent())
    }

    /// True when a touch lands on (or near) the feedback halo around `op`.
    ///
    /// The ring sits just outside the disc, inside the fat `fm_op_hit` pad — so
    /// without this check, taps on the ring become `FmOp` and never erase.
    pub fn fm_on_feedback_ring(&self, px: i32, py: i32, op: usize, amount: f32) -> bool {
        if amount < 0.04 {
            return false;
        }
        const BAND: f32 = 14.0;
        let (cx, cy) = self.fm_op_center(op);
        let ring = self.fm_feedback_ring_radius(amount);
        let dist = ((px - cx) as f32).hypot((py - cy) as f32);
        // Keep the solid disc body for select/draw; only the outer halo deletes.
        let inner = (Self::FM_OP_RADIUS as f32) + 2.0;
        dist >= inner && (dist - ring).abs() <= BAND
    }

    pub const FM_SCOPE_W: i32 = 96;
    /// Slider column: starts after the scope with an 12px gutter, ends 12px
    /// short of the screen edge.
    const FM_SLIDER_AREA_X: i32 = 420 + Self::FM_SCOPE_W + 12;
    const FM_SLIDER_AREA_W: i32 = SCREEN_W - 12 - Self::FM_SLIDER_AREA_X;

    pub fn fm_scope(&self) -> Rect {
        let y = self.content.y + 60;
        Rect {
            x: 420,
            y,
            w: Self::FM_SCOPE_W,
            h: self.fm_expanded_h(y, 170, 0),
        }
    }

    /// RATIO, OUT, FOLD, ENV (selected op) + WIDE, GLIDE (whole FM voice).
    pub const FM_SLIDER_COUNT: usize = 6;

    fn fm_slider_track(&self, index: usize) -> Rect {
        let n = Self::FM_SLIDER_COUNT as i32;
        let w = Self::FM_SLIDER_AREA_W / n;
        let area_x = Self::FM_SLIDER_AREA_X;
        let y = self.content.y + 78;
        // Room for the clang-ratio label under the tracks when keys are gone.
        let pad = if self.show_on_screen_keys { 0 } else { 22 };
        Rect {
            x: area_x + (index as i32) * w + 2,
            y,
            w: w - 4,
            h: self.fm_expanded_h(y, 132, pad),
        }
    }

    /// Full FM column (label inside the fader).
    pub fn fm_slider(&self, index: usize) -> Rect {
        self.fm_slider_track(index)
    }

    /// Label band at the top of the FM fader column.
    pub fn fm_slider_label(&self, index: usize) -> Rect {
        let track = self.fm_slider_track(index);
        let label_h = 20.min((track.h / 3).max(16));
        Rect {
            x: track.x,
            y: track.y + 2,
            w: track.w,
            h: label_h,
        }
    }

    /// Clang-ratio readout under the RATIO track, one column wide.
    pub fn fm_ratio_readout(&self) -> Rect {
        let track = self.fm_slider_track(0);
        Rect {
            x: track.x,
            y: track.y + track.h + 4,
            w: track.w,
            h: 16,
        }
    }

    pub const BR_SLIDER_COUNT: usize = jambox_core::BR_SLIDERS_PER_PAGE;
    pub const BR_PAGE_COUNT: usize = 3;
    pub const ENG_SLIDER_COUNT: usize = jambox_core::CLIPPER_PARAM_COUNT;

    pub fn br_preset_button(&self, index: usize) -> Rect {
        let w = 118;
        let gap = 8;
        Rect {
            x: 12 + (index as i32) * (w + gap),
            y: self.content.y + 8,
            w,
            h: 40,
        }
    }

    pub fn br_page_button(&self, index: usize) -> Rect {
        let w = 72;
        let gap = 6;
        Rect {
            x: 392 + (index as i32) * (w + gap),
            y: self.content.y + 8,
            w,
            h: 40,
        }
    }

    pub fn br_slider_area_top(&self) -> i32 {
        self.content.y + 56
    }

    fn br_slider_cell(&self, index: usize) -> Rect {
        let index = (index % Self::BR_SLIDER_COUNT) as i32;
        let rows = Self::BR_SLIDER_COUNT as i32;
        let top = self.br_slider_area_top();
        let bottom = self.synth_keys.y;
        let h = ((bottom - top) / rows).max(28);
        Rect {
            x: self.synth_sliders.x,
            y: top + index * h,
            w: self.synth_sliders.w,
            h,
        }
    }

    pub fn br_slider(&self, index: usize) -> Rect {
        self.br_slider_cell(index)
    }

    pub fn br_scope_rect(&self) -> Rect {
        let mut r = self.synth_scope;
        let top = self.br_slider_area_top();
        r.y = top;
        r.h = (self.synth_keys.y - top).max(120);
        r
    }

    /// Bottom of the 3D SPACE rows and pad: above the keys, or the full page
    /// when the on-screen keys are hidden.
    fn space_bottom(&self) -> i32 {
        if self.show_on_screen_keys {
            self.synth_keys.y - 6
        } else {
            self.synth_play_bottom() - 4
        }
    }

    /// Top-down placement pad, under the OCT buttons.
    pub fn space_pad_rect(&self) -> Rect {
        let top = self.synth_oct_down.y + self.synth_oct_down.h + 4;
        let x = self.synth_scope.x;
        Rect {
            x,
            y: top,
            w: SCREEN_W - 12 - x,
            h: (self.space_bottom() - top).max(120),
        }
    }

    /// Centre and radius (px) of the pad circle; the rim is the RANGE edge.
    /// Leaves a band above and below for the FRONT / BACK captions.
    pub fn space_pad_circle(&self) -> (i32, i32, i32) {
        let pad = self.space_pad_rect();
        let radius = (pad.w.min(pad.h - 2 * Self::SPACE_CAPTION_H) / 2 - 2).max(24);
        (pad.x + pad.w / 2, pad.y + pad.h / 2, radius)
    }

    pub const SPACE_CAPTION_H: i32 = 18;
    const SPACE_ROW_GAP: i32 = 3;

    fn space_slider_cell(&self, index: usize) -> Rect {
        let index = (index % Self::SPACE_SLIDER_COUNT) as i32;
        let rows = Self::SPACE_SLIDER_COUNT as i32;
        let top = self.content.y + 8;
        let pitch = (self.space_bottom() - top + Self::SPACE_ROW_GAP) / rows;
        let x = 16;
        Rect {
            x,
            y: top + index * pitch,
            w: self.synth_scope.x - 12 - x,
            h: pitch - Self::SPACE_ROW_GAP,
        }
    }

    pub fn space_slider(&self, index: usize) -> Rect {
        self.space_slider_cell(index)
    }

    fn hit_space(&self, px: i32, py: i32) -> Hit {
        if self.synth_oct_down.contains(px, py) {
            return Hit::SynthOctDown;
        }
        if self.synth_oct_up.contains(px, py) {
            return Hit::SynthOctUp;
        }
        for index in 0..Self::SPACE_SLIDER_COUNT {
            if self.space_slider_cell(index).contains(px, py) {
                return Hit::SpaceSlider(index);
            }
        }
        if self.space_pad_rect().contains(px, py) {
            return Hit::SpacePad;
        }
        if let Some(note) = self.synth_keyboard_note_at(px, py) {
            return Hit::SynthKey { note };
        }
        Hit::None
    }

    fn hit_eng(&self, px: i32, py: i32) -> Hit {
        if self.br_preset_button(0).contains(px, py) {
            return Hit::EngPrev;
        }
        if self.br_preset_button(1).contains(px, py) {
            return Hit::EngNext;
        }
        if self.synth_oct_down.contains(px, py) {
            return Hit::SynthOctDown;
        }
        if self.synth_oct_up.contains(px, py) {
            return Hit::SynthOctUp;
        }
        for index in 0..Self::ENG_SLIDER_COUNT {
            if self.br_slider_cell(index).contains(px, py) {
                return Hit::EngSlider(index);
            }
        }
        if let Some(note) = self.synth_keyboard_note_at(px, py) {
            return Hit::SynthKey { note };
        }
        Hit::None
    }

    fn hit_br(&self, px: i32, py: i32) -> Hit {
        for i in 0..jambox_core::BR_PRESET_COUNT {
            if self.br_preset_button(i).contains(px, py) {
                return Hit::BrPreset(i);
            }
        }
        for i in 0..Self::BR_PAGE_COUNT {
            if self.br_page_button(i).contains(px, py) {
                return Hit::BrPage(i);
            }
        }
        if self.synth_oct_down.contains(px, py) {
            return Hit::SynthOctDown;
        }
        if self.synth_oct_up.contains(px, py) {
            return Hit::SynthOctUp;
        }
        for index in 0..Self::BR_SLIDER_COUNT {
            if self.br_slider_cell(index).contains(px, py) {
                return Hit::BrSlider(index);
            }
        }
        if let Some(note) = self.synth_keyboard_note_at(px, py) {
            return Hit::SynthKey { note };
        }
        if self.br_scope_rect().contains(px, py) {
            return Hit::ScopeMode;
        }
        Hit::None
    }

    pub fn synth_macro_cell(&self, index: usize) -> Rect {
        let n = 4i32;
        let w = self.kit_macros.w / n;
        Rect {
            x: self.kit_macros.x + (index as i32) * w + 4,
            y: self.kit_macros.y + 2,
            w: w - 8,
            h: self.kit_macros.h - 4,
        }
    }

    pub fn kit_macro_cell(&self, index: usize) -> Rect {
        self.kit_edit_slider(index)
    }

    pub fn kit_edit_scope(&self) -> Rect {
        Rect {
            x: 24,
            y: HUD_H + 36,
            w: 752,
            h: 128,
        }
    }

    pub fn kit_edit_slider(&self, index: usize) -> Rect {
        let n = 5i32;
        let w = self.kit_macros.w / n;
        Rect {
            x: self.kit_macros.x + (index as i32) * w,
            y: self.kit_macros.y,
            w,
            h: self.kit_macros.h,
        }
    }

    pub fn kit_edit_play(&self) -> Rect {
        Rect {
            x: 24,
            y: self.content.y + self.content.h - 56,
            w: 240,
            h: 48,
        }
    }

    pub fn kit_division_cell(&self, index: usize) -> Rect {
        self.division_cell(index)
    }

    pub fn kit_repeat_choice_cell(&self, index: usize) -> Rect {
        let cols = 4i32;
        let rows = 2i32;
        let i = (index % crate::model::RepeatDivisionChoice::ALL.len()) as i32;
        let col = i % cols;
        let row = i / cols;
        let gw = self.kit_divisions.w / cols;
        let gh = self.kit_divisions.h / rows;
        Rect {
            x: self.kit_divisions.x + col * gw + 8,
            y: self.kit_divisions.y + row * gh + 8,
            w: gw - 16,
            h: gh - 16,
        }
    }

    /// One-octave piano keyboard inside `synth_keys`.
    /// EFFECTS page: six insert wet sliders (mix trims live on MIX).
    pub const FX_INSERT_COUNT: usize = 6;
    pub const FX_SLIDER_COUNT: usize = Self::FX_INSERT_COUNT;
    /// Width reserved for the per-row EDIT button on EFFECTS.
    pub const EFFECTS_EDIT_W: i32 = 72;
    pub const PUNCH_PAD_COUNT: usize = 8;
    /// Right-edge width (px) of the KAOSS↔Punch sculpt strip when a slot is linked.
    pub const KAOSS_PUNCH_STRIP_W: i32 = 56;

    /// Width reserved for the Punch sculpt strip (same as the live hit strip).
    pub fn kaoss_punch_strip_w(&self) -> i32 {
        Self::KAOSS_PUNCH_STRIP_W.min(self.kaoss.w.max(1) / 4)
    }

    /// Right strip of the Kaoss pad used to modulate a linked Punch rack slot.
    pub fn kaoss_punch_strip(&self) -> Rect {
        let w = self.kaoss_punch_strip_w();
        Rect {
            x: self.kaoss.x + self.kaoss.w - w,
            y: self.kaoss.y,
            w,
            h: self.kaoss.h,
        }
    }

    /// Pad area for HUD overlays (note readout, etc.). Always insets the Punch
    /// strip width so content never sits under the right-edge rack strip when
    /// linked — hit-testing for the strip stays on the full pad edge.
    pub fn kaoss_overlay_rect(&self, punch_linked: bool) -> Rect {
        let inset = if punch_linked {
            self.kaoss_punch_strip_w()
        } else {
            0
        };
        Rect {
            x: self.kaoss.x,
            y: self.kaoss.y,
            w: (self.kaoss.w - inset).max(0),
            h: self.kaoss.h,
        }
    }

    /// True when `(px, py)` falls in the Punch sculpt strip of the Kaoss pad.
    pub fn in_kaoss_punch_strip(&self, px: i32, py: i32) -> bool {
        self.kaoss.w > 0 && self.kaoss_punch_strip().contains(px, py)
    }

    /// Map strip Y to Punch amount (bottom = 0, top = 1), matching FX pads.
    pub fn kaoss_punch_strip_amount(&self, py: i32) -> f32 {
        let strip = self.kaoss_punch_strip();
        if strip.h <= 1 {
            return 0.0;
        }
        let t = (py - strip.y) as f32 / strip.h as f32;
        (1.0 - t).clamp(0.0, 1.0)
    }

    /// MIX page: KEYS / DRUMS / SEQ DRM / SEQ KEY / SEQ KSS / MIC, then 16 pad faders.
    pub const MIX_BUS_COUNT: usize = 6;
    pub const MIX_LIVE: usize = 0;
    pub const MIX_KIT: usize = 1;
    pub const MIX_SEQ_DRUM: usize = 2;
    pub const MIX_SEQ_KEY: usize = 3;
    pub const MIX_SEQ_KAOSS: usize = 4;
    pub const MIX_MIC: usize = 5;
    /// Back-compat alias for the SEQ keys fader.
    pub const MIX_SEQ: usize = Self::MIX_SEQ_KEY;

    /// Notes are returned relative to C4 (MIDI 60); the model applies `synth_octave`.
    pub const SYNTH_KEY_BASE: u8 = 60;
    pub const SYNTH_WHITE_COUNT: usize = 7;
    /// Octave shift range relative to C4 (C1 .. C7).
    pub const SYNTH_OCTAVE_MIN: i8 = -3;
    pub const SYNTH_OCTAVE_MAX: i8 = 3;

    pub fn synth_keyboard_white_rect(&self, index: usize) -> Rect {
        let i = index.min(Self::SYNTH_WHITE_COUNT - 1) as i32;
        let w = self.synth_keys.w / Self::SYNTH_WHITE_COUNT as i32;
        Rect {
            x: self.synth_keys.x + i * w + 1,
            y: self.synth_keys.y + 2,
            w: w - 2,
            h: self.synth_keys.h - 4,
        }
    }

    pub fn synth_keyboard_black_rect(&self, index: usize) -> Rect {
        let w = self.synth_keys.w / Self::SYNTH_WHITE_COUNT as i32;
        let bw = (w * 3) / 5;
        let bh = (self.synth_keys.h * 58) / 100;
        let (white_idx, _): (i32, u8) = match index {
            0 => (0, 61),
            1 => (1, 63),
            2 => (3, 66),
            3 => (4, 68),
            _ => (5, 70),
        };
        Rect {
            x: self.synth_keys.x + (white_idx + 1) * w - bw / 2,
            y: self.synth_keys.y + 2,
            w: bw,
            h: bh,
        }
    }

    pub fn synth_keyboard_note_at(&self, px: i32, py: i32) -> Option<u8> {
        if !self.show_on_screen_keys || !self.synth_keys.contains(px, py) {
            return None;
        }
        const BLACKS: [(usize, u8); 5] = [(0, 61), (1, 63), (2, 66), (3, 68), (4, 70)];
        for (i, note) in BLACKS {
            if self.synth_keyboard_black_rect(i).contains(px, py) {
                return Some(note);
            }
        }
        let w = self.synth_keys.w / Self::SYNTH_WHITE_COUNT as i32;
        let rel = px - self.synth_keys.x;
        if rel < 0 {
            return None;
        }
        let white = (rel / w.max(1)).clamp(0, Self::SYNTH_WHITE_COUNT as i32 - 1) as usize;
        const WHITE_NOTES: [u8; 7] = [60, 62, 64, 65, 67, 69, 71];
        Some(WHITE_NOTES[white])
    }

    pub fn kit_pad_cell(&self, screen_index: usize) -> Rect {
        let col = (screen_index % 4) as i32;
        let row = (screen_index / 4) as i32;
        let gw = self.kit_grid.w / 4;
        let gh = self.kit_grid.h / 4;
        Rect {
            x: self.kit_grid.x + col * gw + 3,
            y: self.kit_grid.y + row * gh + 3,
            w: gw - 6,
            h: gh - 6,
        }
    }

    pub fn seq_drum_cell(&self, index: usize) -> Rect {
        self.kit_pad_cell(index)
    }

    /// SeqGrid page content under top chrome (800×404). Own page — not an overlay.
    pub fn seq_backbone_grid_page(&self) -> Rect {
        Rect {
            x: 0,
            y: HUD_H,
            w: SCREEN_W,
            h: SCREEN_H - HUD_H,
        }
    }

    /// Large DONE tap target on the SeqGrid header (returns to SEQ).
    pub fn seq_backbone_grid_exit(&self) -> Rect {
        let o = self.seq_backbone_grid_page();
        Rect {
            x: o.w - 132,
            y: o.y + 6,
            w: 124,
            h: 30,
        }
    }

    /// PLAY / STOP on the SeqGrid header (left of DONE).
    pub fn seq_backbone_grid_transport(&self) -> Rect {
        let o = self.seq_backbone_grid_page();
        Rect {
            x: o.w - 268,
            y: o.y + 6,
            w: 124,
            h: 30,
        }
    }

    pub fn seq_backbone_grid(&self) -> Rect {
        let o = self.seq_backbone_grid_page();
        const HEADER: i32 = 40;
        Rect {
            x: 6,
            y: o.y + HEADER,
            w: o.w - 12,
            h: o.h - HEADER - 6,
        }
    }

    fn seq_backbone_grid_metrics(&self) -> (Rect, i32, i32, i32, i32) {
        let grid = self.seq_backbone_grid();
        let label_w = 40;
        let header_h = 14;
        let steps = crate::seq::BACKBONE_GRID_STEPS as i32;
        let rows = crate::seq::BACKBONE_GRID_MAX_ROWS as i32;
        let step_w = (grid.w - label_w) / steps;
        let row_h = (grid.h - header_h) / rows;
        (grid, label_w, header_h, step_w, row_h)
    }

    pub fn seq_backbone_grid_cell(&self, step: usize, row: usize) -> Rect {
        let (grid, label_w, header_h, step_w, row_h) = self.seq_backbone_grid_metrics();
        let x0 = grid.x + label_w + step as i32 * step_w;
        let y0 = grid.y + header_h + row as i32 * row_h;
        let x1 = if step + 1 >= crate::seq::BACKBONE_GRID_STEPS {
            grid.x + grid.w
        } else {
            grid.x + label_w + (step as i32 + 1) * step_w
        };
        let y1 = if row + 1 >= crate::seq::BACKBONE_GRID_MAX_ROWS {
            grid.y + grid.h
        } else {
            grid.y + header_h + (row as i32 + 1) * row_h
        };
        Rect {
            x: x0,
            y: y0,
            w: (x1 - x0).max(1),
            h: (y1 - y0).max(1),
        }
    }

    /// Map a touch inside the drum grid to (step, row). Uses the same floor
    /// division as the drawn cells so column gaps and the right margin still hit.
    pub fn seq_backbone_grid_step_row_at(&self, px: i32, py: i32) -> Option<(usize, usize)> {
        let (grid, label_w, header_h, step_w, row_h) = self.seq_backbone_grid_metrics();
        if !grid.contains(px, py) || px < grid.x + label_w || py < grid.y + header_h {
            return None;
        }
        let x_in = px - grid.x - label_w;
        let y_in = py - grid.y - header_h;
        let step = (x_in / step_w.max(1)).clamp(0, crate::seq::BACKBONE_GRID_STEPS as i32 - 1) as usize;
        let row = (y_in / row_h.max(1)).clamp(0, crate::seq::BACKBONE_GRID_MAX_ROWS as i32 - 1) as usize;
        Some((step, row))
    }

    pub fn hit_seq_backbone_grid(&self, px: i32, py: i32) -> Option<(usize, usize)> {
        self.seq_backbone_grid_step_row_at(px, py)
    }

    pub fn arp_banner(&self) -> Rect {
        Rect {
            x: self.content.x + 8,
            y: self.content.y + 6,
            w: self.content.w - 16,
            h: 40,
        }
    }

    pub fn arp_order(&self, index: usize) -> Rect {
        let n = 6i32;
        let w = (self.content.w - 16) / n;
        Rect {
            x: self.content.x + 8 + (index as i32).min(n - 1) * w,
            y: self.arp_banner().y + self.arp_banner().h + 6,
            w: w - 4,
            h: 40,
        }
    }

    pub fn arp_tool(&self, index: usize) -> Rect {
        let n = 8i32;
        let w = (self.content.w - 16) / n;
        Rect {
            x: self.content.x + 8 + (index as i32).min(n - 1) * w,
            y: self.arp_order(0).y + 46,
            w: w - 4,
            h: 40,
        }
    }

    pub fn arp_step(&self, index: usize, count: usize) -> Rect {
        let n = count.max(1) as i32;
        let y = self.arp_tool(0).y + 50;
        let h = if self.show_on_screen_keys { 72 } else { 110 };
        let w = (self.content.w - 16) / n;
        Rect {
            x: self.content.x + 8 + (index as i32).min(n - 1) * w,
            y,
            w: w - 4,
            h,
        }
    }

    /// Edit row: − + ADD DEL, plus KEY− KEY+ only when the on-screen keyboard is shown.
    pub fn arp_edit_count(&self) -> usize {
        if self.show_on_screen_keys {
            6
        } else {
            4
        }
    }

    pub fn arp_edit(&self, index: usize) -> Rect {
        let n = self.arp_edit_count() as i32;
        let y = self.arp_step(0, 1).y + self.arp_step(0, 1).h + 6;
        let w = (self.content.w - 16) / n;
        Rect {
            x: self.content.x + 8 + (index as i32).min(n - 1) * w,
            y,
            w: w - 4,
            h: 40,
        }
    }

    pub fn arp_keys(&self) -> Rect {
        let top = self.arp_edit(0).y + self.arp_edit(0).h + 6;
        let bottom = self.content.y + self.content.h - 6;
        Rect {
            x: self.content.x + 8,
            y: top,
            w: self.content.w - 16,
            h: (bottom - top).max(48),
        }
    }

    pub fn arp_keyboard_white_rect(&self, index: usize) -> Rect {
        let keys = self.arp_keys();
        let i = index.min(Self::SYNTH_WHITE_COUNT - 1) as i32;
        let w = keys.w / Self::SYNTH_WHITE_COUNT as i32;
        Rect {
            x: keys.x + i * w + 1,
            y: keys.y + 2,
            w: w - 2,
            h: keys.h - 4,
        }
    }

    pub fn arp_keyboard_black_rect(&self, index: usize) -> Rect {
        let keys = self.arp_keys();
        let w = keys.w / Self::SYNTH_WHITE_COUNT as i32;
        let bw = (w * 3) / 5;
        let bh = (keys.h * 58) / 100;
        let white_idx: i32 = match index {
            0 => 0,
            1 => 1,
            2 => 3,
            3 => 4,
            _ => 5,
        };
        Rect {
            x: keys.x + (white_idx + 1) * w - bw / 2,
            y: keys.y + 2,
            w: bw,
            h: bh,
        }
    }

    pub fn arp_keyboard_note_at(&self, px: i32, py: i32) -> Option<u8> {
        if !self.show_on_screen_keys {
            return None;
        }
        let keys = self.arp_keys();
        if !keys.contains(px, py) {
            return None;
        }
        const BLACKS: [(usize, u8); 5] = [(0, 61), (1, 63), (2, 66), (3, 68), (4, 70)];
        for (i, note) in BLACKS {
            if self.arp_keyboard_black_rect(i).contains(px, py) {
                return Some(note);
            }
        }
        let w = keys.w / Self::SYNTH_WHITE_COUNT as i32;
        let white =
            ((px - keys.x) / w.max(1)).clamp(0, Self::SYNTH_WHITE_COUNT as i32 - 1) as usize;
        const WHITE_NOTES: [u8; 7] = [60, 62, 64, 65, 67, 69, 71];
        Some(WHITE_NOTES[white])
    }

    /// Toolbar: OUT, HOLD, KEY, PROGS, ARM.
    pub fn chords_tool(&self, index: usize) -> Rect {
        let n = 5i32;
        let w = self.chords_toolbar.w / n;
        Rect {
            x: self.chords_toolbar.x + (index as i32) * w + 3,
            y: self.chords_toolbar.y,
            w: w - 6,
            h: self.chords_toolbar.h,
        }
    }

    pub fn chords_button(&self, col: usize, row: usize) -> Rect {
        let gw = self.chords_grid.w / 12;
        let gh = self.chords_grid.h / 3;
        Rect {
            x: self.chords_grid.x + (col as i32) * gw + 1,
            y: self.chords_grid.y + (row as i32) * gh + 1,
            w: gw - 2,
            h: gh - 2,
        }
    }

    /// Non-hit root name above each fifths column.
    pub fn chords_root_label(&self, col: usize) -> Rect {
        let gw = self.chords_root_strip.w / 12;
        Rect {
            x: self.chords_root_strip.x + (col as i32) * gw + 1,
            y: self.chords_root_strip.y,
            w: gw - 2,
            h: self.chords_root_strip.h,
        }
    }

    /// Playable harp region (below STRUM / OCT chrome).
    pub fn chords_strum_play(&self) -> Rect {
        Rect {
            x: self.chords_strum.x,
            y: self.chords_strum.y + 52,
            w: self.chords_strum.w,
            h: (self.chords_strum.h - 52).max(1),
        }
    }

    /// Normalized strum position for a touch pixel: 1 = rightmost (highest) string.
    pub fn chords_strum_touch(&self, px: i32) -> f32 {
        let play = self.chords_strum_play();
        crate::chords::strum_pos_from_play_px(play.x, play.w, px)
    }

    pub fn chords_oct_down(&self) -> Rect {
        Rect {
            x: self.chords_strum.x + 8,
            y: self.chords_strum.y + 8,
            w: 44,
            h: 36,
        }
    }

    pub fn chords_oct_label(&self) -> Rect {
        Rect {
            x: self.chords_strum.x + 56,
            y: self.chords_strum.y + 8,
            w: self.chords_strum.w - 112,
            h: 36,
        }
    }

    pub fn chords_oct_up(&self) -> Rect {
        Rect {
            x: self.chords_strum.x + self.chords_strum.w - 52,
            y: self.chords_strum.y + 8,
            w: 44,
            h: 36,
        }
    }

    pub fn chords_palette_slot(&self, slot: usize) -> Rect {
        let col = (slot % 4) as i32;
        let row = (slot / 4) as i32;
        let header = 20;
        let w = self.chords_palette.w / 4;
        let h = (self.chords_palette.h - header) / 2;
        Rect {
            x: self.chords_palette.x + col * w + 3,
            y: self.chords_palette.y + header + row * h + 2,
            w: w - 6,
            h: h - 4,
        }
    }

    pub fn chords_overlay_cell(&self, index: usize, count: usize) -> Rect {
        let cols = 4i32;
        let rows = ((count as i32) + cols - 1) / cols;
        let gw = (self.content.w - 24) / cols;
        let gh = ((self.content.h - 80) / rows.max(1)).min(88);
        let col = (index as i32) % cols;
        let row = (index as i32) / cols;
        Rect {
            x: self.content.x + 12 + col * gw + 4,
            y: self.content.y + 52 + row * gh + 4,
            w: gw - 8,
            h: gh - 8,
        }
    }

    pub fn chords_overlay_close(&self) -> Rect {
        Rect {
            x: self.content.x + self.content.w - 120,
            y: self.content.y + 8,
            w: 108,
            h: 40,
        }
    }

    pub fn hit(&self, mode: UiMode, px: i32, py: i32) -> Hit {
        if self.nav.contains(px, py) {
            if self.nav_back().contains(px, py) {
                return Hit::NavBack;
            }
            if self.nav_home().contains(px, py) {
                return Hit::Nav(UiMode::Home);
            }
            if self.nav_power().contains(px, py) {
                return Hit::Power;
            }
            if self.nav_chrome_rec().contains(px, py) {
                return Hit::SeqRec;
            }
            for (i, m) in JAM_MODES.iter().enumerate() {
                if self.nav_jam(i).contains(px, py) {
                    return Hit::Nav(*m);
                }
            }
            return Hit::None;
        }
        match mode {
            UiMode::Kaoss => self.hit_kaoss(px, py),
            UiMode::Pads => self.hit_pads(px, py),
            UiMode::Home => self.hit_home(px, py, 0),
            UiMode::Synth => self.hit_synth(px, py),
            UiMode::Fm => self.hit_fm(px, py),
            UiMode::Br => self.hit_br(px, py),
            UiMode::Eng => self.hit_eng(px, py),
            UiMode::Space => self.hit_space(px, py),
            UiMode::Drums => self.hit_drums(px, py),
            UiMode::Seq => self.hit_seq(px, py, false),
            UiMode::SeqGrid => self.hit_seq_grid(px, py),
            UiMode::Presets => self.hit_presets(px, py),
            UiMode::Songs => self.hit_songs(px, py),
            UiMode::Library => self.hit_library(px, py),
            UiMode::Dj => self.hit_dj(px, py),
            UiMode::Settings => self.hit_settings(px, py),
            UiMode::Fx => self.hit_fx(px, py),
            UiMode::Effects => self.hit_effects(px, py),
            UiMode::Mix => self.hit_mix(px, py),
            UiMode::Env => self.hit_env(px, py),
            UiMode::Log => self.hit_log(px, py),
            UiMode::Map => self.hit_map_channels(px, py),
            UiMode::Ports => self.hit_map(px, py),
            UiMode::Chords => self.hit_chords(px, py),
            UiMode::Arp => self.hit_arp(px, py),
            UiMode::Wave => Hit::None,
        }
    }

    /// ±10 / ±5 / ±1 on the tempo sheet. `step` is 10, 5, or 1.
    pub fn kaoss_bpm_nudge_btn(&self, negative: bool, step: i32) -> Rect {
        let row = match step {
            10 => 0,
            5 => 1,
            _ => 2,
        };
        let col = if negative { 0 } else { 1 };
        let value = self.kaoss_bpm_value_btn();
        let gap = 12;
        let row_h = 56;
        let row_gap = 10;
        let w = (self.content.w - 32 - gap) / 2;
        let y0 = value.y + value.h + 16;
        Rect {
            x: self.content.x + 16 + col * (w + gap),
            y: y0 + row * (row_h + row_gap),
            w,
            h: row_h,
        }
    }

    pub fn kaoss_bpm_value_btn(&self) -> Rect {
        Rect {
            x: self.content.x + 16,
            y: self.content.y + 48,
            w: self.content.w - 32,
            h: 72,
        }
    }

    pub fn kaoss_bpm_done_btn(&self) -> Rect {
        let last = self.kaoss_bpm_nudge_btn(false, 1);
        Rect {
            x: self.content.x + 16,
            y: last.y + last.h + 16,
            w: self.content.w - 32,
            h: 56,
        }
    }

    pub fn kaoss_bpm_numpad_display(&self) -> Rect {
        Rect {
            x: self.content.x + 16,
            y: self.content.y + 28,
            w: self.content.w - 32,
            h: 56,
        }
    }

    /// 0..8 are digits 1–9, 9 is backspace, 10 is 0, 11 is OK, 12 is CANCEL.
    pub fn kaoss_bpm_numpad_key(&self, index: usize) -> Rect {
        let c = self.content;
        let gap = 8;
        let key_h = 52;
        let top = self.kaoss_bpm_numpad_display().y + self.kaoss_bpm_numpad_display().h + 12;
        if index >= 12 {
            return Rect {
                x: c.x + 16,
                y: top + 4 * (key_h + gap),
                w: c.w - 32,
                h: key_h,
            };
        }
        let col = (index % 3) as i32;
        let row = (index / 3) as i32;
        let key_w = (c.w - 32 - gap * 2) / 3;
        Rect {
            x: c.x + 16 + col * (key_w + gap),
            y: top + row * (key_h + gap),
            w: key_w,
            h: key_h,
        }
    }

    pub fn hit_kaoss_bpm(&self, px: i32, py: i32, numpad: bool) -> Hit {
        if numpad {
            if self.kaoss_bpm_numpad_key(12).contains(px, py) {
                return Hit::KaossBpmCancel;
            }
            if self.kaoss_bpm_numpad_key(9).contains(px, py) {
                return Hit::KaossBpmBackspace;
            }
            if self.kaoss_bpm_numpad_key(11).contains(px, py) {
                return Hit::KaossBpmOk;
            }
            if self.kaoss_bpm_numpad_key(10).contains(px, py) {
                return Hit::KaossBpmDigit(0);
            }
            for index in 0..9 {
                if self.kaoss_bpm_numpad_key(index).contains(px, py) {
                    return Hit::KaossBpmDigit((index as u8) + 1);
                }
            }
            return Hit::None;
        }
        if self.kaoss_bpm_done_btn().contains(px, py) {
            return Hit::KaossBpmDone;
        }
        if self.kaoss_bpm_value_btn().contains(px, py) {
            return Hit::KaossBpmValue;
        }
        for (negative, step, hit) in [
            (true, 10, Hit::KaossBpmDown10),
            (false, 10, Hit::KaossBpmUp10),
            (true, 5, Hit::KaossBpmDown5),
            (false, 5, Hit::KaossBpmUp5),
            (true, 1, Hit::KaossBpmDown),
            (false, 1, Hit::KaossBpmUp),
        ] {
            if self.kaoss_bpm_nudge_btn(negative, step).contains(px, py) {
                return hit;
            }
        }
        Hit::None
    }

    /// One of the six instant PROG favorite cells.
    pub fn kaoss_fav_cell(&self, index: usize) -> Rect {
        let n = crate::kaoss_ui::KAOSS_FAV_SLOTS.max(1) as i32;
        let gap = 4;
        let cell_w = (self.kaoss_favs.w - gap * (n - 1)).max(1) / n;
        let i = (index as i32) % n;
        Rect {
            x: self.kaoss_favs.x + i * (cell_w + gap),
            y: self.kaoss_favs.y,
            w: cell_w,
            h: self.kaoss_favs.h,
        }
    }

    fn hit_kaoss(&self, px: i32, py: i32) -> Hit {
        if self.kaoss_prog.contains(px, py) {
            return Hit::KaossProg;
        }
        if self.kaoss_favs.w > 0 {
            for i in 0..crate::kaoss_ui::KAOSS_FAV_SLOTS {
                if self.kaoss_fav_cell(i).contains(px, py) {
                    return Hit::KaossFav(i as u8);
                }
            }
        }
        if self.kaoss_scale.contains(px, py) {
            return Hit::KaossScale;
        }
        if self.kaoss_key.contains(px, py) {
            return Hit::KaossKey;
        }
        if self.kaoss_oct_down.contains(px, py) {
            return Hit::KaossOctDown;
        }
        if self.kaoss_oct.contains(px, py) {
            return Hit::KaossOct;
        }
        if self.kaoss_oct_up.contains(px, py) {
            return Hit::KaossOctUp;
        }
        if self.kaoss_hold.contains(px, py) {
            return Hit::KaossHold;
        }
        if self.kaoss_fx_hold.w > 0 && self.kaoss_fx_hold.contains(px, py) {
            return Hit::KaossFxHold;
        }
        if self.kaoss_gate.contains(px, py) {
            return Hit::KaossGate;
        }
        if self.kaoss_bpm.w > 0 && self.kaoss_bpm.contains(px, py) {
            return Hit::KaossBpm;
        }
        if self.kaoss_settings_btn.w > 0 && self.kaoss_settings_btn.contains(px, py) {
            return Hit::KaossSettings;
        }
        if self.kaoss_punch_link.w > 0 && self.kaoss_punch_link.contains(px, py) {
            return Hit::KaossPunchLink;
        }
        if self.kaoss_full.contains(px, py) {
            return Hit::KaossFull;
        }
        if self.kaoss.contains(px, py) {
            let (x, y) = self.kaoss.pad_xy(px, py);
            return Hit::Kaoss { x, y };
        }
        if self.drums.contains(px, py) && self.drums.w > 0 {
            for index in 0..16 {
                if self.drum_cell(index).contains(px, py) {
                    return Hit::Drum {
                        index,
                        note: 36 + index as u8,
                    };
                }
            }
            return Hit::None;
        }
        if self.divisions.contains(px, py) && self.divisions.w > 0 {
            for index in 0..4 {
                if self.division_cell(index).contains(px, py) {
                    return Hit::Division(index);
                }
            }
        }
        Hit::None
    }

    /// When a picker overlay is open, hit-test its cells first.
    pub fn hit_kaoss_picker(
        &self,
        kind: crate::kaoss_ui::KaossPicker,
        px: i32,
        py: i32,
        show_all: bool,
        filter: crate::kaoss_ui::KaossProgramFilter,
    ) -> Hit {
        if matches!(kind, crate::kaoss_ui::KaossPicker::Program) {
            if let Some(hit) = self.hit_kaoss_prog_filter(px, py) {
                return hit;
            }
        }
        let n = crate::kaoss_ui::picker_count(kind, show_all, filter);
        for index in 0..n {
            if crate::kaoss_ui::picker_cell(self.kaoss, kind, index, show_all, filter)
                .contains(px, py)
            {
                return Hit::KaossPicker(index);
            }
        }
        // Tap outside the pad closes the picker.
        Hit::KaossPickerClose
    }

    /// Height of the NOTE/FX/MIDI/ALL chip row on the PROG picker.
    pub const KAOSS_PROG_FILTER_H: i32 = 36;
    /// Hint line under the chips (or alone for non-program pickers).
    pub const KAOSS_PICKER_HINT_H: i32 = 18;

    /// Filter chip strip across the top of the pad when PROG picker is open.
    pub fn kaoss_prog_filter_bar(&self) -> Rect {
        Rect {
            x: self.kaoss.x + 4,
            y: self.kaoss.y + 2,
            w: (self.kaoss.w - 8).max(1),
            h: Self::KAOSS_PROG_FILTER_H,
        }
    }

    pub fn kaoss_prog_filter_chip(&self, index: usize) -> Rect {
        let bar = self.kaoss_prog_filter_bar();
        let n = crate::kaoss_ui::KaossProgramFilter::ALL.len() as i32;
        let cw = (bar.w / n).max(1);
        let i = (index as i32).clamp(0, n - 1);
        Rect {
            x: bar.x + i * cw + 1,
            y: bar.y + 2,
            w: cw - 2,
            h: bar.h - 4,
        }
    }

    pub fn hit_kaoss_prog_filter(&self, px: i32, py: i32) -> Option<Hit> {
        if !self.kaoss_prog_filter_bar().contains(px, py) {
            return None;
        }
        for (i, filter) in crate::kaoss_ui::KaossProgramFilter::ALL.iter().enumerate() {
            if self.kaoss_prog_filter_chip(i).contains(px, py) {
                return Some(Hit::KaossProgFilter(*filter));
            }
        }
        None
    }

    fn hit_pads(&self, px: i32, py: i32) -> Hit {
        if self.pads_play.contains(px, py) {
            return Hit::PadsPlayView;
        }
        if self.pads_edit.contains(px, py) {
            return Hit::PadsEditView;
        }
        if self.pads_clear.w > 0 && self.pads_clear.contains(px, py) {
            return Hit::PadsClearArm;
        }
        if self.pads_trig.w > 0 && self.pads_trig.contains(px, py) {
            return Hit::PadsTrig;
        }
        if self.pads_mode.w > 0 && self.pads_mode.contains(px, py) {
            return Hit::PadsModeArm;
        }
        if self.pads_rec.w > 0 && self.pads_rec.contains(px, py) {
            return Hit::PadsRec;
        }
        if self.pads_vol_down.w > 0 && self.pads_vol_down.contains(px, py) {
            return Hit::PadsVolDown;
        }
        if self.pads_vol_up.w > 0 && self.pads_vol_up.contains(px, py) {
            return Hit::PadsVolUp;
        }
        if self.pads_voice.w > 0 && self.pads_voice.contains(px, py) {
            return Hit::PadsVoice;
        }
        if self.pads_name.w > 0 && self.pads_name.contains(px, py) {
            return Hit::PadsName;
        }
        if self.pads_channel.w > 0 && self.pads_channel.contains(px, py) {
            return Hit::PadsChannel;
        }
        if self.pads_synth.w > 0 && self.pads_synth.contains(px, py) {
            return Hit::PadsSynth;
        }
        if self.pads_out.w > 0 && self.pads_out.contains(px, py) {
            return Hit::PadsOut;
        }
        if self.pads_qnt.contains(px, py) {
            return Hit::ClipQuantize;
        }
        if self.stop_all.contains(px, py) {
            return Hit::StopAllClips;
        }
        for index in 0..16 {
            if self.phrase_cell(index).contains(px, py) {
                return Hit::PhrasePad(index);
            }
        }
        Hit::None
    }

    fn hit_home(&self, px: i32, py: i32, scroll_y: i32) -> Hit {
        // Press is owned by the scroll engine (including over EDIT / tiles);
        // this path remains for layout.hit callers that pass scroll.
        if self.content.contains(px, py) {
            let edit = self.home_edit_btn(scroll_y);
            if edit.intersects(self.content) && edit.contains(px, py) {
                return Hit::HomeEdit;
            }
            let grid = self.home_grid();
            if let Some(index) = grid.index_at(px, py, scroll_y) {
                return Hit::HomeTile(HOME_TILES[index].0);
            }
            return Hit::ScrollArea(crate::scroll::ScrollKind::Home);
        }
        Hit::None
    }

    fn hit_synth(&self, px: i32, py: i32) -> Hit {
        if self.synth_wave_a.contains(px, py) {
            return Hit::SynthWaveA;
        }
        if self.synth_wave_b.contains(px, py) {
            return Hit::SynthWaveB;
        }
        if self.synth_swap.contains(px, py) {
            return Hit::SynthSwap;
        }
        if self.synth_save_as.contains(px, py) {
            return Hit::SynthSaveAs;
        }
        if self.synth_vib.contains(px, py) {
            return Hit::SynthVib;
        }
        if self.synth_oct_down.contains(px, py) {
            return Hit::SynthOctDown;
        }
        if self.synth_oct_up.contains(px, py) {
            return Hit::SynthOctUp;
        }
        for index in 0..Self::SYNTH_SLIDER_COUNT {
            if self.synth_slider_cell(index).contains(px, py) {
                return Hit::SynthSlider(index);
            }
        }
        if let Some(note) = self.synth_keyboard_note_at(px, py) {
            return Hit::SynthKey { note };
        }
        if self.synth_scope_rect().contains(px, py) {
            return Hit::ScopeMode;
        }
        Hit::None
    }

    fn hit_fm(&self, px: i32, py: i32) -> Hit {
        if self.fm_patch_button().contains(px, py) {
            return Hit::FmPatches;
        }
        if self.fm_undo().contains(px, py) {
            return Hit::FmUndo;
        }
        if self.fm_save().contains(px, py) {
            return Hit::FmSave;
        }
        if self.fm_clear().contains(px, py) {
            return Hit::FmClear;
        }
        if self.fm_oct_down().contains(px, py) {
            return Hit::SynthOctDown;
        }
        if self.fm_oct_up().contains(px, py) {
            return Hit::SynthOctUp;
        }
        if self.fm_mono().contains(px, py) {
            return Hit::FmMono;
        }
        if let Some(index) = self.fm_op_hit(px, py) {
            return Hit::FmOp(index);
        }
        if self.fm_graph().contains(px, py) {
            return Hit::FmGraphBg;
        }
        for index in 0..Self::FM_SLIDER_COUNT {
            if self.fm_slider(index).contains(px, py) {
                return Hit::FmSlider(index);
            }
        }
        if let Some(note) = self.synth_keyboard_note_at(px, py) {
            return Hit::SynthKey { note };
        }
        if self.fm_scope().contains(px, py) {
            return Hit::ScopeMode;
        }
        Hit::None
    }

    pub fn hit_fm_patches(&self, px: i32, py: i32, item_count: usize, scroll_y: i32) -> Hit {
        if self.fm_patch_done().contains(px, py) {
            return Hit::FmPatchDone;
        }
        if self.fm_patch_delete().contains(px, py) {
            return Hit::FmPatchDelete;
        }
        let grid = self.fm_patch_grid(item_count);
        if grid.viewport.contains(px, py) {
            return Hit::ScrollArea(crate::scroll::ScrollKind::FmPatches);
        }
        let _ = scroll_y;
        Hit::None
    }

    /// Nearest drawn FM connection under a touch, if any.
    ///
    /// Connections are the operator→operator modulation wires on the FM graph
    /// (same matrix `CLEAR` wipes). Feedback rings use distance from the op
    /// center; directed links sample the same quadratic used when stroking.
    pub fn fm_link_hit(
        &self,
        px: i32,
        py: i32,
        matrix: &[[f32; jambox_core::FM_OP_COUNT]; jambox_core::FM_OP_COUNT],
    ) -> Option<(usize, usize)> {
        const THRESH: f32 = 18.0;
        let r = Self::FM_OP_RADIUS as f32;
        let mut best: Option<(usize, usize)> = None;
        let mut best_d = THRESH * THRESH;
        for src in 0..jambox_core::FM_OP_COUNT {
            for dst in 0..jambox_core::FM_OP_COUNT {
                let amount = matrix[src][dst];
                if amount < 0.04 {
                    continue;
                }
                let d2 = if src == dst {
                    let (cx, cy) = self.fm_op_center(src);
                    let ring = self.fm_feedback_ring_radius(amount);
                    let dx = px as f32 - cx as f32;
                    let dy = py as f32 - cy as f32;
                    let dist = dx.hypot(dy);
                    // Prefer the outer halo — ignore taps on the solid disc body.
                    let inner = r + 2.0;
                    if dist < inner {
                        f32::MAX
                    } else {
                        let gap = (dist - ring).abs();
                        gap * gap
                    }
                } else {
                    let (x0, y0) = self.fm_op_center(src);
                    let (x1, y1) = self.fm_op_center(dst);
                    Self::fm_link_min_dist2(
                        px as f32, py as f32, x0 as f32, y0 as f32, x1 as f32, y1 as f32, r,
                    )
                };
                if d2 < best_d {
                    best_d = d2;
                    best = Some((src, dst));
                }
            }
        }
        best
    }

    fn fm_link_min_dist2(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32, radius: f32) -> f32 {
        let dx = x1 - x0;
        let dy = y1 - y0;
        let len = dx.hypot(dy).max(1.0);
        let ux = dx / len;
        let uy = dy / len;
        let sx = x0 + ux * (radius + 2.0);
        let sy = y0 + uy * (radius + 2.0);
        let ex = x1 - ux * (radius + 4.0);
        let ey = y1 - uy * (radius + 4.0);
        let mx = (sx + ex) * 0.5 - uy * 28.0;
        let my = (sy + ey) * 0.5 + ux * 28.0;
        let steps = ((len * 0.7) as i32).clamp(12, 48);
        let mut best = f32::MAX;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let u = 1.0 - t;
            let x = u * u * sx + 2.0 * u * t * mx + t * t * ex;
            let y = u * u * sy + 2.0 * u * t * my + t * t * ey;
            let ddx = px - x;
            let ddy = py - y;
            best = best.min(ddx * ddx + ddy * ddy);
        }
        best
    }

    pub fn hit_fm_name(&self, px: i32, py: i32) -> Hit {
        if self.fm_name_ok().contains(px, py) {
            return Hit::FmNameOk;
        }
        if self.fm_name_cancel().contains(px, py) {
            return Hit::FmNameCancel;
        }
        for index in 0..fm_name_key_count() {
            if self.fm_name_key(index).contains(px, py) {
                return Hit::FmNameKey(index as u8);
            }
        }
        Hit::None
    }

    fn hit_drums(&self, px: i32, py: i32) -> Hit {
        // Edit drilldown uses a different hit map (callers pass via layout.hit with mode).
        for index in 0..16 {
            if self.kit_pad_cell(index).contains(px, py) {
                let cell = crate::phrases::PHRASE_GRID_CELLS[index];
                let note = self.pad_notes[cell];
                return Hit::Drum { index, note };
            }
        }
        if self.kit_note_repeat.contains(px, py) {
            return Hit::KitNoteRepeat;
        }
        if self.kit_repeat_lock.contains(px, py) {
            return Hit::KitRepeatLock;
        }
        if self.kit_wave.contains(px, py) {
            return Hit::KitWave;
        }
        if self.kit_all.contains(px, py) {
            return Hit::KitAllDrums;
        }
        Hit::None
    }

    pub fn hit_kit_edit(&self, px: i32, py: i32) -> Hit {
        if self.kit_edit_play().contains(px, py) {
            return Hit::KitPlay;
        }
        for index in 0..5 {
            if self.kit_edit_slider(index).contains(px, py) {
                return Hit::KitSlider(index);
            }
        }
        if self.kit_edit_scope().contains(px, py) {
            return Hit::KitPlay;
        }
        Hit::None
    }

    pub fn kit_repeat_lock_row(&self) -> Rect {
        Rect {
            x: 24,
            y: self.content.y + self.content.h - 56,
            w: 752,
            h: 48,
        }
    }

    pub fn hit_kit_repeat(&self, px: i32, py: i32) -> Hit {
        if self.kit_repeat_lock_row().contains(px, py) {
            return Hit::KitRepeatLock;
        }
        for index in 0..crate::model::RepeatDivisionChoice::ALL.len() {
            if self.kit_repeat_choice_cell(index).contains(px, py) {
                return Hit::Division(index);
            }
        }
        Hit::None
    }

    pub fn hit_synth_overlay(&self, px: i32, py: i32, vib_open: bool, morph_open: bool) -> Hit {
        if vib_open {
            return self.hit_synth_vib(px, py);
        }
        if self.synth_pick_done.contains(px, py) {
            return Hit::SynthPickDone;
        }
        if self.synth_pick_save_as.contains(px, py) {
            return Hit::SynthSaveAs;
        }
        if morph_open && self.synth_pick_grid.contains(px, py) {
            return Hit::ScrollArea(crate::scroll::ScrollKind::SynthMorphPick);
        }
        Hit::None
    }

    pub fn hit_synth_picker(&self, px: i32, py: i32, vib_open: bool, morph_open: bool) -> Hit {
        self.hit_synth_overlay(px, py, vib_open, morph_open)
    }

    /// Vibrato menu: WHEEL/ON, DEPTH −/+, RATE −/+, DONE.
    pub fn synth_vib_always(&self) -> Rect {
        Rect {
            x: self.content.x + 16,
            y: self.content.y + 16,
            w: self.content.w - 32,
            h: 72,
        }
    }

    fn synth_vib_pair_row(&self, y_off: i32) -> (Rect, Rect, Rect) {
        let full = Rect {
            x: self.content.x + 16,
            y: self.content.y + y_off,
            w: self.content.w - 32,
            h: 72,
        };
        let third = (full.w - 16) / 3;
        let left = Rect {
            x: full.x,
            y: full.y,
            w: third,
            h: full.h,
        };
        let mid = Rect {
            x: full.x + third + 8,
            y: full.y,
            w: third,
            h: full.h,
        };
        let right = Rect {
            x: full.x + 2 * (third + 8),
            y: full.y,
            w: third,
            h: full.h,
        };
        (left, mid, right)
    }

    pub fn synth_vib_depth_down(&self) -> Rect {
        self.synth_vib_pair_row(108).0
    }

    pub fn synth_vib_depth_label(&self) -> Rect {
        self.synth_vib_pair_row(108).1
    }

    pub fn synth_vib_depth_up(&self) -> Rect {
        self.synth_vib_pair_row(108).2
    }

    pub fn synth_vib_rate_down(&self) -> Rect {
        self.synth_vib_pair_row(200).0
    }

    pub fn synth_vib_rate_label(&self) -> Rect {
        self.synth_vib_pair_row(200).1
    }

    pub fn synth_vib_rate_up(&self) -> Rect {
        self.synth_vib_pair_row(200).2
    }

    pub fn hit_synth_vib(&self, px: i32, py: i32) -> Hit {
        if self.synth_vib_always().contains(px, py) {
            return Hit::SynthVibAlways;
        }
        if self.synth_vib_depth_down().contains(px, py) {
            return Hit::SynthVibDepthDown;
        }
        if self.synth_vib_depth_up().contains(px, py) {
            return Hit::SynthVibDepthUp;
        }
        if self.synth_vib_rate_down().contains(px, py) {
            return Hit::SynthVibRateDown;
        }
        if self.synth_vib_rate_up().contains(px, py) {
            return Hit::SynthVibRateUp;
        }
        if self.synth_pick_done.contains(px, py) {
            return Hit::SynthPickDone;
        }
        Hit::None
    }

    pub fn synth_voice_grid(&self, item_count: usize) -> crate::scroll::GridScroll {
        crate::scroll::GridScroll {
            cols: if item_count > 8 { 4 } else { 3 },
            cell_h: 52,
            item_count,
            viewport: self.synth_pick_grid,
            top_inset: 0,
        }
    }

    pub fn kaoss_picker_grid(
        &self,
        kind: crate::kaoss_ui::KaossPicker,
        item_count: usize,
        show_all: bool,
    ) -> crate::scroll::GridScroll {
        let cols = match kind {
            crate::kaoss_ui::KaossPicker::Key
            | crate::kaoss_ui::KaossPicker::Octave
            | crate::kaoss_ui::KaossPicker::Gate => 4,
            crate::kaoss_ui::KaossPicker::Program => 3,
            crate::kaoss_ui::KaossPicker::Scale => 4,
        };
        let _ = show_all;
        let mut viewport = self.kaoss;
        // Program picker: filter chips + hint. Other pickers: hint only.
        let top = if matches!(kind, crate::kaoss_ui::KaossPicker::Program) {
            Self::KAOSS_PROG_FILTER_H + Self::KAOSS_PICKER_HINT_H + 4
        } else {
            22
        };
        viewport.y += top;
        viewport.h = (viewport.h - top).max(1);
        crate::scroll::GridScroll {
            cols,
            cell_h: 52,
            item_count,
            viewport,
            top_inset: 0,
        }
    }

    pub fn song_list_scroll(&self, item_count: usize) -> crate::scroll::ListScroll {
        crate::scroll::ListScroll {
            row_h: self.song_row_step(),
            item_count,
            visible_rows: self.song_visible_rows(),
        }
    }

    pub fn song_row_step(&self) -> i32 {
        56
    }

    pub fn song_visible_rows(&self) -> usize {
        let inner = (self.song_list.h - 8).max(self.song_row_step());
        (inner / self.song_row_step()).max(1) as usize
    }

    pub fn song_viz_close() -> Rect {
        Rect {
            x: SCREEN_W - 108,
            y: 8,
            w: 96,
            h: 40,
        }
    }

    pub fn song_viz_play() -> Rect {
        Rect {
            x: SCREEN_W - 300,
            y: 8,
            w: 88,
            h: 40,
        }
    }

    pub fn song_viz_stop() -> Rect {
        Rect {
            x: SCREEN_W - 204,
            y: 8,
            w: 88,
            h: 40,
        }
    }

    pub fn song_viz_title() -> Rect {
        Rect {
            x: 16,
            y: 8,
            w: SCREEN_W - 328,
            h: 40,
        }
    }

    pub fn song_viz_overview() -> Rect {
        Rect {
            x: 8,
            y: 54,
            w: SCREEN_W - 16,
            h: 20,
        }
    }

    pub fn song_viz_keys_h() -> i32 {
        58
    }

    pub fn song_viz_keyboard() -> Rect {
        Rect {
            x: 8,
            y: SCREEN_H - 8 - Self::song_viz_keys_h(),
            w: SCREEN_W - 16,
            h: Self::song_viz_keys_h(),
        }
    }

    /// Horizontal DAW roll viewport (SEQ / clip editing). Not the falling-notes stage.
    pub fn piano_roll_viewport() -> Rect {
        Rect {
            x: 8,
            y: 82,
            w: SCREEN_W - 16,
            h: SCREEN_H - 90,
        }
    }

    pub fn song_viz_fall(drum_cols: usize) -> Rect {
        let keys = Self::song_viz_keyboard();
        let drums = Self::song_viz_drums(drum_cols);
        let x = if drums.w > 0 {
            drums.x + drums.w + 4
        } else {
            8
        };
        Rect {
            x,
            y: 78,
            w: keys.x + keys.w - x,
            h: keys.y - 4 - 78,
        }
    }

    pub fn song_viz_piano(drum_cols: usize) -> Rect {
        let keys = Self::song_viz_keyboard();
        let drums = Self::song_viz_drum_pads(drum_cols);
        if drums.w <= 0 {
            return keys;
        }
        Rect {
            x: drums.x + drums.w + 4,
            y: keys.y,
            w: keys.x + keys.w - (drums.x + drums.w + 4),
            h: keys.h,
        }
    }

    pub fn song_viz_drums(drum_cols: usize) -> Rect {
        if drum_cols == 0 {
            return Rect {
                x: 8,
                y: 78,
                w: 0,
                h: 0,
            };
        }
        let keys = Self::song_viz_keyboard();
        let w = (8 + drum_cols as i32 * 22).min(200);
        Rect {
            x: 8,
            y: 78,
            w,
            h: keys.y - 4 - 78,
        }
    }

    pub fn song_viz_drum_pads(drum_cols: usize) -> Rect {
        let lane = Self::song_viz_drums(drum_cols);
        if lane.w <= 0 {
            return lane;
        }
        let keys = Self::song_viz_keyboard();
        Rect {
            x: lane.x,
            y: keys.y,
            w: lane.w,
            h: keys.h,
        }
    }

    pub fn log_list_scroll(&self, item_count: usize) -> crate::scroll::ListScroll {
        crate::scroll::ListScroll {
            row_h: 18,
            item_count,
            visible_rows: 10,
        }
    }

    pub fn synth_pick_cell(&self, index: usize, scroll_y: i32, item_count: usize) -> Rect {
        self.synth_voice_grid(item_count).cell_rect(index, scroll_y)
    }

    pub fn preset_cell(&self, index: usize) -> Rect {
        let col = (index % 4) as i32;
        let row = (index / 4) as i32;
        let gw = self.preset_grid.w / 4;
        let gh = self.preset_grid.h / 2;
        Rect {
            x: self.preset_grid.x + col * gw + 4,
            y: self.preset_grid.y + row * gh + 4,
            w: gw - 8,
            h: gh - 8,
        }
    }

    pub fn song_row(&self, index: usize) -> Rect {
        let step = self.song_row_step();
        Rect {
            x: self.song_list.x + 4,
            y: self.song_list.y + 4 + (index as i32) * step,
            w: self.song_list.w - 8,
            h: step - 4,
        }
    }

    pub const LIBRARY_GRID_H: i32 = 112;
    /// Reserved strip under list rows: `[<]` `[>]` and the copy/eject progress panel.
    pub const LIBRARY_PAGE_BAR_H: i32 = 64;
    /// ARTIST / TITLE / LENGTH / STATUS column titles above the rows.
    pub const LIBRARY_HEADER_H: i32 = 22;
    const LIBRARY_PAGE_BTN_W: i32 = 72;

    pub fn library_list_rect(&self) -> Rect {
        let content_h = SCREEN_H - HUD_H - NAV_H;
        let grid_block = Self::LIBRARY_GRID_H + 16;
        Rect {
            x: 16,
            y: HUD_H + 8,
            w: SCREEN_W - 32,
            h: (content_h - grid_block - 16).max(120),
        }
    }

    pub fn library_row_step(&self) -> i32 {
        40
    }

    pub fn library_visible_rows(&self) -> usize {
        let list = self.library_list_rect();
        // Leave the page-bar strip empty so rows don't jump when `[<]`/`[>]` appear.
        let inner = (list.h - 8 - Self::LIBRARY_HEADER_H - Self::LIBRARY_PAGE_BAR_H)
            .max(self.library_row_step());
        (inner / self.library_row_step()).max(1) as usize
    }

    pub fn library_list_scroll(&self, item_count: usize) -> crate::scroll::ListScroll {
        crate::scroll::ListScroll {
            row_h: self.library_row_step(),
            item_count,
            visible_rows: self.library_visible_rows(),
        }
    }

    pub fn library_row(&self, index: usize) -> Rect {
        let list = self.library_list_rect();
        let step = self.library_row_step();
        Rect {
            x: list.x + 4,
            y: list.y + 4 + Self::LIBRARY_HEADER_H + (index as i32) * step,
            w: list.w - 8,
            h: step - 4,
        }
    }

    pub fn library_header_rect(&self) -> Rect {
        let list = self.library_list_rect();
        Rect {
            x: list.x + 4,
            y: list.y + 2,
            w: list.w - 8,
            h: Self::LIBRARY_HEADER_H - 2,
        }
    }

    /// Column `col` of a row (or of [`Self::library_header_rect`]).
    pub fn library_col(&self, row: Rect, col: LibraryColumn) -> Rect {
        const PAD: i32 = 6;
        const GAP: i32 = 8;
        const ARTIST_W: i32 = 196;
        const LENGTH_W: i32 = 88;
        const STATUS_W: i32 = 104;
        let title_w = row.w - 2 * PAD - ARTIST_W - LENGTH_W - STATUS_W - 3 * GAP;
        let (x, w) = match col {
            LibraryColumn::Artist => (PAD, ARTIST_W),
            LibraryColumn::Title => (PAD + ARTIST_W + GAP, title_w),
            LibraryColumn::Length => (PAD + ARTIST_W + GAP + title_w + GAP, LENGTH_W),
            LibraryColumn::Status => (row.w - PAD - STATUS_W, STATUS_W),
        };
        Rect {
            x: row.x + x,
            y: row.y,
            w,
            h: row.h,
        }
    }

    /// Copy / eject panel between `[<]` and `[>]`.
    pub fn library_transfer_rect(&self) -> Rect {
        let prev = self.library_page_prev_btn();
        let next = self.library_page_next_btn();
        Rect {
            x: prev.x + prev.w + 8,
            y: prev.y,
            w: next.x - 8 - (prev.x + prev.w + 8),
            h: prev.h,
        }
    }

    const LIBRARY_WARN_W: i32 = 216;

    pub fn library_transfer_headline(&self) -> Rect {
        let r = self.library_transfer_rect();
        Rect {
            x: r.x,
            y: r.y,
            w: r.w - Self::LIBRARY_WARN_W - 8,
            h: 18,
        }
    }

    /// "DO NOT REMOVE USB".
    pub fn library_transfer_warning(&self) -> Rect {
        let r = self.library_transfer_rect();
        Rect {
            x: r.x + r.w - Self::LIBRARY_WARN_W,
            y: r.y,
            w: Self::LIBRARY_WARN_W,
            h: 18,
        }
    }

    /// Bar 0 = this file, 1 = whole job; label sits left of the bar.
    pub fn library_transfer_bar_label(&self, bar: usize) -> Rect {
        let r = self.library_transfer_rect();
        Rect {
            x: r.x,
            y: r.y + 20 + bar as i32 * 18,
            w: 56,
            h: 16,
        }
    }

    pub fn library_transfer_bar(&self, bar: usize) -> Rect {
        let r = self.library_transfer_rect();
        let label = self.library_transfer_bar_label(bar);
        Rect {
            x: label.x + label.w + 4,
            y: label.y + 3,
            w: r.x + r.w - (label.x + label.w + 4),
            h: 10,
        }
    }

    /// `[<]` / `[>]` sit in the dead space under the rows (inside the list rect).
    pub fn library_page_prev_btn(&self) -> Rect {
        let list = self.library_list_rect();
        let h = Self::LIBRARY_PAGE_BAR_H - 8;
        let y = list.y + list.h - Self::LIBRARY_PAGE_BAR_H + 4;
        let w = Self::LIBRARY_PAGE_BTN_W;
        Rect {
            x: list.x + 8,
            y,
            w,
            h,
        }
    }

    pub fn library_page_next_btn(&self) -> Rect {
        let list = self.library_list_rect();
        let h = Self::LIBRARY_PAGE_BAR_H - 8;
        let y = list.y + list.h - Self::LIBRARY_PAGE_BAR_H + 4;
        let w = Self::LIBRARY_PAGE_BTN_W;
        Rect {
            x: list.x + list.w - 8 - w,
            y,
            w,
            h,
        }
    }

    /// 2×4 grid, index 0–3 top row (MPK pads 5–8 / notes 40–43), 4–7 bottom (pads 1–4 / 36–39).
    pub fn library_btn_cell(&self, index: usize) -> Rect {
        let list = self.library_list_rect();
        let grid_y = list.y + list.h + 8;
        let grid_w = SCREEN_W - 32;
        let col = (index % 4) as i32;
        let row = (index / 4) as i32;
        let cw = grid_w / 4;
        let rh = Self::LIBRARY_GRID_H / 2;
        Rect {
            x: 16 + col * cw + 4,
            y: grid_y + row * rh + 4,
            w: cw - 8,
            h: rh - 8,
        }
    }

    pub fn hit_library(&self, px: i32, py: i32) -> Hit {
        for index in 0..8 {
            if self.library_btn_cell(index).contains(px, py) {
                return Hit::LibraryBtn(index);
            }
        }
        for row in 0..self.library_visible_rows() {
            if self.library_row(row).contains(px, py) {
                return Hit::LibraryRow(row);
            }
        }
        Hit::None
    }

    pub const DJ_SLIDER_COUNT: usize = 8;
    pub const DJ_GRID_H: i32 = 112;
    const DJ_TOP: i32 = HUD_H + 4;
    const DJ_DECK_H: i32 = 84;
    const DJ_LOAD_W: i32 = 84;
    const DJ_SLIDER_H: i32 = 44;

    fn dj_grid_top() -> i32 {
        SCREEN_H - 8 - Self::DJ_GRID_H
    }

    fn dj_slider_top() -> i32 {
        Self::dj_grid_top() - 8 - 2 * Self::DJ_SLIDER_H - 4
    }

    /// Deck strip: 0 = A on top, 1 = B below it.
    pub fn dj_deck_strip(&self, deck: usize) -> Rect {
        Rect {
            x: 16,
            y: Self::DJ_TOP + deck.min(1) as i32 * (Self::DJ_DECK_H + 4),
            w: SCREEN_W - 32,
            h: Self::DJ_DECK_H,
        }
    }

    pub fn dj_load_btn(&self, deck: usize) -> Rect {
        let strip = self.dj_deck_strip(deck);
        Rect {
            w: Self::DJ_LOAD_W,
            ..strip
        }
    }

    fn dj_info_area(&self, deck: usize) -> Rect {
        let strip = self.dj_deck_strip(deck);
        let x = strip.x + Self::DJ_LOAD_W + 8;
        Rect {
            x,
            y: strip.y,
            w: strip.x + strip.w - x,
            h: strip.h,
        }
    }

    pub fn dj_title_rect(&self, deck: usize) -> Rect {
        let area = self.dj_info_area(deck);
        Rect {
            x: area.x,
            y: area.y + 2,
            w: area.w - Self::dj_bpm_w() - Self::DJ_TEMPO_W - 16,
            h: 20,
        }
    }

    /// Current BPM with the track's own in brackets: "120.0 (107.0)".
    const fn dj_bpm_w() -> i32 {
        176
    }

    /// TEMPO % ("+12.1%"), between the title and the BPM.
    const DJ_TEMPO_W: i32 = 92;

    pub fn dj_tempo_rect(&self, deck: usize) -> Rect {
        let bpm = self.dj_bpm_rect(deck);
        Rect {
            x: bpm.x - 8 - Self::DJ_TEMPO_W,
            w: Self::DJ_TEMPO_W,
            ..bpm
        }
    }

    pub fn dj_bpm_rect(&self, deck: usize) -> Rect {
        let area = self.dj_info_area(deck);
        Rect {
            x: area.x + area.w - Self::dj_bpm_w(),
            y: area.y + 2,
            w: Self::dj_bpm_w(),
            h: 20,
        }
    }

    pub fn dj_overview_rect(&self, deck: usize) -> Rect {
        let area = self.dj_info_area(deck);
        Rect {
            x: area.x,
            y: area.y + 26,
            w: area.w,
            h: 30,
        }
    }

    /// Touch zone for drag-to-scrub: the overview plus the gaps above and below
    /// it, so a 30 px waveform is still easy to grab.
    pub fn dj_scrub_zone(&self, deck: usize) -> Rect {
        let o = self.dj_overview_rect(deck);
        let title = self.dj_title_rect(deck);
        let line = self.dj_bottom_line(deck);
        let top = title.y + title.h + 1;
        Rect {
            x: o.x,
            y: top,
            w: o.w,
            h: line.y - 1 - top,
        }
    }

    /// Track position (0..1) under `px` on a deck's overview.
    pub fn dj_scrub_pos(&self, deck: usize, px: i32) -> f32 {
        let o = self.dj_overview_rect(deck);
        ((px - o.x) as f32 / o.w.max(1) as f32).clamp(0.0, 1.0)
    }

    fn dj_bottom_line(&self, deck: usize) -> Rect {
        let area = self.dj_info_area(deck);
        Rect {
            x: area.x,
            y: area.y + 60,
            w: area.w,
            h: 22,
        }
    }

    /// Phase display: one box per beat of the bar.
    pub fn dj_beat_cell(&self, deck: usize, beat: usize) -> Rect {
        let line = self.dj_bottom_line(deck);
        Rect {
            x: line.x + beat as i32 * 26,
            y: line.y + 2,
            w: 22,
            h: line.h - 4,
        }
    }

    pub fn dj_time_rect(&self, deck: usize) -> Rect {
        let line = self.dj_bottom_line(deck);
        let x = self.dj_beat_cell(deck, 3).x + 22 + 12;
        Rect {
            x,
            y: line.y,
            w: self.dj_loop_chip(deck).x - 8 - x,
            h: line.h,
        }
    }

    pub fn dj_loop_chip(&self, deck: usize) -> Rect {
        let line = self.dj_bottom_line(deck);
        Rect {
            x: line.x + line.w - 128,
            y: line.y,
            w: 128,
            h: line.h,
        }
    }

    /// 2 rows × 4, in MPK knob order (K1–K4 top, K5–K8 bottom).
    pub fn dj_slider(&self, index: usize) -> Rect {
        let col = (index % 4) as i32;
        let row = (index / 4).min(1) as i32;
        let cw = (SCREEN_W - 32) / 4;
        Rect {
            x: 16 + col * cw + 2,
            y: Self::dj_slider_top() + row * (Self::DJ_SLIDER_H + 4),
            w: cw - 4,
            h: Self::DJ_SLIDER_H,
        }
    }

    /// Same geometry and order as [`Self::library_btn_cell`]: 0–3 top row
    /// (pads 5–8, deck A), 4–7 bottom row (pads 1–4, deck B).
    pub fn dj_pad_cell(&self, index: usize) -> Rect {
        let col = (index % 4) as i32;
        let row = (index / 4).min(1) as i32;
        let cw = (SCREEN_W - 32) / 4;
        let rh = Self::DJ_GRID_H / 2;
        Rect {
            x: 16 + col * cw + 4,
            y: Self::dj_grid_top() + row * rh + 4,
            w: cw - 8,
            h: rh - 8,
        }
    }

    /// Track picker: covers both decks and the sliders; the pad grid stays live.
    pub fn dj_picker_rect(&self) -> Rect {
        let top = Self::DJ_TOP;
        Rect {
            x: 16,
            y: top,
            w: SCREEN_W - 32,
            h: Self::dj_grid_top() - 4 - top,
        }
    }

    pub fn dj_picker_title(&self) -> Rect {
        let r = self.dj_picker_rect();
        Rect {
            x: r.x + 8,
            y: r.y + 4,
            w: self.dj_picker_cancel().x - 8 - (r.x + 8),
            h: 32,
        }
    }

    pub fn dj_picker_cancel(&self) -> Rect {
        let r = self.dj_picker_rect();
        Rect {
            x: r.x + r.w - 4 - 132,
            y: r.y + 4,
            w: 132,
            h: 32,
        }
    }

    const DJ_PICKER_ROW_STEP: i32 = 46;
    const DJ_PICKER_SIDE_W: i32 = 96;

    fn dj_picker_list_top(&self) -> i32 {
        self.dj_picker_rect().y + 40
    }

    pub fn dj_picker_visible_rows(&self) -> usize {
        let r = self.dj_picker_rect();
        let h = r.y + r.h - 4 - self.dj_picker_list_top();
        (h / Self::DJ_PICKER_ROW_STEP).max(1) as usize
    }

    pub fn dj_picker_row(&self, row: usize) -> Rect {
        let r = self.dj_picker_rect();
        Rect {
            x: r.x + 4,
            y: self.dj_picker_list_top() + row as i32 * Self::DJ_PICKER_ROW_STEP,
            w: r.w - 12 - Self::DJ_PICKER_SIDE_W,
            h: Self::DJ_PICKER_ROW_STEP - 4,
        }
    }

    fn dj_picker_side(&self, lower: bool) -> Rect {
        let r = self.dj_picker_rect();
        let top = self.dj_picker_list_top();
        let h = (r.y + r.h - 4 - top - 4) / 2;
        Rect {
            x: r.x + r.w - 4 - Self::DJ_PICKER_SIDE_W,
            y: top + if lower { h + 4 } else { 0 },
            w: Self::DJ_PICKER_SIDE_W,
            h,
        }
    }

    pub fn dj_picker_up(&self) -> Rect {
        self.dj_picker_side(false)
    }

    pub fn dj_picker_down(&self) -> Rect {
        self.dj_picker_side(true)
    }

    pub fn hit_dj(&self, px: i32, py: i32) -> Hit {
        for index in 0..8 {
            if self.dj_pad_cell(index).contains(px, py) {
                return Hit::DjPad(index);
            }
        }
        for index in 0..Self::DJ_SLIDER_COUNT {
            if self.dj_slider(index).contains(px, py) {
                return Hit::DjSlider(index);
            }
        }
        for deck in 0..2 {
            if self.dj_load_btn(deck).contains(px, py) {
                return Hit::DjLoad(deck as u8);
            }
            if self.dj_loop_chip(deck).contains(px, py) {
                return Hit::DjLoopChip(deck as u8);
            }
            if self.dj_scrub_zone(deck).contains(px, py) {
                return Hit::DjScrub(deck as u8);
            }
        }
        Hit::None
    }

    /// Hits while the picker is open: list controls, else the live pad grid.
    pub fn hit_dj_picker(&self, px: i32, py: i32) -> Hit {
        if self.dj_picker_cancel().contains(px, py) {
            return Hit::DjPickerCancel;
        }
        if self.dj_picker_up().contains(px, py) {
            return Hit::DjPickerUp;
        }
        if self.dj_picker_down().contains(px, py) {
            return Hit::DjPickerDown;
        }
        for row in 0..self.dj_picker_visible_rows() {
            if self.dj_picker_row(row).contains(px, py) {
                return Hit::DjPickerRow(row);
            }
        }
        if self.dj_picker_rect().contains(px, py) {
            return Hit::None;
        }
        self.hit_dj(px, py)
    }

    fn hit_presets(&self, px: i32, py: i32) -> Hit {
        if self.preset_save.contains(px, py) {
            return Hit::PresetSave;
        }
        if self.preset_load.contains(px, py) {
            return Hit::PresetLoad;
        }
        if self.preset_delete.contains(px, py) {
            return Hit::PresetDelete;
        }
        if self.preset_factory.contains(px, py) {
            return Hit::PresetFactory;
        }
        for index in 0..8 {
            if self.preset_cell(index).contains(px, py) {
                return Hit::PresetSlot(index);
            }
        }
        Hit::None
    }

    fn hit_songs(&self, px: i32, py: i32) -> Hit {
        if self.song_play.contains(px, py) {
            return Hit::SongPlay;
        }
        if self.song_stop.contains(px, py) {
            return Hit::SongStop;
        }
        if self.song_loop.contains(px, py) {
            return Hit::SongLoop;
        }
        if self.song_delete.contains(px, py) {
            return Hit::SongDelete;
        }
        if self.song_bpm_up.contains(px, py) {
            return Hit::SongBpmUp;
        }
        if self.song_bpm_down.contains(px, py) {
            return Hit::SongBpmDown;
        }
        if self.song_viz.contains(px, py) {
            return Hit::SongViz;
        }
        if self.song_save_seq.contains(px, py) {
            return Hit::SongSaveSeq;
        }
        if self.song_out.contains(px, py) {
            return Hit::SongOut;
        }
        for index in 0..self.song_visible_rows() {
            if self.song_row(index).contains(px, py) {
                return Hit::SongRow(index);
            }
        }
        Hit::None
    }

    pub fn hit_song_viz(px: i32, py: i32) -> Hit {
        if Self::song_viz_close().contains(px, py) {
            return Hit::SongVizClose;
        }
        if Self::song_viz_play().contains(px, py) {
            return Hit::SongPlay;
        }
        if Self::song_viz_stop().contains(px, py) {
            return Hit::SongStop;
        }
        Hit::None
    }

    pub const MAP_PORT_ROWS: usize = 5;

    pub fn map_channel_done(&self) -> Rect {
        Rect {
            x: 16,
            y: HUD_H + 8,
            w: 148,
            h: 40,
        }
    }

    pub fn map_channel_clear(&self) -> Rect {
        Rect {
            x: 172,
            y: HUD_H + 8,
            w: 148,
            h: 40,
        }
    }

    pub fn map_channel_grid(&self) -> Rect {
        Rect {
            x: 12,
            y: HUD_H + 56,
            w: SCREEN_W - 24,
            h: SCREEN_H - HUD_H - 64,
        }
    }

    pub fn map_channel_cell(&self, index: usize) -> Rect {
        let col = (index % 4) as i32;
        let row = (index / 4) as i32;
        let grid = self.map_channel_grid();
        let gw = grid.w / 4;
        let gh = grid.h / 4;
        Rect {
            x: grid.x + col * gw + 4,
            y: grid.y + row * gh + 4,
            w: gw - 8,
            h: gh - 8,
        }
    }

    fn hit_map_channels(&self, px: i32, py: i32) -> Hit {
        if self.map_channel_done().contains(px, py) {
            return Hit::MapChannelDone;
        }
        if self.map_channel_clear().contains(px, py) {
            return Hit::MapChannelClear;
        }
        for index in 0..16 {
            if self.map_channel_cell(index).contains(px, py) {
                return Hit::MapChannel(index as u8);
            }
        }
        Hit::None
    }

    pub fn map_in_row(&self, index: usize) -> Rect {
        Rect {
            x: 16,
            y: HUD_H + 190 + (index as i32) * 36,
            w: 384,
            h: 34,
        }
    }

    pub fn map_out_row(&self, index: usize) -> Rect {
        Rect {
            x: 408,
            y: HUD_H + 190 + (index as i32) * 36,
            w: 376,
            h: 34,
        }
    }

    fn hit_map(&self, px: i32, py: i32) -> Hit {
        if self.map_in.contains(px, py) {
            return Hit::MapIn;
        }
        if self.map_out.contains(px, py) {
            return Hit::MapOut;
        }
        if self.map_test.contains(px, py) {
            return Hit::MapTest;
        }
        if self.map_thru_on.contains(px, py) {
            return Hit::MapThruOn;
        }
        if self.map_thru_off.contains(px, py) {
            return Hit::MapThruOff;
        }
        if self.map_refresh.contains(px, py) {
            return Hit::MapRefresh;
        }
        for index in 0..Self::MAP_PORT_ROWS {
            if self.map_in_row(index).contains(px, py) {
                return Hit::MapInRow(index);
            }
            if self.map_out_row(index).contains(px, py) {
                return Hit::MapOutRow(index);
            }
        }
        Hit::None
    }

    fn hit_chords(&self, px: i32, py: i32) -> Hit {
        if self.chords_tool(0).contains(px, py) {
            return Hit::ChordsOut;
        }
        if self.chords_tool(1).contains(px, py) {
            return Hit::ChordsHold;
        }
        if self.chords_tool(2).contains(px, py) {
            return Hit::ChordsKey;
        }
        if self.chords_tool(3).contains(px, py) {
            return Hit::ChordsChanges;
        }
        if self.chords_tool(4).contains(px, py) {
            return Hit::ChordsArm;
        }
        if self.chords_oct_down().contains(px, py) {
            return Hit::ChordsOctDown;
        }
        if self.chords_oct_up().contains(px, py) {
            return Hit::ChordsOctUp;
        }
        for slot in 0..8 {
            if self.chords_palette_slot(slot).contains(px, py) {
                return Hit::ChordsPalette { slot };
            }
        }
        // Octave label and other STRUM chrome have no tap action — they stay
        // in the plate so a left→right swipe can start on the header.
        if self.chords_strum.contains(px, py) {
            let y = self.chords_strum_touch(px);
            return Hit::ChordsStrum { y };
        }
        for row in 0..3 {
            for col in 0..12 {
                if self.chords_button(col, row).contains(px, py) {
                    return Hit::ChordsButton { col, row };
                }
            }
        }
        Hit::None
    }

    fn hit_arp(&self, px: i32, py: i32) -> Hit {
        for i in 0..6 {
            if self.arp_order(i).contains(px, py) {
                return Hit::ArpOrder(i);
            }
        }
        if self.arp_tool(0).contains(px, py) {
            return Hit::ArpLatch;
        }
        if self.arp_tool(1).contains(px, py) {
            return Hit::ArpFeedOutside;
        }
        if self.arp_tool(2).contains(px, py) {
            return Hit::ArpDivision;
        }
        if self.arp_tool(3).contains(px, py) {
            return Hit::ArpOctDown;
        }
        if self.arp_tool(4).contains(px, py) {
            return Hit::ArpOctUp;
        }
        if self.arp_tool(5).contains(px, py) {
            return Hit::ArpOctUp;
        }
        if self.arp_tool(6).contains(px, py) {
            return Hit::ArpGate;
        }
        if self.arp_tool(7).contains(px, py) {
            return Hit::ArpOut;
        }
        for i in 0..16 {
            if self.arp_step(i, 16).contains(px, py) {
                return Hit::ArpStep(i);
            }
        }
        if self.arp_edit(0).contains(px, py) {
            return Hit::ArpIntervalDown;
        }
        if self.arp_edit(1).contains(px, py) {
            return Hit::ArpIntervalUp;
        }
        if self.arp_edit(2).contains(px, py) {
            return Hit::ArpAdd;
        }
        if self.arp_edit(3).contains(px, py) {
            return Hit::ArpDel;
        }
        if self.show_on_screen_keys {
            if self.arp_edit(4).contains(px, py) {
                return Hit::ArpKeyOctDown;
            }
            if self.arp_edit(5).contains(px, py) {
                return Hit::ArpKeyOctUp;
            }
            if let Some(note) = self.arp_keyboard_note_at(px, py) {
                return Hit::SynthKey { note };
            }
        }
        Hit::None
    }

    /// Height of the stacked insert rows (mix trims live on MIX, not here).
    fn settings_fx_insert_block_h(&self) -> i32 {
        self.settings_fx.h - 8
    }

    fn settings_fx_insert_cell(&self, index: usize) -> Rect {
        let index = (index % Self::FX_INSERT_COUNT) as i32;
        let area = self.settings_fx;
        let rows = Self::FX_INSERT_COUNT as i32;
        let block_h = self.settings_fx_insert_block_h();
        let row_h = block_h / rows;
        Rect {
            x: area.x,
            y: area.y + 4 + index * row_h,
            w: area.w,
            h: row_h,
        }
    }

    /// Thick insert row (DRIVE … PHASER). Leaves a right gutter for EDIT.
    pub fn settings_fx_slider(&self, index: usize) -> Rect {
        let cell = self.settings_fx_insert_cell(index % Self::FX_INSERT_COUNT);
        Rect {
            x: cell.x,
            y: cell.y + 2,
            w: (cell.w - Self::EFFECTS_EDIT_W - 8).max(40),
            h: (cell.h - 4).max(8),
        }
    }

    /// Per-insert EDIT button to the right of the wet slider.
    pub fn effects_edit_btn(&self, index: usize) -> Rect {
        let cell = self.settings_fx_insert_cell(index % Self::FX_INSERT_COUNT);
        Rect {
            x: cell.x + cell.w - Self::EFFECTS_EDIT_W,
            y: cell.y + 2,
            w: Self::EFFECTS_EDIT_W - 4,
            h: (cell.h - 4).max(8),
        }
    }

    /// Secondary-param track inside the EFFECTS edit sheet (`param_index` 0..n).
    pub fn effects_detail_slider(&self, param_index: usize) -> Rect {
        let top = HUD_H + 72;
        let row_h = 64;
        Rect {
            x: 24,
            y: top + (param_index as i32) * row_h,
            w: SCREEN_W - 48,
            h: 48,
        }
    }

    pub fn effects_edit_close(&self) -> Rect {
        Rect {
            x: SCREEN_W - 24 - 160,
            y: SCREEN_H - 64,
            w: 160,
            h: 48,
        }
    }

    pub fn punch_tool(&self, index: i32) -> Rect {
        let w = 92;
        let gap = 5;
        // FX page is punch-only — tools span the full content width.
        Rect {
            x: 16 + index * (w + gap),
            y: HUD_H + 8,
            w,
            h: 40,
        }
    }

    pub fn punch_clear(&self) -> Rect {
        self.punch_tool(4)
    }

    pub fn punch_lock(&self) -> Rect {
        self.punch_tool(0)
    }

    pub fn punch_source(&self) -> Rect {
        self.punch_tool(1)
    }

    pub fn punch_pads(&self) -> Rect {
        self.punch_tool(2)
    }

    pub fn punch_set(&self) -> Rect {
        self.punch_tool(3)
    }

    pub fn punch_prio(&self) -> Rect {
        Rect {
            x: 40,
            y: HUD_H + 130,
            w: 220,
            h: 72,
        }
    }

    pub fn punch_rpt_mode(&self) -> Rect {
        Rect {
            x: 280,
            y: HUD_H + 130,
            w: 220,
            h: 72,
        }
    }

    pub fn punch_grid_mode(&self) -> Rect {
        Rect {
            x: 520,
            y: HUD_H + 130,
            w: 220,
            h: 72,
        }
    }

    pub fn punch_aftertouch(&self) -> Rect {
        Rect {
            x: 40,
            y: HUD_H + 230,
            w: 220,
            h: 56,
        }
    }

    pub fn punch_dry(&self) -> Rect {
        Rect {
            x: 280,
            y: HUD_H + 230,
            w: 160,
            h: 56,
        }
    }

    pub fn punch_settings_close(&self) -> Rect {
        Rect {
            x: 460,
            y: HUD_H + 230,
            w: 160,
            h: 56,
        }
    }

    pub fn punch_pad_cell(&self, index: usize) -> Rect {
        let i = (index % Self::PUNCH_PAD_COUNT) as i32;
        let col = i % 4;
        let row = i / 4;
        // Full-width punch grid (insert rack lives on EFFECTS now).
        let left = 16;
        let top = HUD_H + 60;
        let area_w = SCREEN_W - 16 - left;
        let area_h = 340;
        let cw = area_w / 4;
        let rh = area_h / 2;
        Rect {
            x: left + col * cw + 4,
            y: top + row * rh + 4,
            w: cw - 8,
            h: rh - 8,
        }
    }

    /// Slider track inside a punch pad, below the pad title. Fill, grid
    /// dividers, band labels and touch input all use this one rect, so what is
    /// drawn is exactly what is selected.
    pub fn punch_pad_track(&self, index: usize) -> Rect {
        let cell = self.punch_pad_cell(index);
        Rect {
            x: cell.x + 6,
            y: cell.y + 22,
            w: cell.w - 12,
            h: cell.h - 28,
        }
    }

    /// Screen Y (top = amount 1, bottom = amount 0) for a punch amount.
    pub fn punch_y_for_amount(&self, index: usize, amount: f32) -> f32 {
        let track = self.punch_pad_track(index);
        track.y as f32 + track.h as f32 * (1.0 - amount.clamp(0.0, 1.0))
    }

    /// Punch amount for a touch at pixel row `py` (sampled at the pixel center).
    pub fn punch_amount_at(&self, index: usize, py: i32) -> f32 {
        let track = self.punch_pad_track(index);
        let t = (py as f32 + 0.5 - track.y as f32) / track.h.max(1) as f32;
        (1.0 - t).clamp(0.0, 1.0)
    }

    fn hit_settings(&self, px: i32, py: i32) -> Hit {
        if self.settings_panic.contains(px, py) {
            return Hit::SettingsPanic;
        }
        if self.settings_all_off.contains(px, py) {
            return Hit::SettingsAllOff;
        }
        if self.settings_audio.contains(px, py) {
            return Hit::SettingsAudio;
        }
        if self.settings_audio_in.contains(px, py) {
            return Hit::SettingsAudioIn;
        }
        if self.settings_midi.contains(px, py) {
            return Hit::SettingsMidi;
        }
        if self.settings_full_vel.contains(px, py) {
            return Hit::SettingsFullVel;
        }
        if self.settings_scale.contains(px, py) {
            return Hit::SettingsScale;
        }
        if self.settings_kaoss_y_bend.contains(px, py) {
            return Hit::SettingsKaossYBend;
        }
        if self.settings_kaoss_y_vel.contains(px, py) {
            return Hit::SettingsKaossYVel;
        }
        if self.settings_log.contains(px, py) {
            return Hit::SettingsLog;
        }
        if self.settings_map.contains(px, py) {
            return Hit::SettingsMap;
        }
        if self.settings_probe.contains(px, py) {
            return Hit::SettingsProbe;
        }
        if self.settings_power_warn.contains(px, py) {
            return Hit::SettingsPowerWarn;
        }
        if self.settings_wifi.contains(px, py) {
            return Hit::SettingsWifi;
        }
        if self.settings_wifi_usb.contains(px, py) {
            return Hit::SettingsWifiUsb;
        }
        if self.settings_font.contains(px, py) {
            return Hit::SettingsFont;
        }
        if self.settings_update.contains(px, py) {
            return Hit::SettingsUpdate;
        }
        Hit::None
    }

    fn hit_fx(&self, px: i32, py: i32) -> Hit {
        if self.punch_lock().contains(px, py) {
            return Hit::PunchLock;
        }
        if self.punch_source().contains(px, py) {
            return Hit::PunchSource;
        }
        if self.punch_pads().contains(px, py) {
            return Hit::PunchPads;
        }
        if self.punch_set().contains(px, py) {
            return Hit::PunchSet;
        }
        if self.punch_clear().contains(px, py) {
            return Hit::PunchClear;
        }
        for index in 0..Self::PUNCH_PAD_COUNT {
            if self.punch_pad_cell(index).contains(px, py) {
                return Hit::PunchPad(index);
            }
        }
        Hit::None
    }

    fn hit_effects(&self, px: i32, py: i32) -> Hit {
        if self.settings_fx_target.contains(px, py) {
            return Hit::FxTarget;
        }
        if self.settings_fx_voice_scope.contains(px, py) {
            return Hit::FxVoiceScope;
        }
        for index in 0..Self::FX_INSERT_COUNT {
            if self.effects_edit_btn(index).contains(px, py) {
                return Hit::EffectEdit(index);
            }
        }
        for index in 0..Self::FX_SLIDER_COUNT {
            if self.settings_fx_slider(index).contains(px, py) {
                return Hit::FxSlider(index);
            }
        }
        Hit::None
    }

    pub fn hit_effects_edit(&self, px: i32, py: i32, param_count: usize) -> Hit {
        if self.effects_edit_close().contains(px, py) {
            return Hit::EffectEditClose;
        }
        for index in 0..param_count.min(6) {
            if self.effects_detail_slider(index).contains(px, py) {
                return Hit::EffectDetailSlider(index);
            }
        }
        Hit::None
    }

    pub fn hit_fx_settings(&self, px: i32, py: i32) -> Hit {
        if self.punch_prio().contains(px, py) {
            return Hit::PunchPrio;
        }
        if self.punch_rpt_mode().contains(px, py) {
            return Hit::PunchRptMode;
        }
        if self.punch_grid_mode().contains(px, py) {
            return Hit::PunchGrid;
        }
        if self.punch_aftertouch().contains(px, py) {
            return Hit::PunchAftertouch;
        }
        if self.punch_dry().contains(px, py) {
            return Hit::PunchDry;
        }
        if self.punch_settings_close().contains(px, py) || self.punch_set().contains(px, py) {
            return Hit::PunchSet;
        }
        Hit::None
    }

    pub fn mix_bus_slider(&self, index: usize) -> Rect {
        let i = (index % Self::MIX_BUS_COUNT) as i32;
        let w = 48;
        let gap = 6;
        Rect {
            x: self.content.x + 8 + i * (w + gap),
            y: self.content.y + 44,
            w,
            h: self.content.h - 60,
        }
    }

    pub fn mix_pad_cell(&self, index: usize) -> Rect {
        let i = (index % 16) as i32;
        let col = i % 4;
        let row = i / 4;
        // Six bus faders (~54px each) sit left of the pad grid.
        let left = self.content.x + 340;
        let top = self.content.y + 44;
        let area_w = self.content.x + self.content.w - 12 - left;
        let area_h = self.content.h - 60;
        let cw = area_w / 4;
        let rh = area_h / 4;
        Rect {
            x: left + col * cw + 4,
            y: top + row * rh + 4,
            w: cw - 8,
            h: rh - 8,
        }
    }

    fn hit_mix(&self, px: i32, py: i32) -> Hit {
        for index in 0..Self::MIX_BUS_COUNT {
            if self.mix_bus_slider(index).contains(px, py) {
                return Hit::MixBus(index);
            }
        }
        for index in 0..16 {
            if self.mix_pad_cell(index).contains(px, py) {
                return Hit::MixPad(index);
            }
        }
        Hit::None
    }

    pub const ENV_SLIDER_COUNT: usize = 4;

    /// Live ADSR shape across the top of the ENV page.
    pub fn env_plot(&self) -> Rect {
        Rect {
            x: self.content.x + 16,
            y: self.content.y + 40,
            w: self.content.w - 32,
            h: 168,
        }
    }

    /// Four ADSR faders under the curve plot (full column, label inside).
    pub fn env_slider(&self, index: usize) -> Rect {
        let i = (index % Self::ENV_SLIDER_COUNT) as i32;
        let w = 72;
        let gap = 18;
        let total = Self::ENV_SLIDER_COUNT as i32 * w + (Self::ENV_SLIDER_COUNT as i32 - 1) * gap;
        let left = self.content.x + (self.content.w - total) / 2;
        let plot = self.env_plot();
        let top = plot.y + plot.h + 20;
        Rect {
            x: left + i * (w + gap),
            y: top,
            w,
            h: (self.content.y + self.content.h - 12 - top).max(80),
        }
    }

    fn hit_env(&self, px: i32, py: i32) -> Hit {
        for index in 0..Self::ENV_SLIDER_COUNT {
            if self.env_slider(index).contains(px, py) {
                return Hit::EnvSlider(index);
            }
        }
        Hit::None
    }

    /// SEQ page hits only. GRID is a link into [`UiMode::SeqGrid`] — never an overlay.
    pub fn hit_seq(&self, px: i32, py: i32, grid_offer: bool) -> Hit {
        if self.seq_rec.contains(px, py) {
            return Hit::SeqRec;
        }
        if self.seq_play.contains(px, py) {
            return Hit::SeqPlay;
        }
        if self.seq_keep.contains(px, py) {
            return Hit::SeqKeep;
        }
        if self.seq_drop.contains(px, py) {
            return Hit::SeqDrop;
        }
        if self.seq_undo.contains(px, py) {
            return Hit::SeqUndo;
        }
        if self.seq_len_double.contains(px, py) {
            return Hit::SeqLenDouble;
        }
        if self.seq_len_halve.contains(px, py) {
            return Hit::SeqLenHalve;
        }
        if self.seq_extend.contains(px, py) {
            return Hit::SeqExtend;
        }
        if self.seq_cue.contains(px, py) {
            return Hit::SeqCue;
        }
        if self.seq_stop.contains(px, py) {
            return Hit::SeqStop;
        }
        if self.seq_clear.contains(px, py) {
            return Hit::SeqClear;
        }
        if self.seq_to_pad.contains(px, py) {
            return Hit::SeqToPad;
        }
        if self.seq_all_off.contains(px, py) {
            return Hit::SeqAllOff;
        }
        if self.seq_bpm_up.contains(px, py) {
            return Hit::SeqBpmUp;
        }
        if self.seq_bpm_down.contains(px, py) {
            return Hit::SeqBpmDown;
        }
        if self.seq_qnt.contains(px, py) {
            return Hit::ClipQuantize;
        }
        if grid_offer && self.seq_grid_mode.contains(px, py) {
            return Hit::SeqBackboneGridMode;
        }
        if let Some(seg) = self.hit_seq_rec_source(px, py) {
            return Hit::SeqRecSource(seg);
        }
        Hit::None
    }

    /// SeqGrid page hits — only this page’s controls (no SEQ chrome underneath).
    pub fn hit_seq_grid(&self, px: i32, py: i32) -> Hit {
        if self.seq_backbone_grid_exit().contains(px, py) {
            return Hit::SeqBackboneGridMode;
        }
        if self.seq_backbone_grid_transport().contains(px, py) {
            return Hit::SeqPlay;
        }
        if let Some((step, row)) = self.hit_seq_backbone_grid(px, py) {
            return Hit::SeqBackboneGrid { step, model: row };
        }
        Hit::None
    }

    /// One third of the SEQ DRUMS | VOICE | BOTH capture bar.
    pub fn seq_rec_source_seg(&self, index: usize) -> Rect {
        let gap = 4;
        let n = 3usize;
        let total_gap = gap * (n as i32 - 1);
        let seg_w = ((self.seq_rec_source.w - total_gap) / n as i32).max(40);
        Rect {
            x: self.seq_rec_source.x + index as i32 * (seg_w + gap),
            y: self.seq_rec_source.y,
            w: seg_w,
            h: self.seq_rec_source.h,
        }
    }

    fn hit_seq_rec_source(&self, px: i32, py: i32) -> Option<u8> {
        for i in 0..3u8 {
            if self.seq_rec_source_seg(i as usize).contains(px, py) {
                return Some(i);
            }
        }
        None
    }

    fn hit_log(&self, px: i32, py: i32) -> Hit {
        if self.log_clear.contains(px, py) {
            return Hit::LogClear;
        }
        if self.log_all_off.contains(px, py) {
            return Hit::LogAllOff;
        }
        Hit::None
    }
}

pub fn fm_name_key_labels() -> &'static [&'static [&'static str]] {
    &[
        &["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P"],
        &["A", "S", "D", "F", "G", "H", "J", "K", "L", "-"],
        &["Z", "X", "C", "V", "B", "N", "M", "SP", "DEL"],
    ]
}

pub fn fm_name_key_count() -> usize {
    fm_name_key_labels().iter().map(|row| row.len()).sum()
}

pub fn fm_name_key_label(index: usize) -> &'static str {
    let mut cursor = 0usize;
    for row in fm_name_key_labels() {
        if index < cursor + row.len() {
            return row[index - cursor];
        }
        cursor += row.len();
    }
    ""
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryColumn {
    Artist,
    Title,
    Length,
    Status,
}

impl LibraryColumn {
    pub const ALL: [LibraryColumn; 4] = [
        LibraryColumn::Artist,
        LibraryColumn::Title,
        LibraryColumn::Length,
        LibraryColumn::Status,
    ];
}

/// Which performance surface a captured finger owns until lift.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Surface {
    Kaoss,
    /// Right-edge strip on the Kaoss pad while a Punch slot is linked.
    /// Product rule: pad = gesture instrument; Punch = rack (not a PROG clone).
    KaossPunchStrip {
        index: usize,
    },
    Drum {
        note: u8,
        repeat: bool,
    },
    Phrase {
        slot: usize,
    },
    SynthKey {
        note: u8,
    },
    SynthSlider {
        index: usize,
    },
    FmSlider {
        index: usize,
    },
    BrSlider {
        index: usize,
    },
    EngSlider {
        index: usize,
    },
    SpaceSlider {
        index: usize,
    },
    SpacePad,
    FmGraph {
        from: usize,
    },
    KitSlider {
        index: usize,
        /// Model locked at finger-down. `None` means the gesture is ALL DRUMS.
        drum: Option<u8>,
    },
    FxSlider {
        index: usize,
    },
    EffectDetailSlider {
        index: usize,
    },
    PunchPad {
        index: usize,
        start_py: i32,
        dragged: bool,
    },
    /// Hold-to-grab freeze button. `releasing` = this press is unlocking a loop.
    PunchLock {
        releasing: bool,
    },
    MixBus {
        index: usize,
    },
    MixPad {
        index: usize,
    },
    EnvSlider {
        index: usize,
    },
    ChordsButton {
        col: usize,
        row: usize,
    },
    ChordsStrum,
    ChordsPalette {
        slot: usize,
    },
    ScrollDrag(crate::scroll::ScrollGesture),
    /// Home editor: drag a tile to a new grid slot.
    HomeTileDrag {
        index: usize,
        start_px: i32,
        start_py: i32,
        dragging: bool,
    },
    UiTap,
    DjPad {
        index: usize,
    },
    DjSlider {
        index: usize,
    },
    DjScrub {
        deck: u8,
    },
    WaveSlider {
        signal: usize,
        param: u8,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chords;

    #[test]
    fn library_columns_rows_and_transfer_strip_are_disjoint() {
        let l = Layout::new();
        let list = l.library_list_rect();
        let within = |r: Rect| {
            r.x >= list.x && r.y >= list.y && r.x + r.w <= list.x + list.w && r.y + r.h <= list.y + list.h
        };
        let mut rects = vec![l.library_header_rect()];
        for row in 0..l.library_visible_rows() {
            rects.push(l.library_row(row));
        }
        rects.push(l.library_page_prev_btn());
        rects.push(l.library_transfer_rect());
        rects.push(l.library_page_next_btn());
        for (i, a) in rects.iter().enumerate() {
            assert!(within(*a), "{a:?} outside the list");
            for b in &rects[i + 1..] {
                assert!(!a.intersects(*b), "{a:?} overlaps {b:?}");
            }
        }
        assert!(l.library_visible_rows() >= 4);
        for row in [l.library_header_rect(), l.library_row(0)] {
            let cols: Vec<Rect> = LibraryColumn::ALL.iter().map(|c| l.library_col(row, *c)).collect();
            for (i, a) in cols.iter().enumerate() {
                assert!(a.x >= row.x && a.x + a.w <= row.x + row.w && a.w > 0);
                for b in &cols[i + 1..] {
                    assert!(!a.intersects(*b), "columns {a:?} / {b:?}");
                }
            }
        }
        let panel = l.library_transfer_rect();
        let parts = [
            l.library_transfer_headline(),
            l.library_transfer_warning(),
            l.library_transfer_bar_label(0),
            l.library_transfer_bar(0),
            l.library_transfer_bar_label(1),
            l.library_transfer_bar(1),
        ];
        for (i, a) in parts.iter().enumerate() {
            assert!(
                a.x >= panel.x && a.y >= panel.y && a.x + a.w <= panel.x + panel.w && a.y + a.h <= panel.y + panel.h,
                "{a:?} outside the panel"
            );
            for b in &parts[i + 1..] {
                assert!(!a.intersects(*b), "{a:?} overlaps {b:?}");
            }
        }
    }

    #[test]
    fn merge_home_tile_order_keeps_saved_and_appends_new() {
        let saved = vec![UiMode::Kaoss, UiMode::Synth, UiMode::Settings];
        let merged = merge_home_tile_order(&saved);
        assert_eq!(&merged[..3], &[UiMode::Kaoss, UiMode::Synth, UiMode::Settings]);
        assert_eq!(merged.len(), HOME_TILES.len());
        assert!(merged.contains(&UiMode::Fm));
        assert_eq!(
            merge_home_tile_order(&[]),
            default_home_tile_order()
        );
        // Unknown / removed modes are dropped.
        let with_junk = merge_home_tile_order(&[UiMode::Home, UiMode::Kaoss]);
        assert!(!with_junk.contains(&UiMode::Home));
        assert_eq!(with_junk[0], UiMode::Kaoss);
    }

    #[test]
    fn home_tile_wire_round_trips_shipping_tiles() {
        for (mode, title, _) in HOME_TILES {
            let wire = home_tile_wire(mode).expect(title);
            assert_eq!(parse_home_tile(&wire), Some(mode));
            assert_eq!(parse_home_tile(title), Some(mode));
        }
        assert_eq!(parse_home_tile("kit"), Some(UiMode::Drums));
        assert_eq!(parse_home_tile("nope"), None);
    }

    #[test]
    fn six_fm_ops_sit_inside_the_graph_without_overlap() {
        let layout = Layout::new();
        let g = layout.fm_graph();
        let r = Layout::FM_OP_RADIUS;
        let centers: Vec<_> = (0..jambox_core::FM_OP_COUNT)
            .map(|i| layout.fm_op_center(i))
            .collect();
        for (i, &(x, y)) in centers.iter().enumerate() {
            assert!(x - r >= g.x && x + r <= g.x + g.w && y >= g.y && y <= g.y + g.h, "op {i}");
            assert_eq!(layout.fm_op_hit(x, y), Some(i));
            for &(x2, y2) in &centers[i + 1..] {
                assert!((x - x2).pow(2) + (y - y2).pow(2) >= (2 * r).pow(2));
            }
        }
    }

    fn bottom(r: Rect) -> i32 {
        r.y + r.h
    }

    fn gap_below(upper: Rect, lower: Rect) -> i32 {
        lower.y - bottom(upper)
    }

    fn assert_on_screen(label: &str, r: Rect) {
        assert!(
            r.x >= 0 && r.y >= 0 && bottom(r) <= SCREEN_H && r.x + r.w <= SCREEN_W,
            "{label} off-screen: {r:?}"
        );
    }

    fn dj_controls(layout: &Layout) -> Vec<(String, Rect)> {
        let mut out = Vec::new();
        for deck in 0..2 {
            out.push((format!("load {deck}"), layout.dj_load_btn(deck)));
            out.push((format!("title {deck}"), layout.dj_title_rect(deck)));
            out.push((format!("bpm {deck}"), layout.dj_bpm_rect(deck)));
            out.push((format!("tempo {deck}"), layout.dj_tempo_rect(deck)));
            out.push((format!("overview {deck}"), layout.dj_overview_rect(deck)));
            for beat in 0..4 {
                out.push((format!("beat {deck}.{beat}"), layout.dj_beat_cell(deck, beat)));
            }
            out.push((format!("time {deck}"), layout.dj_time_rect(deck)));
            out.push((format!("loop chip {deck}"), layout.dj_loop_chip(deck)));
        }
        for index in 0..Layout::DJ_SLIDER_COUNT {
            out.push((format!("slider {index}"), layout.dj_slider(index)));
        }
        for index in 0..8 {
            out.push((format!("pad {index}"), layout.dj_pad_cell(index)));
        }
        out
    }

    #[test]
    fn dj_layout_fits_and_nothing_overlaps() {
        let layout = Layout::new();
        let controls = dj_controls(&layout);
        for (label, rect) in &controls {
            assert_on_screen(label, *rect);
            assert!(rect.y >= HUD_H, "{label} under the top chrome: {rect:?}");
            assert!(rect.w > 0 && rect.h > 0, "{label} is empty");
        }
        for (i, (a_label, a)) in controls.iter().enumerate() {
            for (b_label, b) in &controls[i + 1..] {
                assert!(!a.intersects(*b), "{a_label} {a:?} overlaps {b_label} {b:?}");
            }
        }
        for deck in 0..2 {
            let strip = layout.dj_deck_strip(deck);
            assert!(strip.y + strip.h <= layout.dj_slider(0).y, "deck {deck} runs into sliders");
        }
        assert!(layout.dj_slider(7).y + layout.dj_slider(7).h <= layout.dj_pad_cell(0).y);
        // Slider / pad geometry: knob order left-to-right, top row first.
        assert!(layout.dj_slider(0).x < layout.dj_slider(3).x);
        assert!(layout.dj_slider(0).y < layout.dj_slider(4).y);
        assert!(layout.dj_slider(0).h >= 40, "thick sliders");
    }

    #[test]
    fn dj_hits_map_one_to_one() {
        let layout = Layout::new();
        let centre = |r: Rect| (r.x + r.w / 2, r.y + r.h / 2);
        for index in 0..8 {
            let (x, y) = centre(layout.dj_pad_cell(index));
            assert_eq!(layout.hit(UiMode::Dj, x, y), Hit::DjPad(index));
            // The grid stays live under an open picker.
            assert_eq!(layout.hit_dj_picker(x, y), Hit::DjPad(index));
        }
        for index in 0..Layout::DJ_SLIDER_COUNT {
            let r = layout.dj_slider(index);
            assert_eq!(layout.hit(UiMode::Dj, r.x + 2, r.y + 2), Hit::DjSlider(index));
            assert_eq!(layout.hit(UiMode::Dj, r.x + r.w - 2, r.y + r.h - 2), Hit::DjSlider(index));
        }
        for deck in 0..2u8 {
            let (x, y) = centre(layout.dj_load_btn(deck as usize));
            assert_eq!(layout.hit(UiMode::Dj, x, y), Hit::DjLoad(deck));
            let (x, y) = centre(layout.dj_loop_chip(deck as usize));
            assert_eq!(layout.hit(UiMode::Dj, x, y), Hit::DjLoopChip(deck));
            let d = deck as usize;
            let o = layout.dj_overview_rect(d);
            for (x, y) in [(o.x, o.y), (o.x + o.w - 1, o.y + o.h - 1), centre(o)] {
                assert_eq!(layout.hit(UiMode::Dj, x, y), Hit::DjScrub(deck));
            }
            let zone = layout.dj_scrub_zone(d);
            assert!(zone.intersection(o) == Some(o), "zone covers the whole waveform");
            for (label, other) in [
                ("title", layout.dj_title_rect(d)),
                ("bpm", layout.dj_bpm_rect(d)),
                ("tempo", layout.dj_tempo_rect(d)),
                ("load", layout.dj_load_btn(d)),
                ("chip", layout.dj_loop_chip(d)),
                ("time", layout.dj_time_rect(d)),
                ("beat", layout.dj_beat_cell(d, 0)),
            ] {
                assert!(!zone.intersects(other), "scrub zone overlaps {label}");
            }
            assert_eq!(layout.dj_scrub_pos(d, o.x - 50), 0.0);
            assert_eq!(layout.dj_scrub_pos(d, o.x + o.w / 2), 0.5);
            assert_eq!(layout.dj_scrub_pos(d, o.x + o.w + 50), 1.0);
        }
    }

    #[test]
    fn dj_picker_fits_above_the_grid() {
        let layout = Layout::new();
        let picker = layout.dj_picker_rect();
        assert_on_screen("picker", picker);
        assert!(picker.y + picker.h <= layout.dj_pad_cell(0).y);
        assert!(layout.dj_picker_visible_rows() >= 5);
        let mut parts = vec![
            ("title", layout.dj_picker_title()),
            ("cancel", layout.dj_picker_cancel()),
            ("up", layout.dj_picker_up()),
            ("down", layout.dj_picker_down()),
        ];
        for row in 0..layout.dj_picker_visible_rows() {
            parts.push(("row", layout.dj_picker_row(row)));
        }
        for (i, (a_label, a)) in parts.iter().enumerate() {
            let inner = a.intersection(picker) == Some(*a);
            assert!(inner, "{a_label} {a:?} outside picker {picker:?}");
            for (b_label, b) in &parts[i + 1..] {
                assert!(!a.intersects(*b), "{a_label} {a:?} overlaps {b_label} {b:?}");
            }
        }
        let centre = |r: Rect| (r.x + r.w / 2, r.y + r.h / 2);
        let (x, y) = centre(layout.dj_picker_row(2));
        assert_eq!(layout.hit_dj_picker(x, y), Hit::DjPickerRow(2));
        let (x, y) = centre(layout.dj_picker_cancel());
        assert_eq!(layout.hit_dj_picker(x, y), Hit::DjPickerCancel);
    }

    #[test]
    fn dj_home_tile_is_named_dj() {
        assert_eq!(home_tile_meta(UiMode::Dj).map(|m| m.0), Some("DJ"));
        assert_eq!(parse_home_tile("dj"), Some(UiMode::Dj));
    }

    #[test]
    fn jam_modes_exclude_br_from_top_nav() {
        assert!(
            !JAM_MODES.contains(&UiMode::Br),
            "BR is HOME-tile only; jam row must not include it: {:?}",
            JAM_MODES
                .iter()
                .map(|m| m.label())
                .collect::<Vec<_>>()
        );
        assert_eq!(JAM_MODES.len(), 6);
        assert!(
            HOME_TILES.iter().any(|(mode, _, _)| *mode == UiMode::Br),
            "BR must remain on the HOME grid"
        );
    }

    #[test]
    fn layout_audit_rec_clears_jam_tabs_on_800x480() {
        let layout = Layout::new();
        assert_eq!(layout.nav.w, SCREEN_W);
        let rec = layout.nav_chrome_rec();
        let power = layout.nav_power();
        assert!(
            rec.x >= power.x + power.w,
            "REC should sit to the right of POWER"
        );
        for (i, mode) in JAM_MODES.iter().enumerate() {
            let jam = layout.nav_jam(i);
            assert_on_screen(&mode.label(), jam);
            assert!(
                jam.x >= rec.x + rec.w,
                "{:?} jam tab {:?} overlaps REC {:?}",
                mode.label(),
                jam,
                rec
            );
        }
        let last = layout.nav_jam(JAM_MODES.len() - 1);
        assert!(
            last.x + last.w <= SCREEN_W,
            "rightmost jam tab should fit on screen"
        );
    }

    #[test]
    fn layout_audit_status_bar_below_nav() {
        let layout = Layout::new();
        assert_eq!(layout.nav.h, NAV_BAR_H);
        assert_eq!(layout.status_bar.y, NAV_BAR_H);
        assert_eq!(layout.status_bar.h, STATUS_H);
        assert_eq!(layout.content.y, HUD_H);
        assert!(
            layout.status_bar.y >= layout.nav.y + layout.nav.h,
            "status strip should sit directly under nav buttons"
        );
    }

    #[test]
    fn layout_audit_mode_chrome_on_screen() {
        let layout = Layout::new();
        let checks: &[(&str, Rect)] = &[
            ("kaoss pad", layout.kaoss),
            ("kaoss footer", layout.kaoss_prog),
            ("synth keys", layout.synth_keys),
            ("chords palette", layout.chords_palette),
            ("song out", layout.song_out),
            ("pads stop", layout.stop_all),
        ];
        for (label, rect) in checks {
            if rect.w > 0 && rect.h > 0 {
                assert_on_screen(label, *rect);
            }
        }
    }

    #[test]
    fn layout_audit_home_scrolls_header_with_tiles() {
        let layout = Layout::new();
        let n = HOME_TILES.len();
        let max = layout.home_max_scroll(n);
        assert!(
            max > Layout::HOME_HEADER_H,
            "16 home tiles need scroll past the header"
        );
        // Bottom-row tiles are reachable once scrolled.
        let settings = layout.home_tile(n - 1, max);
        assert!(
            settings.intersects(layout.content),
            "last home tile must enter the viewport at max scroll"
        );
        let edit0 = layout.home_edit_btn(0);
        let edit_scrolled = layout.home_edit_btn(Layout::HOME_HEADER_H);
        assert_eq!(edit0.y - edit_scrolled.y, Layout::HOME_HEADER_H);
        assert_eq!(
            layout.home_title_y(0) - layout.home_title_y(20),
            20,
            "title tracks scroll with the tiles"
        );
        // After scrolling the header away, top-row tiles sit at the content top.
        let top = layout.home_grid_for(n).cell_rect(0, Layout::HOME_HEADER_H);
        assert!(
            (top.y - layout.content.y).abs() <= 8,
            "tiles fill the top once the header has scrolled off"
        );
        assert!(
            layout
                .home_grid_for(n)
                .index_at(top.x + 4, top.y + 4, Layout::HOME_HEADER_H)
                .is_some(),
            "scrolled tiles stay hittable in the former header band"
        );
    }

    #[test]
    fn layout_audit_kaoss_favs_between_pad_and_footer() {
        let mut layout = Layout::new();
        assert_eq!(layout.kaoss_favs.w, 0, "favs hidden in normal play");
        layout.apply_kaoss_prog_favs(true);
        assert!(layout.kaoss_favs.w > 0 && layout.kaoss_favs.h >= 32);
        assert!(
            gap_below(layout.kaoss, layout.kaoss_favs) >= 0,
            "favs must sit below the pad"
        );
        assert!(
            gap_below(layout.kaoss_favs, layout.kaoss_prog) >= 8,
            "favs must clear PROG footer"
        );
        assert_on_screen("kaoss favs", layout.kaoss_favs);
        let f0 = layout.kaoss_fav_cell(0);
        let f5 = layout.kaoss_fav_cell(5);
        assert!(f0.w > 0 && f5.w > 0);
        assert!(f0.x + f0.w <= f5.x || f0.x < f5.x);
        assert_eq!(
            layout.hit(crate::mode::UiMode::Kaoss, f0.x + 4, f0.y + 4),
            Hit::KaossFav(0)
        );
        layout.apply_kaoss_prog_favs(false);
        assert_eq!(layout.kaoss_favs.w, 0);
        assert!(
            gap_below(layout.kaoss, layout.kaoss_prog) >= 12,
            "play pad expands to Scale/Key row when favs hide"
        );
        let (x, y) = layout.kaoss.pad_xy(f0.x + 4, f0.y + 4);
        assert_eq!(
            layout.hit(crate::mode::UiMode::Kaoss, f0.x + 4, f0.y + 4),
            Hit::Kaoss { x, y },
            "former fav band becomes pad hit area"
        );
    }

    #[test]
    fn layout_audit_kaoss_pad_clears_footer_and_axis_band() {
        let layout = Layout::new();
        assert!(
            gap_below(layout.kaoss, layout.kaoss_prog) >= 12,
            "kaoss pad should sit above footer"
        );
        // draw_kaoss_axes places X label ~22px above pad bottom.
        let axis_top = bottom(layout.kaoss) - 22;
        assert!(
            layout.kaoss_prog.y - axis_top >= 8,
            "axis label band should clear footer buttons"
        );
    }

    #[test]
    fn layout_audit_songs_column_clears_bottom() {
        let layout = Layout::new();
        assert!(
            bottom(layout.song_out) <= SCREEN_H - 4,
            "song OUT should leave a bottom margin"
        );
        assert!(
            bottom(layout.song_list) <= SCREEN_H - 4,
            "song list should leave a bottom margin"
        );
        assert!(
            layout.song_list.h + 24 >= layout.content.h,
            "song list should use the full content height, h={}",
            layout.song_list.h
        );
        assert!(
            layout.song_visible_rows() >= 6,
            "full-height list should show more than the old 5 rows"
        );
        assert!(
            layout.song_viz.w > 0 && layout.song_viz.h > 0,
            "VIZ button should occupy the old UP/DOWN slot"
        );
    }

    #[test]
    fn layout_audit_drums_footer_stays_on_screen() {
        let layout = Layout::new();
        assert_on_screen("kit wave", layout.kit_wave);
        assert_on_screen("kit all", layout.kit_all);
        assert_on_screen("kit note repeat", layout.kit_note_repeat);
        assert_on_screen("kit repeat lock", layout.kit_repeat_lock);
        assert_on_screen("kit play", layout.kit_edit_play());
        assert!(
            gap_below(layout.kit_grid, layout.kit_note_repeat) >= 4,
            "drum pads should clear WAVE / REPEAT / ALL"
        );
        assert!(
            gap_below(layout.kit_macros, layout.kit_edit_play()) >= 4,
            "kit edit sliders should clear PLAY"
        );
        assert!(
            bottom(layout.status_bar) <= layout.content.y,
            "status / LOW PWR chrome must not eat content"
        );
    }

    #[test]
    fn layout_audit_chords_vertical_stack() {
        let layout = Layout::new();
        assert!(gap_below(layout.chords_toolbar, layout.chords_root_strip) >= 10);
        assert!(gap_below(layout.chords_root_strip, layout.chords_grid) >= 4);
        assert!(bottom(layout.chords_palette) <= bottom(layout.content));
        assert!(bottom(layout.chords_strum) <= bottom(layout.content));
        assert!(
            gap_below(layout.chords_grid, layout.chords_strum) >= 6,
            "strumpad must not overlap the fifths grid"
        );
    }

    #[test]
    fn layout_audit_kaoss_picker_clears_hint() {
        let layout = Layout::new();
        let grid = layout.kaoss_picker_grid(crate::kaoss_ui::KaossPicker::Program, 9, false);
        let cell = grid.cell_rect(0, 0);
        let top = Layout::KAOSS_PROG_FILTER_H + Layout::KAOSS_PICKER_HINT_H + 4;
        assert!(
            cell.y >= layout.kaoss.y + top,
            "picker tiles must start below filter chips + hint"
        );
        let note = layout.kaoss_prog_filter_chip(0);
        let all = layout.kaoss_prog_filter_chip(3);
        assert!(note.w > 20 && note.h > 20);
        assert!(all.x > note.x);
        assert_eq!(
            layout.hit_kaoss_prog_filter(note.x + 2, note.y + 2),
            Some(Hit::KaossProgFilter(crate::kaoss_ui::KaossProgramFilter::Note))
        );
        assert_eq!(
            layout.hit_kaoss_prog_filter(all.x + 2, all.y + 2),
            Some(Hit::KaossProgFilter(crate::kaoss_ui::KaossProgramFilter::All))
        );
        // Scale picker still uses the short hint inset.
        let scale = layout.kaoss_picker_grid(crate::kaoss_ui::KaossPicker::Scale, 8, false);
        assert!(scale.cell_rect(0, 0).y >= layout.kaoss.y + 22);
        assert!(scale.cell_rect(0, 0).y < layout.kaoss.y + top);
    }

    #[test]
    fn layout_audit_synth_sliders_clear_scope() {
        let layout = Layout::new();
        assert!(
            layout.synth_sliders.x + layout.synth_sliders.w <= layout.synth_scope.x,
            "sliders should not overlap the scope panel"
        );
        let width = layout.synth_slider(Layout::SYNTH_SLIDER_COUNT - 1);
        assert!(width.x + width.w <= layout.synth_scope.x);
        assert_eq!(
            layout.hit(UiMode::Synth, width.x + 4, width.y + width.h / 2),
            Hit::SynthSlider(Layout::SYNTH_SLIDER_COUNT - 1)
        );
        let scope = layout.synth_scope_rect();
        assert_eq!(
            layout.hit(UiMode::Synth, scope.x + scope.w / 2, scope.y + scope.h / 2),
            Hit::ScopeMode
        );
        const LABELS: [&str; Layout::SYNTH_SLIDER_COUNT] =
            ["MORPH", "TONE", "LEVEL", "DRIFT", "WIDTH"];
        for (index, label) in LABELS.iter().enumerate() {
            let track = layout.synth_slider(index);
            let label_w = label.len() as i32 * 12;
            assert!(
                label_w <= track.w,
                "{label} is {label_w}px and the bar is {}px",
                track.w
            );
            assert_eq!(
                track.x, layout.synth_sliders.x,
                "{label} should span the column"
            );
            assert_eq!(track.w, layout.synth_sliders.w);
            if index > 0 {
                let prev = layout.synth_slider(index - 1);
                assert!(prev.y + prev.h <= track.y, "{label} overlaps the row above");
            }
        }
        assert!(
            layout.synth_slider(0).y + layout.synth_slider(0).h
                <= layout.synth_slider(Layout::SYNTH_SLIDER_COUNT - 1).y
        );
    }

    #[test]
    fn hidden_keys_expand_synth_and_fm_into_the_piano_strip() {
        let mut layout = Layout::new();
        let compact_scope = layout.synth_scope_rect().h;
        let compact_fm = layout.fm_graph().h;
        let key = layout.synth_keyboard_white_rect(0);
        layout.show_on_screen_keys = false;
        let slider = layout.synth_slider(Layout::SYNTH_SLIDER_COUNT - 1);
        assert!(layout.synth_scope_rect().h > compact_scope);
        assert!(layout.fm_graph().h > compact_fm);
        assert!(
            layout
                .synth_keys
                .contains(slider.x + 4, slider.y + slider.h / 2),
            "the lowest slider should occupy the former piano strip"
        );
        assert_eq!(layout.synth_keyboard_note_at(key.x + 4, key.y + 8), None);
        match layout.hit(UiMode::Synth, slider.x + 4, slider.y + slider.h / 2) {
            Hit::SynthSlider(index) if index + 1 == Layout::SYNTH_SLIDER_COUNT => {}
            other => panic!("former key strip should hit a slider, got {other:?}"),
        }
        let bottom = layout.synth_keys.y + layout.synth_keys.h;
        assert!(layout.synth_scope_rect().y + layout.synth_scope_rect().h >= bottom - 2);
    }

    #[test]
    fn a6_and_b6_keep_positions_but_swap_noise() {
        let layout = Layout::new();
        let a6 = layout.kit_pad_cell(5);
        let b6 = layout.kit_pad_cell(13);
        assert_eq!(crate::phrases::pad_label(crate::phrases::PHRASE_GRID_CELLS[5]), "A6");
        assert_eq!(crate::phrases::pad_label(crate::phrases::PHRASE_GRID_CELLS[13]), "B6");
        match layout.hit(UiMode::Drums, a6.x + 4, a6.y + 4) {
            Hit::Drum {
                index: 5,
                note: 37,
            } => {}
            other => panic!("A6 should stay on note 37, got {other:?}"),
        }
        match layout.hit(UiMode::Drums, b6.x + 4, b6.y + 4) {
            Hit::Drum {
                index: 13,
                note: 45,
            } => {}
            other => panic!("B6 should stay on note 45, got {other:?}"),
        }
        assert_eq!(
            jambox_core::drum_model_for_note(37),
            jambox_core::DrumModel::Rimshot
        );
        assert_eq!(
            jambox_core::drum_model_for_note(45),
            jambox_core::DrumModel::Snare
        );
    }

    #[test]
    fn kick_is_a5_screen_cell() {
        let layout = Layout::new();
        let kick_idx = 4usize;
        let cell = layout.kit_pad_cell(kick_idx);
        let phrase_cell = crate::phrases::PHRASE_GRID_CELLS[kick_idx];
        let note = crate::phrases::mpk_note_for_phrase_cell(phrase_cell);
        assert_eq!(note, 36);
        match layout.hit(UiMode::Drums, cell.x + 4, cell.y + 4) {
            Hit::Drum { note: 36, .. } => {}
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn kit_note_repeat_button_is_hit() {
        let layout = Layout::new();
        let btn = layout.kit_note_repeat;
        assert_eq!(
            layout.hit(UiMode::Drums, btn.x + 4, btn.y + 4),
            Hit::KitNoteRepeat
        );
        let lock = layout.kit_repeat_lock;
        assert_eq!(
            layout.hit(UiMode::Drums, lock.x + 4, lock.y + 4),
            Hit::KitRepeatLock
        );
        let none = layout.kit_repeat_choice_cell(0);
        assert_eq!(
            layout.hit_kit_repeat(none.x + 4, none.y + 4),
            Hit::Division(0)
        );
        let half = layout.kit_repeat_choice_cell(5);
        assert_eq!(
            layout.hit_kit_repeat(half.x + 4, half.y + 4),
            Hit::Division(5)
        );
    }

    #[test]
    fn kaoss_bottom_is_y_zero() {
        let layout = Layout::new();
        let Hit::Kaoss { x, y } = layout.hit(
            UiMode::Kaoss,
            layout.kaoss.x + 10,
            layout.kaoss.y + layout.kaoss.h - 2,
        ) else {
            panic!("expected kaoss");
        };
        assert!(x < 0.1);
        assert!(y < 0.1);
    }

    #[test]
    fn kaoss_overlay_insets_punch_strip_when_linked() {
        let layout = Layout::new();
        let full = layout.kaoss_overlay_rect(false);
        let inset = layout.kaoss_overlay_rect(true);
        let strip = layout.kaoss_punch_strip();
        assert_eq!(full, layout.kaoss);
        assert_eq!(inset.w, layout.kaoss.w - strip.w);
        assert_eq!(strip.w, Layout::KAOSS_PUNCH_STRIP_W);
        assert_eq!(inset.x + inset.w, strip.x);
        // Strip hit area stays on the full pad edge.
        assert!(layout.in_kaoss_punch_strip(strip.x + 2, strip.y + 2));
    }

    #[test]
    fn nav_switches_modes() {
        let layout = Layout::new();
        let cell = layout.nav_jam(3); // Pads
        assert_eq!(
            layout.hit(UiMode::Kaoss, cell.x + 4, cell.y + 4),
            Hit::Nav(UiMode::Pads)
        );
        let home = layout.nav_home();
        assert_eq!(
            layout.hit(UiMode::Kaoss, home.x + 4, home.y + 4),
            Hit::Nav(UiMode::Home)
        );
    }

    #[test]
    fn chrome_rec_is_hit_from_any_mode() {
        let layout = Layout::new();
        let rec = layout.nav_chrome_rec();
        assert_eq!(layout.hit(UiMode::Synth, rec.x + 4, rec.y + 4), Hit::SeqRec);
        assert_eq!(layout.hit(UiMode::Kaoss, rec.x + 4, rec.y + 4), Hit::SeqRec);
    }

    #[test]
    fn phrase_pad_a1_is_top_left() {
        let layout = Layout::new();
        let cell = layout.phrase_cell(0);
        assert_eq!(
            layout.hit(UiMode::Pads, cell.x + 4, cell.y + 4),
            Hit::PhrasePad(0)
        );
    }

    #[test]
    fn fm_recipe_and_keyboard_hit() {
        let layout = Layout::new();
        let patch = layout.fm_patch_button();
        assert_eq!(
            layout.hit(UiMode::Fm, patch.x + 4, patch.y + 4),
            Hit::FmPatches
        );
        let slider = layout.fm_slider(0);
        assert_eq!(
            layout.hit(UiMode::Fm, slider.x + 4, slider.y + slider.h / 2),
            Hit::FmSlider(0)
        );
        let (ax, ay) = layout.fm_op_center(0);
        assert_eq!(layout.hit(UiMode::Fm, ax, ay), Hit::FmOp(0));
        let (dx, dy) = layout.fm_op_center(3);
        assert_eq!(layout.hit(UiMode::Fm, dx, dy), Hit::FmOp(3));
        let clear = layout.fm_clear();
        assert_eq!(
            layout.hit(UiMode::Fm, clear.x + 4, clear.y + 4),
            Hit::FmClear
        );
        let key = layout.synth_keyboard_white_rect(0);
        match layout.hit(UiMode::Fm, key.x + 4, key.y + 4) {
            Hit::SynthKey { .. } => {}
            other => panic!("{other:?}"),
        }
        let home_fm = layout.home_tile(1, 0);
        assert_eq!(
            layout.hit(UiMode::Home, home_fm.x + 4, home_fm.y + 4),
            Hit::HomeTile(UiMode::Fm)
        );
    }

    #[test]
    fn map_channel_grid_hits() {
        let layout = Layout::new();
        let ch1 = layout.map_channel_cell(0);
        assert_eq!(
            layout.hit(UiMode::Map, ch1.x + 4, ch1.y + 4),
            Hit::MapChannel(0)
        );
        let ch16 = layout.map_channel_cell(15);
        assert_eq!(
            layout.hit(UiMode::Map, ch16.x + 4, ch16.y + 4),
            Hit::MapChannel(15)
        );
        assert_on_screen("map ch1", ch1);
        assert_on_screen("map ch16", ch16);
        let map_idx = HOME_TILES
            .iter()
            .position(|(mode, _, _)| *mode == UiMode::Map)
            .expect("MAP home tile");
        let home_map = layout.home_tile(map_idx, 0);
        assert_eq!(
            layout.hit(UiMode::Home, home_map.x + 4, home_map.y + 4),
            Hit::HomeTile(UiMode::Map)
        );
    }

    #[test]
    fn home_settings_reachable_with_scroll() {
        let layout = Layout::new();
        let settings_idx = HOME_TILES.len() - 1;
        let grid = layout.home_grid();
        let scroll = grid.max_scroll();
        let settings = layout.home_tile(settings_idx, scroll);
        assert!(
            grid.viewport
                .contains(settings.x + 4, settings.y + settings.h / 2),
            "settings tile should be reachable after scrolling (17 home tiles)"
        );
        // First three rows stay on-screen at scroll 0 (EFFECTS is still above the fold).
        let effects_idx = HOME_TILES
            .iter()
            .position(|(m, _, _)| *m == UiMode::Effects)
            .expect("EFFECTS tile");
        let effects = layout.home_tile(effects_idx, 0);
        assert!(
            grid.viewport
                .contains(effects.x + 4, effects.y + effects.h / 2),
            "EFFECTS should be visible without scrolling"
        );
    }

    #[test]
    fn kaoss_pad_clears_footer() {
        let layout = Layout::new();
        let pad_bottom = layout.kaoss.y + layout.kaoss.h;
        let footer_top = layout.kaoss_prog.y;
        let gap = footer_top - pad_bottom;
        assert!(
            gap >= 12,
            "kaoss pad should sit above footer chrome, gap={gap}"
        );
    }

    #[test]
    fn chords_root_strip_clears_toolbar() {
        let layout = Layout::new();
        let toolbar_bottom = layout.chords_toolbar.y + layout.chords_toolbar.h;
        let gap = layout.chords_root_strip.y - toolbar_bottom;
        assert!(
            gap >= 8,
            "root strip should sit below BOTH/MOM toolbar, gap={gap}"
        );
        assert!(
            layout.chords_grid.y >= layout.chords_root_strip.y + layout.chords_root_strip.h + 2,
            "grid should sit below root labels"
        );
        assert_eq!(layout.chords_grid.y, layout.chords_palette.y);
        assert!(
            layout.chords_strum.y >= layout.chords_grid.y + layout.chords_grid.h + 6,
            "wide strumpad should sit below the fifths grid"
        );
    }

    #[test]
    fn arp_oct_up_and_minus_are_real_buttons() {
        let layout = Layout::new();
        let feed = layout.arp_tool(1);
        assert_eq!(
            layout.hit(UiMode::Arp, feed.x + 4, feed.y + 4),
            Hit::ArpFeedOutside
        );
        let oct_plus = layout.arp_tool(5);
        assert_eq!(
            layout.hit(UiMode::Arp, oct_plus.x + 4, oct_plus.y + 4),
            Hit::ArpOctUp
        );
        let minus = layout.arp_edit(0);
        assert_eq!(
            layout.hit(UiMode::Arp, minus.x + 4, minus.y + 4),
            Hit::ArpIntervalDown
        );
        let plus = layout.arp_edit(1);
        assert_eq!(
            layout.hit(UiMode::Arp, plus.x + 4, plus.y + 4),
            Hit::ArpIntervalUp
        );
    }

    #[test]
    fn arp_key_octave_buttons_follow_on_screen_keyboard() {
        let mut layout = Layout::new();
        assert!(layout.show_on_screen_keys);
        assert_eq!(layout.arp_edit_count(), 6);
        let key_down = layout.arp_edit(4);
        let key_up = layout.arp_edit(5);
        assert_eq!(
            layout.hit(UiMode::Arp, key_down.x + 4, key_down.y + 4),
            Hit::ArpKeyOctDown
        );
        assert_eq!(
            layout.hit(UiMode::Arp, key_up.x + 4, key_up.y + 4),
            Hit::ArpKeyOctUp
        );
        let six_col_w = key_down.w;

        layout.show_on_screen_keys = false;
        assert_eq!(layout.arp_edit_count(), 4);
        let row = layout.arp_edit(0);
        let del = layout.arp_edit(3);
        assert_eq!(
            layout.hit(UiMode::Arp, del.x + 4, del.y + 4),
            Hit::ArpDel,
            "DEL should still hit when KEY buttons are hidden"
        );
        // Entire reflowed edit row: − + ADD DEL only — never KEY octave hits.
        let right = layout.content.x + layout.content.w - 8;
        let mut x = row.x;
        while x < right {
            let hit = layout.hit(UiMode::Arp, x, row.y + 4);
            assert!(
                !matches!(hit, Hit::ArpKeyOctDown | Hit::ArpKeyOctUp),
                "KEY−/KEY+ must not hit-test when keyboard is hidden (x={x}, hit={hit:?})"
            );
            x += 4;
        }
        assert!(
            del.w > six_col_w,
            "edit row should reflow wider without KEY−/KEY+, del.w={} six_col_w={six_col_w}",
            del.w
        );
        let keys = layout.arp_keys();
        assert_eq!(layout.arp_keyboard_note_at(keys.x + 8, keys.y + 8), None);
    }

    #[test]
    fn chords_oct_and_strum_hits() {
        let layout = Layout::new();
        let down = layout.chords_oct_down();
        assert_eq!(
            layout.hit(UiMode::Chords, down.x + 4, down.y + 4),
            Hit::ChordsOctDown
        );
        let up = layout.chords_oct_up();
        assert_eq!(
            layout.hit(UiMode::Chords, up.x + 4, up.y + 4),
            Hit::ChordsOctUp
        );
        let play = layout.chords_strum_play();
        let mid_y = play.y + play.h / 2;
        match layout.hit(
            UiMode::Chords,
            play.x + chords::STRUM_BAND_LEFT_INSET + 2,
            mid_y,
        ) {
            Hit::ChordsStrum { y } => assert!(y < 0.15, "left band should be low, got {y}"),
            other => panic!("expected strum at left, got {other:?}"),
        }
        match layout.hit(
            UiMode::Chords,
            play.x + play.w - chords::STRUM_BAND_RIGHT_INSET - 2,
            mid_y,
        ) {
            Hit::ChordsStrum { y } => assert!(y > 0.85, "right band should be high, got {y}"),
            other => panic!("expected strum at right, got {other:?}"),
        }
        let label = layout.chords_oct_label();
        match layout.hit(UiMode::Chords, label.x + label.w / 2, label.y + label.h / 2) {
            Hit::ChordsStrum { .. } => {}
            other => panic!("expected strum on octave label, got {other:?}"),
        }
    }

    #[test]
    fn settings_picker_done_and_grid_hit() {
        let layout = Layout::new();
        let n = jambox_core::KAOSS_SCALES.len();
        let done = layout.settings_picker_done();
        assert_eq!(
            layout.hit_settings_picker(done.x + 4, done.y + 4, n),
            Hit::SettingsPickerDone
        );
        let grid = layout.settings_picker_grid(n);
        let cell = grid.cell_rect(0, 0);
        assert_eq!(
            layout.hit_settings_picker(cell.x + 4, cell.y + 4, n),
            Hit::ScrollArea(crate::scroll::ScrollKind::SettingsPicker)
        );
        assert!(grid.viewport.h > 0);
        assert!(done.y + done.h <= layout.content.y + layout.content.h);
    }

    #[test]
    fn settings_midi_and_full_vel_sit_side_by_side() {
        let layout = Layout::new();
        assert_eq!(
            layout.hit(
                UiMode::Settings,
                layout.settings_midi.x + 4,
                layout.settings_midi.y + 4
            ),
            Hit::SettingsMidi
        );
        assert_eq!(
            layout.hit(
                UiMode::Settings,
                layout.settings_full_vel.x + 4,
                layout.settings_full_vel.y + 4
            ),
            Hit::SettingsFullVel
        );
        assert!(
            layout.settings_midi.x + layout.settings_midi.w <= layout.settings_full_vel.x,
            "MIDI and FULL VEL must not overlap"
        );
        assert_eq!(
            layout.hit_midi_panel(layout.midi_close().x + 4, layout.midi_close().y + 4),
            Hit::MidiClose
        );
        assert_eq!(
            layout.hit_midi_panel(
                layout.midi_source_row(2).x + 4,
                layout.midi_source_row(2).y + 4
            ),
            Hit::MidiSource(2)
        );
        for i in 0..midi_core::MidiDest::ALL.len() {
            assert_on_screen("midi dest", layout.midi_dest_cell(i));
        }
    }

    #[test]
    fn midi_range_buttons_fit_their_row_without_covering_other_text() {
        let layout = Layout::new();
        for i in 0..2 {
            let row = layout.midi_source_row(i);
            let range = layout.midi_range_cell(i);
            assert!(range.w > 0);
            assert_on_screen("midi range", range);
            assert!(range.x >= row.x && range.x + range.w <= row.x + row.w);
            assert!(range.y >= row.y && range.y + range.h <= row.y + row.h);
            // Destination label sits in the right-most 200 px of the row.
            assert!(range.x + range.w <= row.x + row.w - 200);
            // Source label (left) needs about 200 px at the default text scale.
            assert!(range.x >= row.x + 12 + 200);
            assert_eq!(
                layout.hit_midi_panel(range.x + 4, range.y + 4),
                Hit::MidiRange(i)
            );
        }
        assert_eq!(layout.midi_range_cell(2).w, 0);
    }

    #[test]
    fn seq_beep_and_wrap_do_not_overlap() {
        let layout = Layout::new();
        assert_eq!(
            layout.hit(UiMode::Seq, layout.seq_cue.x + 4, layout.seq_cue.y + 4),
            Hit::SeqCue
        );
        assert_eq!(
            layout.hit(
                UiMode::Seq,
                layout.seq_extend.x + 4,
                layout.seq_extend.y + 4
            ),
            Hit::SeqExtend
        );
        assert!(
            layout.seq_extend.x + layout.seq_extend.w <= layout.seq_cue.x,
            "WRAP and BEEP must sit side by side"
        );
        assert_on_screen("seq wrap", layout.seq_extend);
        assert_on_screen("seq beep", layout.seq_cue);
    }

    #[test]
    fn seq_record_source_segments_hit_drums_voice_both() {
        let layout = Layout::new();
        assert_on_screen("seq rec source", layout.seq_rec_source);
        assert!(
            layout.seq_grid_mode.x + layout.seq_grid_mode.w <= layout.seq_rec_source.x,
            "GRID and SRC bar must not overlap"
        );
        assert_eq!(
            layout.hit(
                UiMode::Seq,
                layout.seq_rec_source_seg(0).x + 4,
                layout.seq_rec_source_seg(0).y + 4
            ),
            Hit::SeqRecSource(0)
        );
        assert_eq!(
            layout.hit(
                UiMode::Seq,
                layout.seq_rec_source_seg(1).x + 4,
                layout.seq_rec_source_seg(1).y + 4
            ),
            Hit::SeqRecSource(1)
        );
        assert_eq!(
            layout.hit(
                UiMode::Seq,
                layout.seq_rec_source_seg(2).x + 4,
                layout.seq_rec_source_seg(2).y + 4
            ),
            Hit::SeqRecSource(2)
        );
    }

    #[test]
    fn chords_omnichord_strumpad_swaps_with_palette() {
        let layout = Layout::new();
        assert!(
            layout.chords_strum.w > layout.chords_palette.w * 2,
            "strumpad should be the wide play surface"
        );
        assert!(
            layout.chords_strum.y >= layout.chords_palette.y + layout.chords_palette.h,
            "strumpad sits below the 2×4 palette"
        );
        let a = layout.chords_palette_slot(0);
        let b = layout.chords_palette_slot(3);
        let c = layout.chords_palette_slot(4);
        let d = layout.chords_palette_slot(7);
        assert!(b.x > a.x, "top row is 4 slots across");
        assert!(c.y > a.y, "second row sits under the first");
        assert!(d.x > c.x && d.y == c.y);
        for slot in 0..8 {
            let cell = layout.chords_palette_slot(slot);
            assert_on_screen(&format!("palette {slot}"), cell);
            assert_eq!(
                layout.hit(UiMode::Chords, cell.x + 4, cell.y + 4),
                Hit::ChordsPalette { slot }
            );
            assert!(
                cell.y + cell.h <= layout.chords_strum.y,
                "palette slot {slot} must not overlap the strumpad"
            );
        }
        let play = layout.chords_strum_play();
        match layout.hit(UiMode::Chords, play.x + play.w / 2, play.y + play.h / 2) {
            Hit::ChordsStrum { .. } => {}
            other => panic!("center of wide plate should strum, got {other:?}"),
        }
    }

    #[test]
    fn punch_track_maps_amount_and_y_both_ways_inside_the_pad() {
        let layout = Layout::default();
        for pad in 0..Layout::PUNCH_PAD_COUNT {
            let cell = layout.punch_pad_cell(pad);
            let track = layout.punch_pad_track(pad);
            assert!(track.x >= cell.x && track.x + track.w <= cell.x + cell.w);
            assert!(track.y > cell.y + 14, "track must clear the pad title");
            assert!(track.y + track.h <= cell.y + cell.h);
            for band in 0..jambox_core::PUNCH_GRID_LABELS.len() {
                let (low, high) = jambox_core::punch_grid_band(band);
                let mid = 0.5 * (low + high);
                let y = layout.punch_y_for_amount(pad, mid).round() as i32;
                assert_eq!(
                    jambox_core::punch_grid_index(layout.punch_amount_at(pad, y)),
                    band,
                    "pad {pad}: label row of band {band} must select that band"
                );
                assert!(y > track.y && y < track.y + track.h);
            }
            let bottom = layout.punch_amount_at(pad, track.y + track.h - 1);
            let top = layout.punch_amount_at(pad, track.y);
            assert!(bottom < 0.05 && top > 0.95, "pad {pad}: ends {bottom} {top}");
        }
    }

    /// Touch slider rows per page for the >8 audit in the thick-slider PR.
    #[test]
    fn touch_slider_counts_per_page() {
        assert_eq!(Layout::SYNTH_SLIDER_COUNT, 5);
        assert_eq!(Layout::FX_SLIDER_COUNT, 6);
        assert_eq!(Layout::FM_SLIDER_COUNT, 6);
        assert_eq!(Layout::ENV_SLIDER_COUNT, 4);
        assert_eq!(Layout::BR_SLIDER_COUNT, 8);
        assert_eq!(Layout::DJ_SLIDER_COUNT, 8);
        assert!(Layout::DJ_SLIDER_COUNT <= 8);
        assert!(Layout::SYNTH_SLIDER_COUNT <= 8);
        assert!(Layout::FX_SLIDER_COUNT <= 8);
        assert!(Layout::FM_SLIDER_COUNT <= 8);
        assert!(Layout::ENV_SLIDER_COUNT <= 8);
        assert!(Layout::BR_SLIDER_COUNT <= 8);
        // Documented exceptions (not redesigned in thick-slider work):
        const MIX_TOUCH_SLIDERS: usize = Layout::MIX_BUS_COUNT + 16;
        const WAVE_SETUP_ROWS: usize = 3 * 6 + 1;
        assert!(MIX_TOUCH_SLIDERS > 8, "MIX: {MIX_TOUCH_SLIDERS} faders");
        assert!(WAVE_SETUP_ROWS > 8, "WAVE setup: {WAVE_SETUP_ROWS} rows");
    }

    #[test]
    fn layout_audit_effects_insert_sliders_fit() {
        let layout = Layout::new();
        let first = layout.settings_fx_slider(0);
        let flange = layout.settings_fx_slider(Layout::FX_INSERT_COUNT - 1);
        let edit0 = layout.effects_edit_btn(0);
        assert!(first.x >= layout.settings_fx.x);
        assert!(flange.x + flange.w <= edit0.x);
        assert!(edit0.x + edit0.w <= layout.settings_fx.x + layout.settings_fx.w);
        assert!(first.y < flange.y, "insert FX stack in separate rows");
        assert!(flange.y + flange.h <= layout.settings_fx.y + layout.settings_fx.h);
        for index in 0..Layout::FX_INSERT_COUNT {
            let track = layout.settings_fx_slider(index);
            match layout.hit(UiMode::Effects, track.x + 4, track.y + track.h / 2) {
                Hit::FxSlider(i) if i == index => {}
                other => panic!("expected insert slider {index}, got {other:?}"),
            }
            let edit = layout.effects_edit_btn(index);
            assert_eq!(
                layout.hit(UiMode::Effects, edit.x + 4, edit.y + edit.h / 2),
                Hit::EffectEdit(index)
            );
        }
        assert_eq!(
            layout.hit(
                UiMode::Effects,
                layout.settings_fx_target.x + 4,
                layout.settings_fx_target.y + 4
            ),
            Hit::FxTarget
        );
    }

    #[test]
    fn layout_audit_fx_punch_full_width() {
        let layout = Layout::new();
        let rpt = layout.punch_pad_cell(0);
        let crush = layout.punch_pad_cell(7);
        assert_on_screen("punch rpt", rpt);
        assert_on_screen("punch crush", crush);
        assert!(rpt.x < 40, "punch pads start at left content edge");
        assert_eq!(
            layout.hit(UiMode::Fx, rpt.x + 8, rpt.y + 8),
            Hit::PunchPad(0)
        );
        assert_eq!(
            layout.hit(UiMode::Fx, crush.x + 8, crush.y + 8),
            Hit::PunchPad(7)
        );
        let clear = layout.punch_clear();
        assert_on_screen("punch clear", clear);
        assert_eq!(
            layout.hit(UiMode::Fx, clear.x + 8, clear.y + 8),
            Hit::PunchClear
        );
        let lock = layout.punch_lock();
        assert_on_screen("punch lock", lock);
        assert_eq!(
            layout.hit(UiMode::Fx, lock.x + 8, lock.y + 8),
            Hit::PunchLock
        );
        let prio = layout.punch_prio();
        assert_on_screen("punch prio", prio);
        assert_eq!(
            layout.hit_fx_settings(prio.x + 8, prio.y + 8),
            Hit::PunchPrio
        );
        let after = layout.punch_aftertouch();
        assert_on_screen("punch aftertouch", after);
        assert_eq!(
            layout.hit_fx_settings(after.x + 8, after.y + 8),
            Hit::PunchAftertouch
        );
        let dry = layout.punch_dry();
        assert_on_screen("punch dry", dry);
        assert_eq!(
            layout.hit_fx_settings(dry.x + 8, dry.y + 8),
            Hit::PunchDry
        );
        let close = layout.punch_settings_close();
        assert_on_screen("punch settings close", close);
        assert_eq!(
            layout.hit_fx_settings(close.x + 8, close.y + 8),
            Hit::PunchSet
        );
        let set = layout.punch_set();
        assert_eq!(layout.hit(UiMode::Fx, set.x + 8, set.y + 8), Hit::PunchSet);
        // Insert rack lives on EFFECTS; FX at that pixel is punch (full-width grid).
        let insert = layout.settings_fx_slider(0);
        assert!(
            !matches!(
                layout.hit(UiMode::Fx, insert.x + 4, insert.y + insert.h / 2),
                Hit::FxSlider(_)
            ),
            "FX page must not hit insert sliders"
        );
        assert!(
            matches!(
                layout.hit(UiMode::Effects, insert.x + 4, insert.y + insert.h / 2),
                Hit::FxSlider(0)
            ),
            "EFFECTS page owns the insert rack"
        );
    }

    #[test]
    fn layout_audit_env_sliders_on_screen() {
        let layout = Layout::new();
        let plot = layout.env_plot();
        assert_on_screen("env plot", plot);
        assert!(plot.h >= 120, "curve needs vertical room on 480p");
        for i in 0..Layout::ENV_SLIDER_COUNT {
            let r = layout.env_slider(i);
            assert_on_screen(&format!("env slider {i}"), r);
            assert!(
                r.y >= plot.y + plot.h,
                "fader {i} must sit under the ADSR plot"
            );
            assert_eq!(
                layout.hit(UiMode::Env, r.x + r.w / 2, r.y + r.h / 2),
                Hit::EnvSlider(i)
            );
        }
        assert!(home_tile_meta(UiMode::Env).is_some());
        assert!(default_home_tile_order().contains(&UiMode::Env));
    }

    #[test]
    fn layout_audit_mix_controls_on_screen() {
        let layout = Layout::new();
        for i in 0..Layout::MIX_BUS_COUNT {
            let r = layout.mix_bus_slider(i);
            assert_on_screen(&format!("mix bus {i}"), r);
            assert_eq!(
                layout.hit(UiMode::Mix, r.x + 4, r.y + r.h / 2),
                Hit::MixBus(i)
            );
        }
        let a1 = layout.mix_pad_cell(0);
        let b8 = layout.mix_pad_cell(15);
        assert_on_screen("mix pad A1", a1);
        assert_on_screen("mix pad B8", b8);
        assert_eq!(
            layout.hit(UiMode::Mix, a1.x + 4, a1.y + a1.h / 2),
            Hit::MixPad(0)
        );
        assert_eq!(
            layout.hit(UiMode::Mix, b8.x + 4, b8.y + b8.h / 2),
            Hit::MixPad(15)
        );
        let last_bus = layout.mix_bus_slider(Layout::MIX_MIC);
        assert!(
            a1.x >= last_bus.x + last_bus.w,
            "pad grid must sit right of the MIC bus fader"
        );
    }

    #[test]
    fn seq_grid_page_hits_only_grid_controls() {
        let layout = Layout::new();
        let play = layout.seq_play;
        assert_eq!(
            layout.hit_seq(play.x + play.w / 2, play.y + play.h / 2, true),
            Hit::SeqPlay,
            "SEQ page PLAY still works on the SEQ page"
        );

        // Beat-4 columns geometrically overlap SEQ PLAY on the SEQ page layout,
        // but SeqGrid is its own page — hit_seq_grid never sees SEQ chrome.
        let beat4 = 12usize;
        for row in 0..4usize {
            let c = layout.seq_backbone_grid_cell(beat4, row);
            let x = c.x + c.w / 2;
            let y = c.y + c.h / 2;
            assert!(
                play.contains(x, y),
                "precondition: row {row} beat-4 center overlaps SEQ PLAY rect"
            );
            assert_eq!(
                layout.hit(UiMode::SeqGrid, x, y),
                Hit::SeqBackboneGrid {
                    step: beat4,
                    model: row
                },
                "SeqGrid page must place the cell, never SeqPlay (row {row})"
            );
        }

        let snare_row = 13usize;
        let cell = layout.seq_backbone_grid_cell(beat4, snare_row);
        assert_eq!(
            layout.hit(
                UiMode::SeqGrid,
                cell.x + cell.w / 2,
                cell.y + cell.h / 2
            ),
            Hit::SeqBackboneGrid {
                step: beat4,
                model: snare_row
            },
            "snare @ beat 4 on SeqGrid toggles the cell"
        );

        // SEQ PLAY center is not the SeqGrid transport button.
        assert_ne!(
            layout.hit(UiMode::SeqGrid, play.x + play.w / 2, play.y + play.h / 2),
            Hit::SeqPlay,
            "SEQ page PLAY rect must not start/stop from SeqGrid"
        );
    }

    #[test]
    fn seq_backbone_grid_cell_centers_map_to_step_row() {
        let layout = Layout::new();
        let kick_row = 4usize;
        for row in 0..crate::seq::BACKBONE_GRID_MAX_ROWS {
            for step in 0..crate::seq::BACKBONE_GRID_STEPS {
                let cell = layout.seq_backbone_grid_cell(step, row);
                let cx = cell.x + cell.w / 2;
                let cy = cell.y + cell.h / 2;
                assert_eq!(
                    layout.seq_backbone_grid_step_row_at(cx, cy),
                    Some((step, row)),
                    "cell center ({cx},{cy}) row {row} step {step}"
                );
                assert_eq!(
                    layout.hit(UiMode::SeqGrid, cx, cy),
                    Hit::SeqBackboneGrid { step, model: row }
                );
            }
        }
        let beat4 = 12usize;
        let cell = layout.seq_backbone_grid_cell(beat4, kick_row);
        let grid = layout.seq_backbone_grid();
        assert_eq!(
            layout.seq_backbone_grid_step_row_at(grid.x + 2, cell.y + cell.h / 2),
            None,
            "row labels must not steal grid toggles"
        );
        let right_px = grid.x + grid.w - 1;
        assert_eq!(
            layout.seq_backbone_grid_step_row_at(right_px, cell.y + cell.h / 2),
            Some((crate::seq::BACKBONE_GRID_STEPS - 1, kick_row)),
            "right grid margin must hit last step"
        );
    }
}
