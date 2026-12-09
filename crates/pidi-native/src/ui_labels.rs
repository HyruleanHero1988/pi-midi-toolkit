use jambox_core::ui_metadata_bundle;
use jambox_protocol::{ClipperEngineUiMeta, UiMetadataReply};
pub fn bootstrap_ui_metadata() -> UiMetadataReply {
    let b = ui_metadata_bundle();
    UiMetadataReply {
        note_names: b.note_names, kaoss_scale_labels: b.kaoss_scale_labels, kaoss_scale_curated: b.kaoss_scale_curated,
        br_page_labels: b.br_page_labels, br_slider_labels: b.br_slider_labels,
        clipper_engines: b.clipper_engines.into_iter().map(|e| ClipperEngineUiMeta { name: e.name, clipper_index: e.clipper_index, ported: e.ported, param_labels: e.param_labels }).collect(),
    }
}
