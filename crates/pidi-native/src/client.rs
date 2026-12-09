//! Line-delimited JSON client with a reliable-edge queue and latest-XY mailbox.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::Path;
use std::time::{Duration, Instant};

use jambox_protocol::{
    AudioDevicesReply, MidiNotice, MidiPortsReply, RepeatDivision, RepeatPhase, Request, Response,
    ScopeReply, StatusReply, TouchPhase, WireClipEvent, WireClipVoice, PROTOCOL_VERSION,
};
use tracing::{info, warn};

#[cfg(unix)]
use std::os::unix::net::UnixStream;

enum Stream {
    #[cfg(unix)]
    Unix(UnixStream),
    Tcp(TcpStream),
}

impl Stream {
    fn try_clone(&self) -> std::io::Result<Stream> {
        match self {
            #[cfg(unix)]
            Self::Unix(s) => Ok(Self::Unix(s.try_clone()?)),
            Self::Tcp(s) => Ok(Self::Tcp(s.try_clone()?)),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            #[cfg(unix)]
            Self::Unix(s) => s.write(buf),
            Self::Tcp(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            #[cfg(unix)]
            Self::Unix(s) => s.flush(),
            Self::Tcp(s) => s.flush(),
        }
    }
}

impl std::io::Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            #[cfg(unix)]
            Self::Unix(s) => s.read(buf),
            Self::Tcp(s) => s.read(buf),
        }
    }
}

/// Outgoing control traffic. Edges are FIFO; moves overwrite by gesture.
#[derive(Default)]
pub struct Outbox {
    reliable: VecDeque<Request>,
    moves: Vec<(u32, Request)>,
}

impl Outbox {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn touch(&mut self, gesture: u32, phase: TouchPhase, x: f32, y: f32, channel: u8) {
        let request = Request::Touch {
            gesture,
            phase,
            x,
            y,
            channel: channel & 0x0f,
            velocity: 110,
        };
        match phase {
            TouchPhase::Move => self.push_move(gesture, request),
            TouchPhase::Up | TouchPhase::Cancel => {
                self.moves.retain(|(g, _)| *g != gesture);
                self.reliable.push_back(request);
            }
            TouchPhase::Down => self.reliable.push_back(request),
        }
    }

    pub fn repeat(
        &mut self,
        gesture: u32,
        phase: RepeatPhase,
        note: u8,
        channel: u8,
        velocity: u8,
        division: RepeatDivision,
    ) {
        self.reliable.push_back(Request::Repeat {
            gesture,
            phase,
            note,
            channel,
            velocity,
            division,
        });
    }

    pub fn note_on(&mut self, channel: u8, note: u8, velocity: u8) {
        self.reliable.push_back(Request::NoteOn {
            channel,
            note,
            velocity,
        });
    }

    pub fn note_off(&mut self, channel: u8, note: u8) {
        self.reliable.push_back(Request::NoteOff { channel, note });
    }

    pub fn synth(&mut self, param: &str, value: f32) {
        if param == "pitch_bend" {
            for req in self.reliable.iter_mut().rev() {
                if let Request::Synth {
                    param: p,
                    value: v,
                    drum: None,
                } = req
                {
                    if p == "pitch_bend" {
                        *v = value;
                        return;
                    }
                }
            }
        }
        self.synth_drum(param, value, None);
    }

    pub fn synth_drum(&mut self, param: &str, value: f32, drum: Option<u8>) {
        self.reliable.push_back(Request::Synth {
            param: param.to_string(),
            value,
            drum,
        });
    }

    pub fn knob_map(&mut self, mode: &str) {
        self.reliable.push_back(Request::KnobMap {
            mode: mode.to_string(),
            fx_kind: None,
            fx_index: 0,
        });
    }

    pub fn morph_pair(&mut self, a: u16, b: u16) {
        self.reliable.push_back(Request::MorphPair { a, b });
    }

