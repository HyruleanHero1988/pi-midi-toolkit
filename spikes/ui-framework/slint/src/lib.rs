//! Slint comparison spike helpers (history stack + mock engine state).

slint::include_modules!();

#[derive(Debug, Clone)]
pub struct NavStack {
    stack: Vec<&'static str>,
}

impl Default for NavStack {
    fn default() -> Self {
        Self {
            stack: vec!["home"],
        }
    }
}

impl NavStack {
    pub fn page(&self) -> &'static str {
        self.stack.last().copied().unwrap_or("home")
    }

    pub fn can_back(&self) -> bool {
        self.stack.len() > 1
    }

    pub fn open_fx(&mut self) {
        if self.page() != "fx" {
            self.stack.push("fx");
        }
    }

    pub fn back(&mut self) {
        if self.stack.len() > 1 {
            self.stack.pop();
        }
    }
}

#[derive(Debug, Clone)]
pub struct MockEngine {
    pub preset: String,
    pub peak: f32,
    pub reverb_size: f32,
    pub delay_time: f32,
}

impl Default for MockEngine {
    fn default() -> Self {
        Self {
            preset: "mock preset".into(),
            peak: 0.12,
            reverb_size: 0.45,
            delay_time: 0.28,
        }
    }
}

impl MockEngine {
    /// Slider → engine, then engine → UI peak (same contract as the web mock).
    pub fn set_reverb(&mut self, value: f32) {
        self.reverb_size = value.clamp(0.0, 1.0);
        self.peak = (0.15 + self.reverb_size * 0.7).min(1.0);
    }
}

pub fn apply_nav(ui: &App, nav: &NavStack) {
    ui.set_page(nav.page().into());
    ui.set_can_back(nav.can_back());
}

pub fn apply_engine(ui: &App, eng: &MockEngine) {
    ui.set_preset_label(eng.preset.clone().into());
    ui.set_peak(eng.peak);
    ui.set_reverb_size(eng.reverb_size);
    ui.set_delay_time(eng.delay_time);
}
