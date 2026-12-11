//! Pure MIDI transform logic — no device I/O.
//!
//! Designed for a tight hot path: processors take an event and return zero or more
//! output events without allocating when possible (small fixed buffers / inline).

mod assign;
mod controller;
mod event;
mod ports;
mod preset;
mod process;
mod route;
mod stuck;
mod transpose;
mod zone;

pub use assign::{
    stick_x_amount, stick_y_amount, MidiDest, MidiSource, StickRange, STICK_DISTANCE_DEADZONE,
};
pub use controller::{
    apply_default_overlay_dirs, apply_knob_cc, apply_overlay_dir, builtin_profiles,
    installed_profiles, is_wire_pad_channel, merge_profile_json, mpk_knob_ccs,
    mpk_note_for_phrase_cell, mpk_phrase_notes, mpk_punch_pad_notes, profile_for_port_name,
    profile_for_port_name_in, relative_cc_delta, sequential_phrase_notes, ControllerProfile,
    KnobEncoding, WIRE_PAD_CHANNEL,
};
pub use event::{Channel, MidiEvent, Note, Velocity};
pub use ports::{
    cycle_port_filter, hardware_keybed_present, is_virtual_port_name, matching_port_names,
    on_screen_keys_visible, pick_port_name, pick_thru_output_name, port_looks_like_controller_io,
    port_looks_like_keybed, short_port_label,
};
pub use preset::{
    fanout_dest_mask, fanout_is_identity, format_fanout_targets, toggle_fanout_bit, CcMapEntry,
    ChannelMapMode, EnginePreset, MessageFilter, PortsConfig, PresetError, VelocityConfig,
};
pub use process::{
    lookup_cc, process_event, process_event_full, process_event_with_transpose, ProcessOutput,
    ProcessorChain, VelocityRuntime, MAX_CC_MAP, MAX_OUT,
};
pub use route::{
    destination_needles_for_input, resolve_destination_ports, resolve_source_ports, RouteConfig,
    MAX_ROUTES,
};
pub use stuck::ActiveNotes;
pub use transpose::{transpose_clamp, TransposeState, DRUM_CHANNEL};
pub use zone::{ZoneConfig, ZoneState, MAX_ZONES};
