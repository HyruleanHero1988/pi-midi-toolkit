use super::*;
use super::helpers::*;

pub(crate) struct BrowserView<'a> {
    pub(crate) layout: crate::browser::BrowserLayout,
    /// `None`: the page draws the title area itself (LIBRARY copy banner).
    pub(crate) title: Option<(String, u32)>,
    pub(crate) bar_button: Option<String>,
    pub(crate) columns: &'a [crate::browser::Column],
    pub(crate) len: usize,
    pub(crate) selected: usize,
    pub(crate) empty: &'a str,
}
pub(crate) fn draw_library(scene: &mut Scene, model: &NativeModel) {
    use crate::browser::{ARTIST, LENGTH, STATUS, TITLE};
    let layout = model.layout;
    let lib = &model.library;
    let usb = lib.source == crate::library::LibrarySource::Usb;
    let columns: &[crate::browser::Column] = if usb {
        &[ARTIST, TITLE, LENGTH, STATUS]
    } else {
        &[ARTIST, TITLE, LENGTH]
    };
    let transfer = lib.transfer_view();
    let title = format!(
        "{}  {} TRACKS  SORT {}",
        lib.source_short(),
        lib.entries.len(),
        lib.sort.label().to_uppercase()
    );
    let view = BrowserView {
        layout: layout.library_browser(),
        title: transfer.is_none().then_some((title, 0xfbf1c7)),
        bar_button: None,
        columns,
        len: lib.entries.len(),
        selected: lib.selected,
        empty: if usb {
            "No tracks on this USB stick"
        } else {
            "No tracks yet: plug in a USB stick and COPY"
        },
    };
    helpers::draw_browser(
        scene,
        &view,
        |idx| {
            let (artist, title, length) = lib.row_columns(idx);
            let status = lib.row_status(idx);
            vec![
                (artist, 0xd5c4a1),
                (title, 0xfbf1c7),
                (length, 0xd5c4a1),
                (status.label().to_string(), library_status_color(status)),
            ]
        },
        |_, selected| browser_fill(selected),
    );
    if let Some(view) = transfer {
        library::draw_library_transfer(scene, model, &view);
    }
    for index in 0..8 {
        let cell = layout.library_btn_cell(index);
        let flash = model.library_btn_flash[index];
        scene.fill_rect(cell, library_btn_color(index, flash, lib));
        let label = library_btn_label(index, lib);
        let fg = if library_btn_disabled(index, lib) {
            0x928374
        } else {
            0xffffff
        };
        scene.text_centered(cell, label, fg, 2);
    }
}
pub(crate) fn draw_library_transfer(
    scene: &mut Scene,
    model: &NativeModel,
    view: &crate::library::TransferView,
) {
    use crate::library::TransferKind;
    let b = model.layout.library_browser();
    let headline_color = match view.kind {
        TransferKind::Copying | TransferKind::Ejecting => 0xfabd2f,
        TransferKind::Cancelling => 0xd5c4a1,
        TransferKind::Safe => 0x8ec07c,
        TransferKind::Failed => 0xfb4934,
    };
    if view.keep_usb_in {
        text_in(scene, b.banner_headline(), &view.headline, headline_color, 2);
        text_right(scene, b.banner_warning(), "DO NOT REMOVE USB", 0xfb4934, 2);
    } else {
        text_in(scene, b.title(false), &view.headline, headline_color, 2);
    }
    if matches!(view.kind, TransferKind::Copying | TransferKind::Cancelling) {
        for (bar, frac) in [view.file, view.overall].into_iter().enumerate() {
            let track = b.banner_bar(bar);
            scene.fill_rect(track, 0x3c3836);
            let fill = (track.w as f32 * frac.clamp(0.0, 1.0)).round() as i32;
            if fill > 0 {
                scene.fill_rect(
                    Rect {
                        w: fill,
                        ..track
                    },
                    if bar == 0 { 0xfabd2f } else { 0x8ec07c },
                );
            }
        }
    }
}
