use crate::br::{BR_PAGE_LABELS, BR_SLIDER_LABELS, BR_SLIDERS_PER_PAGE};
use crate::engines::ClipperEngineId;
use crate::engines::{clipper_engine_meta, CLIPPER_PARAM_COUNT};
use crate::kaoss::{KAOSS_SCALES, NOTE_NAMES};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipperEngineUiBundle {
    pub name: String,
    pub clipper_index: u8,
    pub ported: bool,
    pub param_labels: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiMetadataBundle {
    pub note_names: Vec<String>,
    pub kaoss_scale_labels: Vec<String>,
    pub kaoss_scale_curated: Vec<bool>,
    pub br_page_labels: Vec<String>,
    pub br_slider_labels: Vec<Vec<String>>,
    pub clipper_engines: Vec<ClipperEngineUiBundle>,
}

pub fn ui_metadata_bundle() -> UiMetadataBundle {
    let kaoss_scale_labels = KAOSS_SCALES.iter().map(|s| s.label.to_string()).collect();
    let kaoss_scale_curated = KAOSS_SCALES.iter().map(|s| s.curated).collect();
    let br_page_labels = BR_PAGE_LABELS.iter().map(|s| s.to_string()).collect();
    let br_slider_labels = BR_SLIDER_LABELS.iter().map(|page| page.iter().take(BR_SLIDERS_PER_PAGE).map(|s| s.to_string()).collect()).collect();
    let clipper_engines = (0..ClipperEngineId::COUNT).map(|i| {
        let id = ClipperEngineId::from_index(i);
        let meta = clipper_engine_meta(id);
        ClipperEngineUiBundle {
            name: meta.name.to_string(), clipper_index: meta.clipper_index, ported: meta.ported,
            param_labels: id.param_labels().iter().take(CLIPPER_PARAM_COUNT).map(|s| s.to_string()).collect(),
        }
    }).collect();
    UiMetadataBundle { note_names: NOTE_NAMES.iter().map(|s| s.to_string()).collect(), kaoss_scale_labels, kaoss_scale_curated, br_page_labels, br_slider_labels, clipper_engines }
}
