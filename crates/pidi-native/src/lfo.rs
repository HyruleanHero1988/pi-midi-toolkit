//! LFO mode — engine owns modulation; this page edits specs and routes.

use jambox_core::{
    free_hz_from_unit, sync_label, LfoRateMode, LfoRetrigger, LfoRoute, LfoSession, LfoShape,
    LfoSpec, ModDest, LFO_COUNT, MAX_ROUTES_PER_LFO,
};

use crate::client::Outbox;

#[derive(Debug, Clone)]
pub struct LfoUiState {
    pub session: LfoSession,
    /// Destination picker cycles on ADD ROUTE.
    pub add_dest_ix: usize,
}

impl Default for LfoUiState {
    fn default() -> Self {
        let mut session = LfoSession::default();
        // Demo-friendly default: slow filter-ish sweep on kit tone.
        session.lfos[0].enabled = true;
        session.lfos[0].rate_mode = LfoRateMode::Sync;
        session.lfos[0].rate = 0.15;
        session.lfos[0].depth = 0.55;
        session.lfos[0].routes[0] = LfoRoute {
            dest: ModDest::DrumTone as u16,
            amount: 0.45,
        };
        Self {
            session,
            add_dest_ix: 0,
        }
    }
}

impl LfoUiState {
    pub fn selected(&self) -> usize {
        self.session.selected.min((LFO_COUNT - 1) as u8) as usize
    }

    pub fn spec(&self) -> &LfoSpec {
        &self.session.lfos[self.selected()]
    }

    pub fn spec_mut(&mut self) -> &mut LfoSpec {
        let i = self.selected();
        &mut self.session.lfos[i]
    }

    pub fn select(&mut self, index: usize) {
        self.session.selected = index.min(LFO_COUNT - 1) as u8;
    }

    pub fn shape_label(shape: LfoShape) -> &'static str {
        match shape {
            LfoShape::Sine => "SINE",
            LfoShape::Triangle => "TRI",
            LfoShape::SawUp => "SAW+",
            LfoShape::SawDown => "SAW-",
            LfoShape::Square => "SQR",
            LfoShape::SampleHold => "S&H",
            LfoShape::SmoothRandom => "RAND",
        }
    }

    pub fn rate_label(spec: &LfoSpec) -> String {
        match spec.rate_mode {
            LfoRateMode::Free => format!("{:.2} Hz", free_hz_from_unit(spec.rate)),
            LfoRateMode::Sync => sync_label(spec.rate).to_string(),
        }
    }

    pub fn push_all(&self, outbox: &mut Outbox) {
        for (i, spec) in self.session.lfos.iter().enumerate() {
            self.push_spec(i, spec, outbox);
            for (slot, route) in spec.routes.iter().enumerate() {
                if route.is_active() {
                    if let Some(dest) = ModDest::from_u16(route.dest) {
                        outbox.set_lfo_route(i as u8, slot as u8, dest.wire(), route.amount);
                    }
                } else {
                    outbox.clear_lfo_route(i as u8, slot as u8);
                }
            }
        }
    }

    pub fn push_spec(&self, index: usize, spec: &LfoSpec, outbox: &mut Outbox) {
        outbox.set_lfo(
            index as u8,
            spec.enabled,
            spec.shape as u8,
            match spec.rate_mode {
                LfoRateMode::Free => 0,
                LfoRateMode::Sync => 1,
            },
            spec.rate,
            spec.depth,
            spec.phase,
            spec.bipolar,
            spec.retrigger == LfoRetrigger::Note,
        );
    }

    pub fn cycle_shape(&mut self, outbox: &mut Outbox) {
        let i = self.selected();
        let cur = self.session.lfos[i].shape as usize;
        let next = LfoShape::ALL[(cur + 1) % LfoShape::ALL.len()];
        self.session.lfos[i].shape = next;
        self.push_spec(i, &self.session.lfos[i], outbox);
    }

    pub fn add_route(&mut self, outbox: &mut Outbox) {
        let dest = ADD_DEST_CYCLE[self.add_dest_ix % ADD_DEST_CYCLE.len()];
        self.add_dest_ix = self.add_dest_ix.wrapping_add(1);
        let lfo = self.selected();
        let slot = self
            .session
            .lfos[lfo]
            .routes
            .iter()
            .position(|r| !r.is_active())
            .unwrap_or(MAX_ROUTES_PER_LFO - 1);
        self.session.lfos[lfo].routes[slot] = LfoRoute {
            dest: dest as u16,
            amount: 0.5,
        };
        outbox.set_lfo_route(lfo as u8, slot as u8, dest.wire(), 0.5);
    }

    pub fn clear_route(&mut self, slot: usize, outbox: &mut Outbox) {
        let lfo = self.selected();
        self.session.lfos[lfo].routes[slot] = LfoRoute::default();
        outbox.clear_lfo_route(lfo as u8, slot as u8);
    }
}

/// Pick list order for ADD ROUTE (Kaoss-class targets + drums + clipper K1).
pub const ADD_DEST_CYCLE: [ModDest; 10] = [
    ModDest::Tone,
    ModDest::Sweep,
    ModDest::Width,
    ModDest::VoiceDrive,
    ModDest::DrumTone,
    ModDest::DrumGroupDelayFb,
    ModDest::DrumGroupDrive,
    ModDest::VoiceDelayMix,
    ModDest::ClipperK1,
    ModDest::ClipperK2,
];