    pub fn clip_load(
        &mut self,
        slot: u8,
        length_ticks: u32,
        mode: &str,
        events: Vec<WireClipEvent>,
        tone: f32,
    ) {
        self.clip_load_voice(slot, length_ticks, mode, events, tone, None);
    }

    pub fn clip_load_voice(
        &mut self,
        slot: u8,
        length_ticks: u32,
        mode: &str,
        events: Vec<WireClipEvent>,
        tone: f32,
        voice: Option<WireClipVoice>,
    ) {
        self.reliable.push_back(Request::ClipLoad {
            slot,
            length_ticks,
            mode: Some(mode.to_string()),
            tone: Some(tone.clamp(0.0, 1.0)),
            voice,
            events,
        });
    }

    pub fn clip_clear(&mut self, slot: u8) {
        self.reliable.push_back(Request::ClipClear { slot });
    }

    pub fn clip_gain(&mut self, slot: u8, value: f32) {
        self.reliable.push_back(Request::ClipGain {
            slot,
            value: value.clamp(0.0, 2.0),
        });
    }

    pub fn clip_launch(&mut self, slot: u8, quantize: &str) {
        self.reliable.push_back(Request::ClipLaunch {
            slot,
            quantize: Some(quantize.to_string()),
        });
    }

    pub fn clip_stop(&mut self, slot: u8, quantize: &str) {
        self.reliable.push_back(Request::ClipStop {
            slot,
            quantize: Some(quantize.to_string()),
        });
    }

    pub fn stop_all_clips(&mut self) {
        self.reliable.push_back(Request::StopAllClips);
    }

    pub fn tempo(&mut self, bpm: f32) {
        self.reliable.push_back(Request::Tempo { bpm });
    }

    pub fn panic(&mut self) {
        self.reliable.push_back(Request::Panic);
    }

    pub fn all_notes_off(&mut self) {
        self.reliable.push_back(Request::AllNotesOff);
    }

    pub fn audio_reopen(&mut self) {
        self.reliable.push_back(Request::AudioReopen);
    }

    pub fn audio_devices(&mut self) {
        self.reliable.push_back(Request::AudioDevices);
    }

    pub fn audio_select(&mut self, output: Option<String>, input: Option<String>) {
        self.reliable
            .push_back(Request::AudioSelect { output, input });
    }

    pub fn fx_bus(&mut self, param: &str, value: f32) {
        self.reliable.push_back(Request::Fx {
            target: jambox_protocol::FxTargetSpec::Bus,
            param: param.to_string(),
            value,
        });
    }

    pub fn fx_voice(&mut self, index: u16, param: &str, value: f32) {
        self.reliable.push_back(Request::Fx {
            target: jambox_protocol::FxTargetSpec::Voice { index },
            param: param.to_string(),
            value,
        });
    }

    pub fn fx_drum_group(&mut self, param: &str, value: f32) {
        self.reliable.push_back(Request::Fx {
            target: jambox_protocol::FxTargetSpec::DrumGroup,
            param: param.to_string(),
            value,
        });
    }

    pub fn fx_clip(&mut self, slot: u8, param: &str, value: f32) {
        self.reliable.push_back(Request::Fx {
            target: jambox_protocol::FxTargetSpec::Clip { slot },
            param: param.to_string(),
            value,
        });
    }

    pub fn punch_fx(&mut self, source: u8, slot: u8, amount: f32) {
        self.reliable.push_back(Request::PunchFx {
            source,
            slot,
            amount: amount.clamp(0.0, 1.0),
        });
    }

    pub fn punch_lock(&mut self, source: u8, locked: bool) {
        self.reliable
            .push_back(Request::PunchLock { source, locked });
    }

    pub fn punch_grab(&mut self, source: u8, active: bool) {
        self.reliable
            .push_back(Request::PunchGrab { source, active });
    }

