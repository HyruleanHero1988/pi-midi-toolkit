//! Per-engine voice state carried in [`super::ClipperVoice`].

}

#[derive(Clone, Copy)]
struct ClipperVoice {
    active: bool,
    channel: u8,
    note: u8,
    recorded: bool,
    releasing: bool,
    pedal: bool,
    amp: f32,
    target: f32,
    env_peaked: bool,
    lofi: LofiVoiceState,
    noise: NoiseVoiceState,
    acid: AcidVoiceState,
    analog: AnalogVoiceState,
    strings: StringsVoiceState,
    phase: PhaseVoiceState,
    digital: DigitalVoiceState,
    formant: FormantVoiceState,
    drawbar: DrawbarVoiceState,
    trio: TrioVoiceState,
    wave: WaveVoiceState,
    juno: JunoVoiceState,
    vps: VpsVoiceState,
    terrain: TerrainVoiceState,
    macro_osc: MacroVoiceState,
    vector: VectorVoiceState,
    wseq: WseqVoiceState,
    phys: PhysVoiceState,
    sample: SampleVoiceState,
    grain: GrainVoiceState,
    hybrid: HybridVoiceState,
    fm6: Fm6VoiceState,
    fmx: FmxVoiceState,
}

impl ClipperVoice {
    fn silent() -> Self {
        Self {
            active: false,
            channel: 0,
            note: 0,
            recorded: false,
            releasing: false,
            pedal: false,
            amp: 0.0,
            target: 0.0,
            env_peaked: false,
            lofi: LofiVoiceState::default(),
            noise: NoiseVoiceState::default(),
            acid: AcidVoiceState::default(),
            analog: AnalogVoiceState::default(),
            strings: StringsVoiceState::default(),
            phase: PhaseVoiceState::default(),
            digital: DigitalVoiceState::default(),
            formant: FormantVoiceState::default(),
            drawbar: DrawbarVoiceState::default(),
            trio: TrioVoiceState::default(),
            wave: WaveVoiceState::default(),
            juno: JunoVoiceState::default(),
            vps: VpsVoiceState::default(),
            terrain: TerrainVoiceState::default(),
            macro_osc: MacroVoiceState::default(),
            vector: VectorVoiceState::default(),
            wseq: WseqVoiceState::default(),
            phys: PhysVoiceState::default(),
            sample: SampleVoiceState::default(),
            grain: GrainVoiceState::default(),
            hybrid: HybridVoiceState::default(),
            fm6: Fm6VoiceState::default(),
            fmx: FmxVoiceState::default(),
        }
    }
}

pub struct ClipperSynth {
    engine: ClipperEngineId,
    params: [u8; CLIPPER_PARAM_COUNT],
    voices: [ClipperVoice; MAX_CLIPPER_VOICES],
    scratch: [f32; MAX_CLIPPER_BLOCK],
    /// Pre-sized Q15 accumulator for DRAWBAR partials (no heap in render).
    drawbar_acc: [i32; MAX_CLIPPER_BLOCK],
    strings_lfo: StringsLfoState,
    /// Shared breath LFSR for FORMANT (`formant_nz` in eng_formant.c).
    formant_nz: i32,
    /// Per-part DRAWBAR track state (`drw_t`).
    drawbar: DrawbarTrkState,
    /// Per-part MACRO swarm tick (`mac_t`).
    macro_shared: MacroSharedState,
    /// PHYS DaisySP/Rings arena (3 slots; 2 for SYMP).
    phys_arena: PhysArena,
    grain_arena: GrainArena,
    fm6_part: Fm6PartState,
    /// Clipper `V_UNISON` voice count (1 = poly / mono single; 2..=8 stacks).
    unison_n: u8,
    /// LCG seed for `unison_spread` (Clipper `voice.c`).
    unison_seed: u32,
    /// ACID: Clipper mono stack (`voice.c` `mono_stack` / `nmono` / `mono_note`).
    acid_mono_stack: [u8; 8],
    acid_nmono: u8,
    acid_mono_note: u8,
    acid_voice_mode: AcidVoiceMode,
    /// Like FM `mono`: true = last-note-wins Clipper mono (default); false = poly voices.
    acid_mono: bool,
    /// Clipper `P_GLIDE` (0 = slides only via `slide_glide` / SLIDE_T). Mono-only (FM rule).
    acid_glide: u8,
    /// Clipper `P_GLMODE`: true = TIME (factory ACID default).
    acid_glmode_time: bool,
    /// Sequencer slide flag (`slide_glide`).
    acid_slide_glide: bool,
    /// Clipper track `P_FMODEL` (FX > FILTER > MODL) for ANALOG / WAVE / VECTOR.
    filter_model: i32,
    sustain: bool,
    level: f32,
    serial: u64,
    attack_sec: f32,
    decay_sec: f32,
    sustain_level: f32,
    release_sec: f32,
}

