//! Headless Slint comparison smoke: history stack + slider → peak update.
//! Uses slint-testing; no Pi and no display required.

use pidi_ui_slint_spike::{apply_engine, apply_nav, MockEngine, NavStack, App};

#[test]
fn history_back_returns_home() {
    let mut nav = NavStack::default();
    assert_eq!(nav.page(), "home");
    assert!(!nav.can_back());
    nav.open_fx();
    assert_eq!(nav.page(), "fx");
    assert!(nav.can_back());
    nav.back();
    assert_eq!(nav.page(), "home");
    assert!(!nav.can_back());
}

#[test]
fn slider_updates_engine_peak() {
    let mut eng = MockEngine::default();
    let before = eng.peak;
    eng.set_reverb(0.8);
    assert!((eng.reverb_size - 0.8).abs() < f32::EPSILON);
    assert!(eng.peak > before);
}

#[test]
fn ui_properties_round_trip() {
    i_slint_backend_testing::init_no_event_loop();
    let ui = App::new().expect("create App");
    let nav = NavStack::default();
    let mut eng = MockEngine::default();
    apply_nav(&ui, &nav);
    apply_engine(&ui, &eng);
    assert_eq!(ui.get_page(), "home");
    assert!(!ui.get_can_back());
    assert_eq!(ui.get_preset_label(), "mock preset");

    let mut nav = nav;
    nav.open_fx();
    eng.set_reverb(0.7);
    apply_nav(&ui, &nav);
    apply_engine(&ui, &eng);
    assert_eq!(ui.get_page(), "fx");
    assert!(ui.get_can_back());
    assert!((ui.get_reverb_size() - 0.7).abs() < 0.001);
    assert!(ui.get_peak() > 0.2);
}