    pub fn punch_buffer_prio(&mut self, mode: u8) {
        self.reliable.push_back(Request::PunchBufferPrio { mode });
    }

    pub fn punch_history(&mut self, enabled: bool) {
        self.reliable.push_back(Request::PunchHistory { enabled });
    }

    pub fn punch_dry(&mut self, enabled: bool) {
        self.reliable.push_back(Request::PunchDry { enabled });
    }

    pub fn input_bypass(&mut self, enabled: bool) {
        self.reliable.push_back(Request::InputBypass { enabled });
    }

    pub fn punch_rpt_mode(&mut self, mode: u8) {
        self.reliable.push_back(Request::PunchRptMode { mode });
    }

    pub fn punch_grid(&mut self, mode: u8) {
        self.reliable.push_back(Request::PunchGrid { mode });
    }

    pub fn punch_pads(&mut self, armed: bool) {
        self.reliable.push_back(Request::PunchPads { armed });
    }

    pub fn kaoss_scale(&mut self, scale_index: u8, key: u8, root_midi: u8, octaves: u8) {
        self.reliable.push_back(Request::KaossScale {
            scale_index,
            key,
            root_midi,
            octaves,
        });
    }

    pub fn midi_emit(
        &mut self,
        kind: &str,
        channel: u8,
        note: Option<u8>,
        velocity: Option<u8>,
        control: Option<u8>,
        value: Option<u16>,
    ) {
        let channel = channel & 0x0f;
        if kind == "pitch_bend" {
            for req in self.reliable.iter_mut().rev() {
                if let Request::MidiEmit {
                    kind: queued,
                    channel: queued_ch,
                    value: queued_value,
                    ..
                } = req
                {
                    if queued == "pitch_bend" && *queued_ch == channel {
                        *queued_value = value;
                        return;
                    }
                }
            }
        }
        self.reliable.push_back(Request::MidiEmit {
            kind: kind.to_string(),
            channel,
            note,
            velocity,
            control,
            value,
        });
    }

    pub fn emit_mode(&mut self, target: &str, mode: &str) {
        self.reliable.push_back(Request::EmitMode {
            target: target.to_string(),
            mode: mode.to_string(),
        });
    }

    pub fn set_arp(
        &mut self,
        enabled: bool,
        latch: bool,
        order: &str,
        division: &str,
        octaves: u8,
        gate: u8,
        capture: bool,
    ) {
        self.reliable.push_back(Request::SetArp {
            enabled,
            latch,
            order: order.to_string(),
            division: division.to_string(),
            octaves,
            gate,
            capture,
        });
    }

    pub fn set_arp_step(&mut self, index: u8, interval: i8) {
        self.reliable
            .push_back(Request::SetArpStep { index, interval });
    }

    pub fn set_arp_len(&mut self, len: u8) {
        self.reliable.push_back(Request::SetArpLen { len });
    }

    pub fn status(&mut self) {
        self.reliable.push_back(Request::Status);
    }

    pub fn scope(&mut self, wave: bool, sub_hz: f32) {
        self.reliable.push_back(Request::Scope { wave, sub_hz });
    }

    pub fn midi_ports(&mut self) {
        self.reliable.push_back(Request::MidiPorts);
    }

    pub fn midi_select(&mut self, input: Option<String>, output: Option<String>) {
        self.reliable
            .push_back(Request::MidiSelect { input, output });
    }

    pub fn channel_map(&mut self, bits: [u16; 16]) {
        self.reliable.push_back(Request::ChannelMap { bits });
    }

    pub fn full_vel(&mut self, on: bool) {
        self.reliable.push_back(Request::FullVel { on });
    }

    pub fn transpose(&mut self, semitones: i8) {
        self.reliable.push_back(Request::Transpose {
            semitones: semitones.clamp(-24, 24),
        });
    }