impl Default for ClipperSynth {
    fn default() -> Self {
        Self::new(ClipperEngineId::Lofi)
    }
}

impl ClipperSynth {
    pub fn new(engine: ClipperEngineId) -> Self {
        let params = engine.default_params();
        Self {
            engine,
            params,
            voices: [ClipperVoice::silent(); MAX_CLIPPER_VOICES],
            scratch: [0.0; MAX_CLIPPER_BLOCK],
            drawbar_acc: [0; MAX_CLIPPER_BLOCK],
            strings_lfo: StringsLfoState::default(),
            formant_nz: 0x2545_F491u32 as i32,
            drawbar: DrawbarTrkState::default(),
            macro_shared: MacroSharedState::default(),
            phys_arena: PhysArena::default(),
            grain_arena: GrainArena::default(),
            fm6_part: Fm6PartState::default(),
            unison_n: 1,
            unison_seed: 0x0123_4567,
            acid_mono_stack: [0; 8],
            acid_nmono: 0,
            acid_mono_note: 0,
            acid_voice_mode: AcidVoiceMode::Legato,
            acid_mono: true,
            acid_glide: 0,
            acid_glmode_time: true,
            acid_slide_glide: false,
            filter_model: FM_SVF,
            sustain: false,
            level: 0.85,
            serial: 0,
            attack_sec: 0.01,
            decay_sec: 0.2,
            sustain_level: 0.75,
            release_sec: 0.15,
        }
    }

    pub fn engine(&self) -> ClipperEngineId {
        self.engine
    }

    pub fn params(&self) -> [u8; CLIPPER_PARAM_COUNT] {
        self.params
    }

    pub fn param_labels(&self) -> [&'static str; CLIPPER_PARAM_COUNT] {
        self.engine.param_labels()
    }

    pub fn set_engine(&mut self, id: ClipperEngineId) {
        if self.engine != id {
            self.prepare_switch(id);
        }
    }

    pub fn prepare_switch(&mut self, id: ClipperEngineId) {
        self.all_notes_off();
        self.engine = id;
        self.params = id.default_params();
        self.acid_nmono = 0;
        self.acid_mono_note = 0;
        self.acid_slide_glide = false;
        self.filter_model = FM_SVF;
        self.phys_arena = PhysArena::default();
        self.grain_arena = GrainArena::default();
        self.fm6_part = Fm6PartState::default();
        // Factory ACID: mono→V_LEGATO, GLMODE TIME, GLIDE 0 (slides use SLIDE_T).
        if id == ClipperEngineId::Acid {
            self.acid_voice_mode = AcidVoiceMode::Legato;
            self.acid_mono = true;
            self.acid_glmode_time = true;
            self.acid_glide = 0;
        }
    }

    /// ACID: Clipper `V_LEGATO` (default) vs `V_MONO` retrigger. Applies in mono mode only.
    pub fn set_acid_voice_mode(&mut self, mode: AcidVoiceMode) {
        self.acid_voice_mode = mode;
    }

    /// Like FM [`crate::FmSynth::mono`]: true = Clipper mono lead (default).
    pub fn acid_mono(&self) -> bool {
        self.acid_mono
    }

    /// Like FM [`crate::FmSynth::set_mono`]. Glide/legato stack only while mono.
    pub fn set_acid_mono(&mut self, on: bool) {
        if self.acid_mono == on {
            return;
        }
        self.acid_mono = on;
        self.acid_nmono = 0;
        self.acid_mono_note = 0;
        self.acid_slide_glide = false;
        if on {
            // Drop to a single live voice so mono doesn't stack leftovers (FM pattern).
            let mut kept = false;
            for v in self.voices.iter_mut() {
                if !v.active || v.recorded {
                    continue;
                }
                if !kept && !v.releasing {
                    kept = true;
                    self.acid_mono_note = v.note;
                    self.acid_mono_stack[0] = v.note;
                    self.acid_nmono = 1;
                    continue;
                }
                v.releasing = true;
                v.target = 0.0;
                v.acid.gate = false;
            }
        }
    }

