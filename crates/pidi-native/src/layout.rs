//! 800×480 hit-testing. Coordinates are pixels unless noted as 0..1 pad space.

use crate::browser::BrowserLayout;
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
    /// Toggle mono on ENG when Clipper ACID is selected (same chrome as FM MONO).
    EngMono,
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
    /// The track / song list on LIBRARY, DJ LOAD or SONGS (by mode).
    Browser(crate::browser::BrowserHit),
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
    LibraryBtn(usize),
    /// DJ: open the track picker for deck 0 (A) / 1 (B); double-tap restarts.
    DjLoad(u8),
    /// DJ: drag on a deck's waveform to seek.
    DjScrub(u8),
    /// DJ: cycle the next loop's length.
    DjLoopChip(u8),
    DjSlider(usize),
    /// DJ 2×4 grid, same cell order as the MPK Bank A pads.
    DjPad(usize),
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

// Per-mode impl Layout in layout/*.
mod arp;
mod br;
mod chords;
mod chrome;
mod dj;
mod drums;
mod eng;
mod fm;
mod fx;
mod home;
mod kaoss;
mod library;
mod map;
mod pads;
mod presets;
mod seq;
mod songs;
mod space;
mod synth;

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
    pub const HOME_HEADER_H: i32 = 36;
    pub const KAOSS_SET_WIPE_Y: i32 = 52;
    pub const KAOSS_SET_FX_Y: i32 = 108;
    pub const KAOSS_SET_SHOW_ALL_Y: i32 = 164;
    pub const KAOSS_SET_AXES_Y: i32 = 220;
    pub const KAOSS_SET_VIZ_Y: i32 = 288;
    pub const KAOSS_SET_COLOR_Y: i32 = 344;
    pub const KAOSS_SET_GRID_Y: i32 = 412;
    pub const KAOSS_SET_OUT_Y: i32 = 480;
    pub const KAOSS_SET_CHANNEL_Y: i32 = 552;
    pub const SYNTH_SLIDER_COUNT: usize = 5;
    pub const SPACE_SLIDER_COUNT: usize = jambox_core::SPACE_SLIDER_COUNT;
    pub const FM_OP_RADIUS: i32 = 32;
    pub const FM_SCOPE_W: i32 = 96;
    const FM_SLIDER_AREA_X: i32 = 420 + Self::FM_SCOPE_W + 12;
    const FM_SLIDER_AREA_W: i32 = SCREEN_W - 12 - Self::FM_SLIDER_AREA_X;
    pub const FM_SLIDER_COUNT: usize = 6;
    pub const BR_SLIDER_COUNT: usize = jambox_core::BR_SLIDERS_PER_PAGE;
    pub const BR_PAGE_COUNT: usize = 3;
    pub const ENG_SLIDER_COUNT: usize = jambox_core::CLIPPER_PARAM_COUNT;
    pub const SPACE_CAPTION_H: i32 = 18;
    const SPACE_ROW_GAP: i32 = 3;
    pub const FX_INSERT_COUNT: usize = 6;
    pub const FX_SLIDER_COUNT: usize = Self::FX_INSERT_COUNT;
    pub const EFFECTS_EDIT_W: i32 = 72;
    pub const PUNCH_PAD_COUNT: usize = 8;
    pub const KAOSS_PUNCH_STRIP_W: i32 = 56;
    pub const MIX_BUS_COUNT: usize = 6;
    pub const MIX_LIVE: usize = 0;
    pub const MIX_KIT: usize = 1;
    pub const MIX_SEQ_DRUM: usize = 2;
    pub const MIX_SEQ_KEY: usize = 3;
    pub const MIX_SEQ_KAOSS: usize = 4;
    pub const MIX_MIC: usize = 5;
    pub const MIX_SEQ: usize = Self::MIX_SEQ_KEY;
    pub const SYNTH_KEY_BASE: u8 = 60;
    pub const SYNTH_WHITE_COUNT: usize = 7;
    pub const SYNTH_OCTAVE_MIN: i8 = -3;
    pub const SYNTH_OCTAVE_MAX: i8 = 3;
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
    pub const KAOSS_PROG_FILTER_H: i32 = 36;
    pub const KAOSS_PICKER_HINT_H: i32 = 18;
    pub const LIBRARY_GRID_H: i32 = 112;
    pub const DJ_SLIDER_COUNT: usize = 8;
    pub const DJ_GRID_H: i32 = 112;
    const DJ_TOP: i32 = HUD_H + 4;
    const DJ_DECK_H: i32 = 84;
    const DJ_LOAD_W: i32 = 84;
    const DJ_SLIDER_H: i32 = 44;
    const fn dj_bpm_w() -> i32 {
        176
    }

    /// TEMPO % ("+12.1%"), between the title and the BPM.
    const DJ_TEMPO_W: i32 = 92;
    pub const MAP_PORT_ROWS: usize = 5;
    pub const ENV_SLIDER_COUNT: usize = 4;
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
    /// Browser UP / DOWN held down (pages after a moment).
    BrowserHold,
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
    fn every_browser_fits_its_page_and_fills_the_height() {
        use crate::browser::BrowserHit;
        let layout = Layout::new();
        let picker = layout.dj_picker_rect();
        assert!(picker.y + picker.h <= layout.dj_pad_cell(0).y);
        for (name, b, min_rows) in [
            ("library", layout.library_browser(), 6),
            ("dj", layout.dj_browser(), 6),
            ("songs", layout.song_browser(), 9),
        ] {
            assert_on_screen(name, b.rect);
            assert!(b.rows() >= min_rows, "{name}: {} rows", b.rows());
            let mut parts = vec![
                ("bar", b.top_bar()),
                ("header", b.header()),
                ("up", b.up()),
                ("down", b.down()),
            ];
            for row in 0..b.rows() {
                parts.push(("row", b.row(row)));
            }
            for (i, (a_label, a)) in parts.iter().enumerate() {
                assert!(a.intersection(b.rect) == Some(*a), "{name}: {a_label} {a:?} outside");
                for (b_label, c) in &parts[i + 1..] {
                    assert!(!a.intersects(*c), "{name}: {a_label} {a:?} overlaps {b_label} {c:?}");
                }
            }
            // No room left for another row: the list really fills the space.
            let last = b.row(b.rows() - 1);
            assert!(
                b.rect.y + b.rect.h - (last.y + last.h) < crate::browser::BrowserLayout::ROW_STEP,
                "{name}: empty space under the rows"
            );
            for part in [b.title(true), b.bar_button(), b.page_label()] {
                assert!(part.intersection(b.top_bar()) == Some(part));
            }
            assert!(!b.title(true).intersects(b.bar_button()));
            assert!(!b.bar_button().intersects(b.page_label()));
            assert!(!b.banner_headline().intersects(b.banner_warning()));
        }
        let centre = |r: Rect| (r.x + r.w / 2, r.y + r.h / 2);
        let b = layout.dj_browser();
        let (x, y) = centre(b.row(2));
        assert_eq!(layout.hit_dj_picker(x, y), Hit::Browser(BrowserHit::Row(2)));
        let (x, y) = centre(b.down());
        assert_eq!(layout.hit_dj_picker(x, y), Hit::Browser(BrowserHit::Down));
        let (x, y) = centre(b.bar_button());
        assert_eq!(layout.hit_dj_picker(x, y), Hit::Browser(BrowserHit::BarButton));
        let lib = layout.library_browser();
        let (x, y) = centre(lib.up());
        assert_eq!(layout.hit_library(x, y), Hit::Browser(BrowserHit::Up));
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
        let grid = layout.home_grid();
        let map_row = (map_idx / grid.cols) as i32;
        let scroll = (map_row * grid.cell_h).max(0);
        let home_map = layout.home_tile(map_idx, scroll);
        assert!(
            grid.viewport
                .contains(home_map.x + 4, home_map.y + home_map.h / 2),
            "MAP tile should be on-screen when scrolled"
        );
        assert_eq!(
            layout.hit_home(home_map.x + 4, home_map.y + 4, scroll),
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
            "settings tile should be reachable after scrolling ({} home tiles)",
            HOME_TILES.len()
        );
        let effects_idx = HOME_TILES
            .iter()
            .position(|(m, _, _)| *m == UiMode::Effects)
            .expect("EFFECTS tile");
        let effects_row = (effects_idx / grid.cols) as i32;
        let effects_scroll = (effects_row * grid.cell_h).max(0);
        let effects = layout.home_tile(effects_idx, effects_scroll);
        assert!(
            grid.viewport
                .contains(effects.x + 4, effects.y + effects.h / 2),
            "EFFECTS should be reachable after scrolling ({effects_scroll}px, {} home tiles)",
            HOME_TILES.len()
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