    pub fn cc_map(&mut self, entries: &[midi_core::CcMapEntry]) {
        self.reliable.push_back(Request::CcMap {
            entries: entries
                .iter()
                .map(|e| jambox_protocol::CcMapWire {
                    in_channel: e.in_channel,
                    in_cc: e.in_cc,
                    out_channel: e.out_channel,
                    out_cc: e.out_cc,
                    in_min: e.in_min,
                    in_max: e.in_max,
                    out_min: e.out_min,
                    out_max: e.out_max,
                    invert: e.invert,
                })
                .collect(),
        });
    }

    pub fn velocity_config(&mut self, cfg: &midi_core::VelocityConfig) {
        let (mode, floor, ceiling) = match cfg {
            midi_core::VelocityConfig::PassThrough => ("pass", 0, 127),
            midi_core::VelocityConfig::AlwaysFull => ("full", 0, 127),
            midi_core::VelocityConfig::Clamp { floor, ceiling } => ("clamp", *floor, *ceiling),
            midi_core::VelocityConfig::Curve { table }
                if table.get(64).copied().unwrap_or(64) < 64 =>
            {
                ("soft", 0, 127)
            }
            midi_core::VelocityConfig::Curve { .. } => ("hard", 0, 127),
        };
        self.reliable.push_back(Request::VelocityMode {
            mode: mode.into(),
            floor,
            ceiling,
        });
    }

    pub fn kaoss_y_range(&mut self, bend_semis: u8, vel_min: u8, vel_max: u8) {
        self.reliable.push_back(Request::KaossYRange {
            bend_semis,
            vel_min,
            vel_max,
        });
    }

    pub fn scale_lock(&mut self, on: bool, root: u8, mask: u16) {
        self.reliable
            .push_back(Request::ScaleLock { on, root, mask });
    }

    pub fn midi_assign(
        &mut self,
        stick_x: midi_core::MidiDest,
        stick_y: midi_core::MidiDest,
        aftertouch: midi_core::MidiDest,
        stick_x_range: midi_core::StickRange,
        stick_y_range: midi_core::StickRange,
    ) {
        self.reliable.push_back(Request::MidiAssign {
            stick_x: Some(stick_x.id().into()),
            stick_y: Some(stick_y.id().into()),
            aftertouch: Some(aftertouch.id().into()),
            stick_x_range: Some(stick_x_range.id().into()),
            stick_y_range: Some(stick_y_range.id().into()),
        });
    }

    pub fn seq_cue_beep(&mut self, enabled: bool) {
        self.reliable
            .push_back(Request::SeqCueBeep { enabled });
    }

    pub fn drum_repeat_map(&mut self, slots: [u8; 16], latch: bool) {
        self.reliable
            .push_back(Request::DrumRepeat { slots, latch });
    }

    pub fn track_preview(&mut self, path: &Path, max_secs: f32) {
        self.reliable.push_back(Request::TrackPreview {
            path: path.to_string_lossy().into_owned(),
            max_secs,
        });
    }

    pub fn track_preview_stop(&mut self) {
        self.reliable.push_back(Request::TrackPreviewStop);
    }

    /// Decode `path` into a DJ deck on the engine. Empty `path` ejects.
    pub fn dj_load(&mut self, deck: u8, path: &Path, title: &str) {
        self.reliable.push_back(Request::DjLoad {
            deck,
            path: path.to_string_lossy().into_owned(),
            title: title.to_string(),
        });
    }

    pub fn dj_pad(&mut self, deck: u8, button: jambox_core::DjButton, down: bool) {
        self.reliable.push_back(Request::DjPad {
            deck,
            button: button.wire().to_string(),
            down,
        });
    }

    pub fn dj_param(&mut self, param: jambox_core::DjParam, value: f32) {
        let (name, deck) = param.wire();
        self.reliable.push_back(Request::DjParam {
            param: name.to_string(),
            deck,
            value,
        });
    }

    pub fn dj_loop_len(&mut self, deck: u8, exp: i8) {
        self.reliable.push_back(Request::DjLoopLen { deck, exp });
    }