    /// ACID: Clipper `P_GLIDE` 0..=127. Mono-only (ignored while poly, matching FM).
    pub fn set_acid_glide(&mut self, glide: u8) {
        self.acid_glide = glide.min(127);
    }

    /// ACID: Clipper sequencer `slide_glide` (acid-style TIME slide when GLIDE=0).
    pub fn set_acid_slide_glide(&mut self, on: bool) {
        self.acid_slide_glide = on;
    }

    pub fn set_filter_model(&mut self, model: i32) {
        self.filter_model = fm_model_clamp(model);
    }

    pub fn filter_model(&self) -> i32 {
        self.filter_model
    }

    pub fn set_param(&mut self, index: usize, unit: f32) {
        if index >= CLIPPER_PARAM_COUNT {
            return;
        }
        self.params[index] = (unit.clamp(0.0, 1.0) * 127.0).round() as u8;
    }

    pub fn set_level(&mut self, unit: f32) {
        self.level = unit.clamp(0.0, 1.0);
    }

    pub fn set_envelope(&mut self, attack: f32, decay: f32, sustain: f32, release: f32) {
        self.attack_sec = attack;
        self.decay_sec = decay;
        self.sustain_level = sustain;
        self.release_sec = release;
    }

    /// Clipper track voice mode `V_UNISON`: stack 1..=8 voices on each note-on.
    pub fn set_unison(&mut self, n: u8) {
        self.unison_n = n.clamp(1, MAX_CLIPPER_VOICES as u8);
    }

    pub fn set_sustain(&mut self, on: bool) {
        self.sustain = on;
    }

