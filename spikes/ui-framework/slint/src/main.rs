//! Host-window preview for the Slint comparison spike.

use pidi_ui_slint_spike::{apply_engine, apply_nav, MockEngine, NavStack, App};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::rc::Rc;

fn main() -> Result<(), slint::PlatformError> {
    let ui = App::new()?;
    let nav = Rc::new(RefCell::new(NavStack::default()));
    let eng = Rc::new(RefCell::new(MockEngine::default()));

    apply_nav(&ui, &nav.borrow());
    apply_engine(&ui, &eng.borrow());

    {
        let ui_weak = ui.as_weak();
        let nav = nav.clone();
        ui.on_go_back(move || {
            nav.borrow_mut().back();
            if let Some(ui) = ui_weak.upgrade() {
                apply_nav(&ui, &nav.borrow());
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        let nav = nav.clone();
        ui.on_open_fx(move || {
            nav.borrow_mut().open_fx();
            if let Some(ui) = ui_weak.upgrade() {
                apply_nav(&ui, &nav.borrow());
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        let eng = eng.clone();
        ui.on_reverb_changed(move |value| {
            eng.borrow_mut().set_reverb(value);
            if let Some(ui) = ui_weak.upgrade() {
                apply_engine(&ui, &eng.borrow());
            }
        });
    }
    {
        let eng = eng.clone();
        ui.on_delay_changed(move |value| {
            eng.borrow_mut().delay_time = value.clamp(0.0, 1.0);
        });
    }

    ui.run()
}