    pub fn dj_seek(&mut self, deck: u8, pos: f32) {
        self.reliable.push_back(Request::DjSeek { deck, pos });
    }

    pub fn dj_tempo_nudge(&mut self, deck: u8, delta: f32) {
        self.reliable.push_back(Request::DjTempoNudge { deck, delta });
    }

    pub fn dj_info(&mut self) {
        self.reliable.push_back(Request::DjInfo);
    }

    pub fn hello(&mut self) {
        self.reliable.push_front(Request::Hello {
            protocol: PROTOCOL_VERSION,
            client: "pidi-native".into(),
            realtime_owner: true,
        });
    }

    fn push_move(&mut self, gesture: u32, request: Request) {
        if let Some(existing) = self.moves.iter_mut().find(|(g, _)| *g == gesture) {
            existing.1 = request;
        } else {
            self.moves.push((gesture, request));
        }
    }

    /// Reliable edges first, then at most one move per gesture.
    pub fn take(&mut self) -> Vec<Request> {
        let mut out = Vec::with_capacity(self.reliable.len() + self.moves.len());
        while let Some(req) = self.reliable.pop_front() {
            out.push(req);
        }
        for (_, req) in self.moves.drain(..) {
            out.push(req);
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.reliable.is_empty() && self.moves.is_empty()
    }
}

pub struct NativeClient {
    stream: Option<Stream>,
    reader: Option<BufReader<Stream>>,
    pub outbox: Outbox,
    pub last_status: StatusReply,
    pub last_scope: ScopeReply,
    /// True while a scope request is on the wire. A late reply still updates the picture.
    pub scope_waiting: bool,
    pub scope_sent: Instant,
    pub last_midi_ports: MidiPortsReply,
    pub last_audio_devices: AudioDevicesReply,
    /// Newest `dj_info` reply, taken by the main loop.
    pub last_dj_info: Option<jambox_protocol::DjInfoReply>,
    pub midi_inbox: Vec<MidiNotice>,
    /// Lab automation actions relayed via `{"cmd":"ui","action":…}`.
    pub ui_inbox: Vec<String>,
    pub connected: bool,
    address: String,
    tcp: bool,
}

impl NativeClient {
    pub fn new(address: String, tcp: bool) -> Self {
        let mut client = Self {
            stream: None,
            reader: None,
            outbox: Outbox::new(),
            last_status: StatusReply::default(),
            last_scope: ScopeReply::default(),
            scope_waiting: false,
            scope_sent: Instant::now(),
            last_midi_ports: MidiPortsReply::default(),
            last_audio_devices: AudioDevicesReply::default(),
            last_dj_info: None,
            midi_inbox: Vec::new(),
            ui_inbox: Vec::new(),
            connected: false,
            address,
            tcp,
        };
        client.reconnect();
        client
    }

    pub fn reconnect(&mut self) {
        self.connected = false;
        self.stream = None;
        self.reader = None;
        let opened = if self.tcp {
            TcpStream::connect(&self.address).ok().map(|s| {
                let _ = s.set_nodelay(true);
                let _ = s.set_read_timeout(Some(Duration::from_millis(1)));
                Stream::Tcp(s)
            })
        } else {
            #[cfg(unix)]
            {
                UnixStream::connect(&self.address).ok().map(|s| {
                    let _ = s.set_read_timeout(Some(Duration::from_millis(1)));
                    Stream::Unix(s)
                })
            }
            #[cfg(not(unix))]
            {
                None
            }
        };
        let Some(stream) = opened else {
            return;
        };
        let reader = match stream.try_clone() {
            Ok(clone) => BufReader::new(clone),
            Err(err) => {
                warn!(%err, "native: clone failed");
                return;
            }
        };
        self.stream = Some(stream);
        self.reader = Some(reader);
        self.connected = true;
        self.outbox.hello();
        info!(addr = %self.address, "native: connected");
    }