    pub fn active_count(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    pub fn note_on(&mut self, channel: u8, note: u8, velocity: u8) {
        self.start_note(channel, note, velocity, false, MixSource::Live);
    }

    pub fn note_off_latched(&mut self, channel: u8, note: u8, _bend: f32) {
        self.release_note(channel, note, false);
    }

    pub fn all_notes_off(&mut self) {
        for v in self.voices.iter_mut() {
            if v.active {
                v.releasing = true;
                v.target = 0.0;
                v.acid.gate = false;
            }
        }
        self.acid_nmono = 0;
        self.acid_mono_note = 0;
        self.acid_slide_glide = false;
    }

    pub fn all_notes_off_live(&mut self) {
        for v in self.voices.iter_mut() {
            if v.active && !v.recorded {
                v.releasing = true;
                v.target = 0.0;
            }
        }
    }

    fn start_note(&mut self, channel: u8, note: u8, velocity: u8, recorded: bool, _mix: MixSource) {
        if velocity == 0 {
            self.release_note(channel, note, recorded);
            return;
        }
        if !self.engine.is_ported() {
            return;
        }
        if self.engine == ClipperEngineId::Acid {
            if self.acid_mono {
                self.acid_start_note(channel, note, velocity, recorded);
            } else {
                self.acid_poly_start_note(channel, note, velocity, recorded);
            }
            return;
        }
        self.serial = self.serial.wrapping_add(1);
        let target = (velocity as f32 / 127.0).clamp(0.05, 1.0);
        if let Some(i) = self.find_voice(channel, note, recorded) {
            let v = &mut self.voices[i];
            v.target = target;
            v.releasing = false;
            v.pedal = false;
            return;
        }
        let other_held = self.engine == ClipperEngineId::Drawbar
            && self.voices.iter().any(|v| {
                v.active
                    && !v.releasing
                    && v.target > 0.0
                    && !(v.channel == channel && v.note == note)
            });
        let nv = if matches!(
            self.engine,
            ClipperEngineId::Strings
                | ClipperEngineId::Lofi
                | ClipperEngineId::Noise
                | ClipperEngineId::Analog
                | ClipperEngineId::Phase
                | ClipperEngineId::Digital
                | ClipperEngineId::Trio
                | ClipperEngineId::Wave
                | ClipperEngineId::Juno
                | ClipperEngineId::Vps
                | ClipperEngineId::Terrain
                | ClipperEngineId::Macro
                | ClipperEngineId::Vector
                | ClipperEngineId::Wseq
                | ClipperEngineId::Sample
        ) {
            self.unison_n.max(1)
        } else {
            1
        };
        // Clipper UNISON: level about the same sum for 8 or 4 voices at random phases.
        let voice_target = if nv >= MAX_CLIPPER_VOICES as u8 {
            target * 0.36
        } else if nv > 1 {
            target * 0.5
        } else {
            target
        };
        for ui in 0..nv {
            let slot = self.alloc_voice();
            // Precompute PHYS arena index before exclusive borrow of `voices[slot]`.
            let phys_arena_slot = if self.engine == ClipperEngineId::Phys {
                let md = self.params[0] % 4;
                let poly = if md == 3 { 2usize } else { 3usize };
                let mut arena_slot = 0u8;
                let mut found = false;
                for s in 0..poly {
                    let used = self.voices.iter().enumerate().any(|(vi, ov)| {
                        vi != slot && ov.active && ov.phys.slot == s as u8
                    });
                    if !used {
                        arena_slot = s as u8;
                        found = true;
                        break;
                    }
                }
                if !found {
                    arena_slot = 0;
                }
                Some(arena_slot)
            } else {
                None
            };
            {
                let v = &mut self.voices[slot];
                *v = ClipperVoice::silent();
                v.active = true;
                v.channel = channel;
                v.note = note;
                v.recorded = recorded;
                v.target = voice_target;
                v.amp = 0.0;
            }
            if self.engine == ClipperEngineId::Phys {
                let arena_slot = phys_arena_slot.unwrap_or(0) as usize;
                self.unison_seed = self
                    .unison_seed
                    .wrapping_mul(1_664_525)
                    .wrapping_add(1_013_904_223);
                let seed = self.unison_seed;
                phys_note_on(
                    &mut self.phys_arena,
                    &mut self.voices[slot].phys,
                    &self.params,
                    arena_slot,
                    true,
                    seed,
                );
            }
            let v = &mut self.voices[slot];
            match self.engine {
                ClipperEngineId::Phys => {}
                ClipperEngineId::Grain => {
                    // slot index among active grain voices approx ui
                    grain_note_on(
                        &mut self.grain_arena,
                        &mut v.grain,
                        &self.params,
                        note,
                        ui as usize,
                        true,
                    );
                }
                ClipperEngineId::Sample => {
                    sample_note_on(&mut v.sample, &self.params, note, true);
                    if ui > 0 {
                        self.unison_seed = self
                            .unison_seed
                            .wrapping_mul(1_664_525)
                            .wrapping_add(1_013_904_223);
                        let seed = self.unison_seed;
                        let pitch16 = note as i32 * 16;
                        sample_spread(&mut v.sample, &self.params, pitch16, seed);
                    }
                }
                ClipperEngineId::Hybrid => {
                    let from_silence = v.amp < 1e-4;
                    hybrid_note_on(&mut v.hybrid, &self.params, from_silence);
                    if ui > 0 {
                        self.unison_seed = self
                            .unison_seed
                            .wrapping_mul(1_664_525)
                            .wrapping_add(1_013_904_223);
                        hybrid_spread(&mut v.hybrid, self.unison_seed);
                    }
                }
                ClipperEngineId::Fm6 => {
                    let from_silence = v.amp < 1e-4;
                    fm6_note_on(
                        &mut self.fm6_part,
                        &mut v.fm6,
                        &self.params,
                        note,
                        velocity,
                        from_silence,
                    );
                    if ui > 0 {
                        self.unison_seed = self
                            .unison_seed
                            .wrapping_mul(1_664_525)
                            .wrapping_add(1_013_904_223);
                        let seed = self.unison_seed;
                        fm6_spread(&mut v.fm6, &self.fm6_part, seed, note as i32 * 16);
                    }
                }
                ClipperEngineId::Fmx => {
                    let from_silence = v.amp < 1e-4;
                    fmx_note_on(&mut v.fmx, &self.params, from_silence);
                    if ui > 0 {
                        self.unison_seed = self
                            .unison_seed
                            .wrapping_mul(1_664_525)
                            .wrapping_add(1_013_904_223);
                        fmx_spread(&mut v.fmx, self.unison_seed);
                    }
                }
                ClipperEngineId::Lofi => {
                    lofi_note_on(&mut v.lofi, self.params[3]);
                    if ui > 0 {
                        self.unison_seed = self
                            .unison_seed
                            .wrapping_mul(1_664_525)
                            .wrapping_add(1_013_904_223);
                        let seed = self.unison_seed;
                        lofi_spread(&mut v.lofi, seed);
                    }
                }
                ClipperEngineId::Noise => {
                    noise_note_on(&mut v.noise, note);
                    if ui > 0 {
                        self.unison_seed = self
                            .unison_seed
                            .wrapping_mul(1_664_525)
                            .wrapping_add(1_013_904_223);
                        let seed = self.unison_seed;
                        noise_spread(&mut v.noise, seed);
                    }
