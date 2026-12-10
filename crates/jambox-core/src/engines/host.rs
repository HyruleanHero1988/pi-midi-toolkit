//! Glue between [`KeysEngineRegistry`] and [`JamboxEngine`](crate::JamboxEngine).

use super::registry::{KeysBackend, KeysEngineRegistry};

/// Snapshot exposed to the UI over status JSON (optional extension later).
#[derive(Debug, Clone, Default)]
pub struct KeysEngineHost {
    registry: KeysEngineRegistry,
}

impl KeysEngineHost {
    pub fn new() -> Self {
        Self {
            registry: KeysEngineRegistry::default(),
        }
    }

    pub fn backend(&self) -> KeysBackend {
        self.registry.active
    }

    pub fn routes_wavetable(&self) -> bool {
        matches!(self.registry.active, KeysBackend::Wavetable | KeysBackend::Space)
    }

    pub fn routes_fm(&self) -> bool {
        self.registry.active == KeysBackend::Fm
    }

    pub fn routes_br(&self) -> bool {
        self.registry.active == KeysBackend::Br
    }

    pub fn routes_clipper(&self) -> bool {
        self.registry.active == KeysBackend::Clipper
    }

    pub fn routes_love(&self) -> bool {
        self.registry.active == KeysBackend::Love
    }
}

impl KeysEngineHost {
    pub fn set_backend(&mut self, backend: KeysBackend) {
        self.registry.set_backend(backend);
    }

    pub fn set_clipper_engine(
        &mut self,
        id: super::clipper::ClipperEngineId,
        clipper: &mut super::clipper::ClipperSynth,
    ) {
        self.registry.set_clipper_engine(id, clipper);
    }
}