    pub fn flush(&mut self) {
        if !self.connected {
            self.reconnect();
            if !self.connected {
                self.outbox.take();
                return;
            }
        }
        let batch = self.outbox.take();
        for request in batch {
            if !self.write_request(&request) {
                self.connected = false;
                return;
            }
        }
        self.drain_replies();
    }

    fn write_request(&mut self, request: &Request) -> bool {
        let Some(stream) = self.stream.as_mut() else {
            return false;
        };
        let Ok(json) = serde_json::to_string(request) else {
            return true;
        };
        writeln!(stream, "{json}").is_ok() && stream.flush().is_ok()
    }

    fn drain_replies(&mut self) {
        let Some(reader) = self.reader.as_mut() else {
            return;
        };
        loop {
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) => {
                    self.connected = false;
                    break;
                }
                Ok(_) => {
                    if let Ok(response) = serde_json::from_str::<Response>(line.trim()) {
                        match response {
                            Response::Status(status) => self.last_status = status,
                            Response::Scope(scope) => {
                                self.last_scope = scope;
                                self.scope_waiting = false;
                            }
                            Response::Midi(notice) => self.midi_inbox.push(notice),
                            Response::MidiPorts(ports) => self.last_midi_ports = ports,
                            Response::AudioDevices(devs) => self.last_audio_devices = devs,
                            Response::DjInfo(info) => self.last_dj_info = Some(info),
                            Response::Ui { action } => self.ui_inbox.push(action),
                            _ => {}
                        }
                    }
                }
                Err(err)
                    if err.kind() == std::io::ErrorKind::WouldBlock
                        || err.kind() == std::io::ErrorKind::TimedOut =>
                {
                    break;
                }
                Err(_) => {
                    self.connected = false;
                    break;
                }
            }
            if !reader.buffer().contains(&b'\n') {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_overwrite_and_edges_stay_in_order() {
        let mut box_ = Outbox::new();
        box_.touch(1, TouchPhase::Down, 0.1, 0.2, 0);
        box_.touch(1, TouchPhase::Move, 0.2, 0.2, 0);
        box_.touch(1, TouchPhase::Move, 0.9, 0.8, 0);
        box_.touch(1, TouchPhase::Up, 0.9, 0.8, 0);
        let batch = box_.take();
        assert_eq!(batch.len(), 2);
        assert!(matches!(
            batch[0],
            Request::Touch {
                phase: TouchPhase::Down,
                ..
            }
        ));
        assert!(matches!(
            batch[1],
            Request::Touch {
                phase: TouchPhase::Up,
                ..
            }
        ));
    }

    #[test]
    fn hello_is_sent_ahead_of_notes() {
        let mut box_ = Outbox::new();
        box_.note_on(0, 60, 100);
        box_.hello();
        let batch = box_.take();
        assert!(matches!(batch[0], Request::Hello { .. }));
        assert!(matches!(batch[1], Request::NoteOn { note: 60, .. }));
    }

    #[test]
    fn midi_emit_encodes_cc_and_notes() {
        let mut box_ = Outbox::new();
        box_.midi_emit("cc", 0, None, None, Some(12), Some(64));
        box_.midi_emit("note_on", 2, Some(60), Some(100), None, None);
        box_.emit_mode("clips", "usb");
        let batch = box_.take();
        assert!(matches!(
            &batch[0],
            Request::MidiEmit {
                kind,
                control: Some(12),
                value: Some(64),
                ..
            } if kind == "cc"
        ));
        assert!(matches!(
            &batch[1],
            Request::MidiEmit {
                kind,
                channel: 2,
                note: Some(60),
                velocity: Some(100),
                ..
            } if kind == "note_on"
        ));
        assert!(matches!(
            &batch[2],
            Request::EmitMode { target, mode }
                if target == "clips" && mode == "usb"
        ));
    }
}
