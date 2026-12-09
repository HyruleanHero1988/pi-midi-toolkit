//! jambox-engine — realtime audio + sequencer daemon.
//!
//! The kiosk UI connects over a socket and sends JSON. It never renders audio and
//! never schedules a note itself; that is the whole point of this process.

mod audio;
mod bus;
mod capture;
mod dj_loader;
mod headless;
mod ipc;
mod mailbox;
mod midi;
mod protocol;
mod record;
mod rt;
mod scope;
mod waves;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use clap::{Parser, Subcommand};
use jambox_core::{Clip, ClipEvent, ClipEventKind, Command, JamboxEngine, Quantize, WaveBank, PPQ};
use tracing::info;

#[derive(Parser)]
#[command(name = "jambox-engine", about = "Realtime jambox audio + sequencer")]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// List audio output devices and MIDI ports.
    Devices,
    /// Run the engine (audio + MIDI + control socket).
    Run {
        /// Audio output device name substring (e.g. "headphone").
        #[arg(long, default_value = "")]
        output: String,
        /// Audio input device name substring (e.g. "usb"). Empty = first non-HDMI capture.
        #[arg(long, default_value = "")]
        input: String,
        /// MIDI input name substring. Empty = every class-compliant USB MIDI device.
        #[arg(long, default_value = "")]
        midi_in: String,
        /// MIDI output name substring for clip/DIN emit (empty = first hardware port).
        #[arg(long, default_value = "")]
        midi_out: String,
        /// Control socket path (Unix) or host:port.
        #[arg(long, default_value = "/tmp/jambox.sock")]
        control: String,
        /// Listen on TCP instead of a Unix socket.
        #[arg(long)]
        tcp: bool,
        /// Ask the kernel for realtime scheduling and locked memory.
        #[arg(long)]
        rt: bool,
        /// Run without a sound card (host/CI testing of control + sequencing).
        #[arg(long)]
        null_audio: bool,
        /// Directory of single-cycle `.wav` files (kiosk `wavetables/`).
        #[arg(long, default_value = "")]
        waves: String,
        /// Extra wavetable dir (kiosk `user-wavetables/`). Later dirs add/replace names.
        #[arg(long, default_value = "")]
        user_waves: String,
        /// Preferred ALSA/cpal callback frames. 0 keeps ALSA default periods
        /// (reliable on bcm2835 Headphones). N>0 tries Fixed(N), then 512/1024/256.
        #[arg(long, default_value_t = 0)]
        buffer_frames: u32,
    },
    /// Sweep every BR knob (memory only) and print PASS/WEAK/DEAD metrics.
    BrAudit,
    /// Sweep 3D SPACE azimuth/distance/elevation/spread and print PASS/WEAK/FAIL.
    SpaceAudit,
    /// Offline render benchmark — the PLAN's CPU headroom check, no device needed.
    Bench {
        /// Sample rate to simulate.
        #[arg(long, default_value_t = 48_000)]
        sample_rate: u32,
        /// Frames per block.
        #[arg(long, default_value_t = 256)]
        block: usize,
        /// Seconds of audio to render.
        #[arg(long, default_value_t = 10.0)]
        seconds: f64,
        /// Held notes during the bench.
        #[arg(long, default_value_t = 8)]
        voices: u8,
        /// Also run both DJ decks (synthetic in-memory tracks, filters, sync, a loop).
        #[arg(long)]
        dj: bool,
        /// Benchmark Clipper LOFI engine only (keys bus subset).
        #[arg(long)]
        clipper: bool,
    },
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let cli = Cli::parse();
    match cli.command {
        Cmd::Devices => devices(),
        Cmd::Run {
            output,
            input,
            midi_in,
            midi_out,
            control,
            tcp,
            rt,
            null_audio,
            waves,
            user_waves,
            buffer_frames,
        } => run(
            output,
            input,
            midi_in,
            midi_out,
            control,
            tcp,
            rt,
            null_audio,
            waves,
            user_waves,
            buffer_frames,
        ),
        Cmd::Bench {
            sample_rate,
            block,
            seconds,
            voices,
            dj,
            clipper,
        } => bench(sample_rate, block, seconds, voices, dj, clipper),
        Cmd::BrAudit => {
            let code = jambox_core::run_br_audit(std::io::stdout());
            std::process::exit(code);
        }
        Cmd::SpaceAudit => {
            let code = jambox_core::run_space_audit(std::io::stdout());
            std::process::exit(code);
        }
    }
}

fn devices() {
    println!("Audio outputs:");
    for name in audio::list_outputs() {
        println!("  {name}");
    }
    println!("Audio inputs:");
    for name in capture::list_inputs() {
        println!("  {name}");
    }
    let (ins, outs) = midi::list_ports();
    println!("MIDI inputs:");
    for name in ins {
        println!("  {name}");
    }
    println!("MIDI outputs:");
    for name in outs {
        println!("  {name}");
    }
}

#[allow(clippy::too_many_arguments)]
fn run(
    output: String,
    input: String,
    midi_in: String,
    midi_out: String,
    control: String,
    tcp: bool,
    rt: bool,
    null_audio: bool,
    waves: String,
    user_waves: String,
    buffer_frames: u32,
) {
    midi_core::apply_default_overlay_dirs();
    let running = Arc::new(AtomicBool::new(true));
    {
        let running = running.clone();
        let _ = ctrlc::set_handler(move || {
            info!("shutting down");
            running.store(false, Ordering::Relaxed);
        });
    }

    let mut bank = WaveBank::with_builtins();
    if !waves.trim().is_empty() {
        waves::load_dir(std::path::Path::new(&waves), &mut bank);
    }
    if !user_waves.trim().is_empty() {
        waves::load_dir(std::path::Path::new(&user_waves), &mut bank);
    }

    let (control_side, midi_in_side, midi_out_side, audio_side) = bus::channel();
    let scope = scope::ScopeTap::new();
    let record = record::RecordTap::new();
    let hub = Arc::new(ipc::ClientHub::default());
    let midi_map = Arc::new(midi::MidiMap::default());
    let midi_in_bus = Arc::new(std::sync::Mutex::new(midi_in_side));

    // RT hints before the stream so the callback thread inherits the policy.
    rt::apply_rt_hints(rt);

    let audio_health = Arc::new(audio::AudioHealth::new());

    if null_audio {
        let running = running.clone();
        let scope = Arc::clone(&scope);
        let record = Arc::clone(&record);
        std::thread::spawn(move || {
            headless::run(
                48_000,
                buffer_frames.max(64) as usize,
                audio_side,
                bank,
                scope,
                record,
                running,
            );
        });
    } else {
        let capture = Arc::new(capture::CaptureRing::new());
        // Do not hold a cpal Device across play open — enumeration opens both
        // PCM directions and exclusive HiFiBerry play then fails with EBUSY.
        // Capture waits for output_sample_rate, then opens hw: (capture-only).
        // Stays on the first successful stream. SET → AUDIO sends audio_reopen.
        audio::spawn_output(
            output,
            audio_side,
            bank,
            buffer_frames,
            Arc::clone(&audio_health),
            Arc::clone(&capture),
            Arc::clone(&scope),
            Arc::clone(&record),
            running.clone(),
        );
        capture::spawn_input(input, capture, Arc::clone(&audio_health), running.clone());
    }

    let midi_io = Arc::new(midi::MidiIo::new(midi_in, midi_out));
    midi::spawn_input(
        Arc::clone(&midi_io),
        Arc::clone(&midi_in_bus),
        Arc::clone(&hub),
        Arc::clone(&midi_map),
        running.clone(),
    );
    midi::spawn_output(Arc::clone(&midi_io), midi_out_side, running.clone());
    midi::spawn_feedback(Arc::clone(&midi_io), running.clone());

    let endpoint = if tcp {
        ipc::Endpoint::Tcp(control)
    } else {
        #[cfg(unix)]
        {
            ipc::Endpoint::Unix(std::path::PathBuf::from(control))
        }
        #[cfg(not(unix))]
        {
            ipc::Endpoint::Tcp(control)
        }
    };

    let ipc_running = running.clone();
    let ipc_health = Arc::clone(&audio_health);
    let ipc_thread = std::thread::spawn(move || {
        ipc::serve(
            endpoint,
            control_side,
            hub,
            midi_map,
            midi_in_bus,
            midi_io,
            ipc_health,
            scope,
            record,
            ipc_running,
        );
    });

    while running.load(Ordering::Relaxed) {
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    let _ = ipc_thread.join();
}

/// Render a worst-case jam offline and report the realtime ratio.
/// Four minutes of kick + hats at `bpm`, built in memory (nothing is written).
fn synthetic_dj_track(sample_rate: u32, bpm: f64) -> Vec<f32> {
    let frames = sample_rate as usize * 240;
    let period = 60.0 / bpm * sample_rate as f64;
    let mut seed = 0x1234_5678u32;
    let mut out = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        let beat_pos = (i as f64 % period) / sample_rate as f64;
        let kick = (std::f64::consts::TAU * 55.0 * beat_pos).sin() * (-beat_pos * 18.0).exp();
        let off = ((i as f64 + period / 2.0) % period) / sample_rate as f64;
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let noise = (seed >> 9) as f64 / (1u32 << 23) as f64 * 2.0 - 1.0;
        let hat = noise * (-off * 60.0).exp() * 0.25;
        let s = (0.7 * kick + hat) as f32;
        out.push(s);
        out.push(s);
    }
    out
}

fn dj_bench_setup(sample_rate: u32) -> Vec<(usize, jambox_core::DjTrack)> {
    [(0usize, 128.0), (1, 124.0)]
        .into_iter()
        .map(|(deck, bpm)| {
            let pcm = synthetic_dj_track(sample_rate, bpm);
            let started = std::time::Instant::now();
            let track = jambox_core::DjTrack::new(pcm, 2, sample_rate);
            println!(
                "dj analyze   : deck {} 240 s track in {:.0} ms → {:?} BPM",
                if deck == 0 { 'A' } else { 'B' },
                started.elapsed().as_secs_f64() * 1000.0,
                track.grid.map(|g| (g.bpm * 100.0).round() / 100.0)
            );
            (deck, track)
        })
        .collect()
}

fn dj_bench_commands() -> Vec<jambox_core::DjCommand> {
    use jambox_core::{DjButton, DjCommand, DjParam};
    let pad = |deck, button, down| DjCommand::Pad { deck, button, down };
    vec![
        DjCommand::Param {
            param: DjParam::Filter(0),
            value: 0.3,
        },
        DjCommand::Param {
            param: DjParam::Filter(1),
            value: 0.7,
        },
        DjCommand::Param {
            param: DjParam::Tempo(1),
            value: 0.8,
        },
        DjCommand::Param {
            param: DjParam::Crossfader,
            value: 0.5,
        },
        pad(0, DjButton::Play, true),
        pad(1, DjButton::Play, true),
        pad(1, DjButton::Sync, true),
        pad(1, DjButton::Sync, false),
        pad(0, DjButton::Loop, true),
        pad(0, DjButton::Loop, false),
    ]
}

fn bench(sample_rate: u32, block: usize, seconds: f64, voices: u8, dj: bool, clipper: bool) {
    if clipper {
        let r = jambox_core::bench_clipper_lofi(sample_rate, block, seconds, voices);
        println!(
            "clipper lofi : {:.2}% of one core (worst block {:.1} µs of {:.0} µs)",
            r.cpu_percent_one_core,
            r.worst_block_us,
            r.block_us_budget
        );
        let r = jambox_core::bench_clipper_noise(sample_rate, block, seconds, voices);
        println!(
            "clipper noise: {:.2}% of one core (worst block {:.1} µs of {:.0} µs)",
            r.cpu_percent_one_core,
            r.worst_block_us,
            r.block_us_budget
        );
        let r = jambox_core::bench_clipper_acid(sample_rate, block, seconds, voices);
        println!(
            "clipper acid : {:.2}% of one core (worst block {:.1} µs of {:.0} µs)",
            r.cpu_percent_one_core,
            r.worst_block_us,
            r.block_us_budget
        );
        let r = jambox_core::bench_clipper_analog(sample_rate, block, seconds, voices);
        println!(
            "clipper analog:{:.2}% of one core (worst block {:.1} µs of {:.0} µs)",
            r.cpu_percent_one_core,
            r.worst_block_us,
            r.block_us_budget
        );
        let r = jambox_core::bench_clipper_strings(sample_rate, block, seconds, voices);
        println!(
            "clipper strings:{:.2}% of one core (worst block {:.1} µs of {:.0} µs)",
            r.cpu_percent_one_core,
            r.worst_block_us,
            r.block_us_budget
        );
        let r = jambox_core::bench_clipper_phase(sample_rate, block, seconds, voices);
        println!(
            "clipper phase:{:.2}% of one core (worst block {:.1} µs of {:.0} µs)",
            r.cpu_percent_one_core,
            r.worst_block_us,
            r.block_us_budget
        );
        let r = jambox_core::bench_clipper_digital(sample_rate, block, seconds, voices);
        println!(
            "clipper digital:{:.2}% of one core (worst block {:.1} µs of {:.0} µs)",
            r.cpu_percent_one_core,
            r.worst_block_us,
            r.block_us_budget
        );
        let r = jambox_core::bench_clipper_formant(sample_rate, block, seconds, voices);
        println!(
            "clipper formant:{:.2}% of one core (worst block {:.1} µs of {:.0} µs)",
            r.cpu_percent_one_core,
            r.worst_block_us,
            r.block_us_budget
        );
        let r = jambox_core::bench_clipper_drawbar(sample_rate, block, seconds, voices);
        println!(
            "clipper drawbar:{:.2}% of one core (worst block {:.1} µs of {:.0} µs)",
            r.cpu_percent_one_core,
            r.worst_block_us,
            r.block_us_budget
        );
        let r = jambox_core::bench_clipper_trio(sample_rate, block, seconds, voices);
        println!(
            "clipper trio   :{:.2}% of one core (worst block {:.1} µs of {:.0} µs)",
            r.cpu_percent_one_core,
            r.worst_block_us,
            r.block_us_budget
        );
        let r = jambox_core::bench_clipper_wave(sample_rate, block, seconds, voices);
        println!(
            "clipper wave   :{:.2}% of one core (worst block {:.1} µs of {:.0} µs)",
            r.cpu_percent_one_core,
            r.worst_block_us,
            r.block_us_budget
        );
        let r = jambox_core::bench_clipper_juno(sample_rate, block, seconds, voices);
        println!(
            "clipper juno   :{:.2}% of one core (worst block {:.1} µs of {:.0} µs)",
            r.cpu_percent_one_core,
            r.worst_block_us,
            r.block_us_budget
        );
        let r = jambox_core::bench_clipper_vps(sample_rate, block, seconds, voices);
        println!(
            "clipper vps    :{:.2}% of one core (worst block {:.1} µs of {:.0} µs)",
            r.cpu_percent_one_core,
            r.worst_block_us,
            r.block_us_budget
        );
        let r = jambox_core::bench_clipper_terrain(sample_rate, block, seconds, voices);
        println!(
            "clipper terrain:{:.2}% of one core (worst block {:.1} µs of {:.0} µs)",
            r.cpu_percent_one_core,
            r.worst_block_us,
            r.block_us_budget
        );
        let r = jambox_core::bench_clipper_macro(sample_rate, block, seconds, voices);
        println!(
            "clipper macro  :{:.2}% of one core (worst block {:.1} µs of {:.0} µs)",
            r.cpu_percent_one_core,
            r.worst_block_us,
            r.block_us_budget
        );
        let r = jambox_core::bench_clipper_vector(sample_rate, block, seconds, voices);
        println!(
            "clipper vector :{:.2}% of one core (worst block {:.1} µs of {:.0} µs)",
            r.cpu_percent_one_core,
            r.worst_block_us,
            r.block_us_budget
        );
        let r = jambox_core::bench_clipper_wseq(sample_rate, block, seconds, voices);
        let r = jambox_core::bench_clipper_phys(sample_rate, block, seconds, voices);
        let r = jambox_core::bench_clipper_sample(sample_rate, block, seconds, voices);
        let r = jambox_core::bench_clipper_grain(sample_rate, block, seconds, voices);
        let r = jambox_core::bench_clipper_hybrid(sample_rate, block, seconds, voices);
        let r = jambox_core::bench_clipper_fm6(sample_rate, block, seconds, voices);
        let r = jambox_core::bench_clipper_fmx(sample_rate, block, seconds, voices);
        println!("clipper fmx    :{:.2}% of one core (worst block {:.1} µs of {:.0} µs)", r.cpu_percent_one_core, r.worst_block_us, r.block_us_budget);
        println!("clipper fm6    :{:.2}% of one core (worst block {:.1} µs of {:.0} µs)", r.cpu_percent_one_core, r.worst_block_us, r.block_us_budget);
        println!("clipper hybrid :{:.2}% of one core (worst block {:.1} µs of {:.0} µs)", r.cpu_percent_one_core, r.worst_block_us, r.block_us_budget);
        println!(
            "clipper grain  :{:.2}% of one core (worst block {:.1} µs of {:.0} µs)",
            r.cpu_percent_one_core, r.worst_block_us, r.block_us_budget
        );
        println!(
            "clipper sample :{:.2}% of one core (worst block {:.1} µs of {:.0} µs)",
            r.cpu_percent_one_core,
            r.worst_block_us,
            r.block_us_budget
        );
        println!(
            "clipper phys   :{:.2}% of one core (worst block {:.1} µs of {:.0} µs)",
            r.cpu_percent_one_core,
            r.worst_block_us,
            r.block_us_budget
        );
        println!(
            "clipper wseq   :{:.2}% of one core (worst block {:.1} µs of {:.0} µs)",
            r.cpu_percent_one_core,
            r.worst_block_us,
            r.block_us_budget
        );
        return;
    }
    if dj {
        let mut mixer = jambox_core::DjMixer::new(sample_rate as f32);
        for (deck, track) in dj_bench_setup(sample_rate) {
            mixer.set_track(deck, Some(std::sync::Arc::new(track)), deck as u32 + 1);
        }
        for command in dj_bench_commands() {
            mixer.apply(command);
        }
        let mut l = vec![0.0f32; block];
        let mut r = vec![0.0f32; block];
        let blocks = ((seconds * sample_rate as f64) / block as f64).ceil() as usize;
        let mut worst = 0.0f64;
        let started = std::time::Instant::now();
        for _ in 0..blocks {
            l.fill(0.0);
            r.fill(0.0);
            let t = std::time::Instant::now();
            mixer.render(&mut l, &mut r);
            worst = worst.max(t.elapsed().as_secs_f64());
        }
        let ratio = started.elapsed().as_secs_f64() / ((blocks * block) as f64 / sample_rate as f64);
        println!(
            "dj only      : {:.2}% of one core (worst block {:.1} µs of {:.0} µs)",
            ratio * 100.0,
            worst * 1e6,
            block as f64 / sample_rate as f64 * 1e6
        );
    }

    let mut engine = JamboxEngine::new(sample_rate as f64);
    engine.sync_fx_slots();
    if dj {
        for (deck, track) in dj_bench_setup(sample_rate) {
            engine.set_dj_track(deck, Some(std::sync::Arc::new(track)), deck as u32 + 1);
        }
    }

    // A loop running under held notes — the shape of a real performance.
    let clip = Clip::new(
        (0..4)
            .map(|beat| ClipEvent {
                tick: beat * PPQ,
                kind: ClipEventKind::NoteOn {
                    channel: jambox_core::DRUM_CHANNEL,
                    note: 36 + (beat as u8 % 4),
                    velocity: 110,
                },
            })
            .collect(),
        PPQ * 4,
    );
    engine
        .sequencer_mut()
        .slot_mut(0)
        .expect("slot")
        .set_clip(Some(clip));

    let mut warmup: Vec<jambox_core::ScheduledCommand> = Vec::new();
    warmup.push(jambox_core::ScheduledCommand::now(Command::LaunchClip {
        slot: 0,
        quantize: Quantize::Off,
    }));
    for i in 0..voices {
        warmup.push(jambox_core::ScheduledCommand::now(Command::NoteOn {
            channel: 0,
            note: 48 + i,
            velocity: 110,
        }));
    }
    // Everything wet: the worst case the stress test asks about.
    for (target, param) in [
        (jambox_core::FxTarget::Bus, jambox_core::FxParam::ReverbMix),
        (jambox_core::FxTarget::Bus, jambox_core::FxParam::DelayMix),
        (
            jambox_core::FxTarget::DrumGroup,
            jambox_core::FxParam::DelayMix,
        ),
        (jambox_core::FxTarget::Voice(0), jambox_core::FxParam::Drive),
    ] {
        warmup.push(jambox_core::ScheduledCommand::now(Command::SetFx {
            target,
            param,
            value: 0.5,
        }));
    }

    if dj {
        warmup.extend(
            dj_bench_commands()
                .into_iter()
                .map(|c| jambox_core::ScheduledCommand::now(Command::Dj(c))),
        );
    }

    let mut buf = vec![0.0f32; block];
    let mut midi = jambox_core::MidiOutSink::new();
    engine.render(&mut buf, &warmup, &mut midi);

    let total_blocks = ((seconds * sample_rate as f64) / block as f64).ceil() as usize;
    let start = std::time::Instant::now();
    let mut peak = 0.0f32;
    for _ in 0..total_blocks {
        engine.render(&mut buf, &[], &mut midi);
        peak = peak.max(buf.iter().fold(0.0f32, |m, v| m.max(v.abs())));
    }
    let elapsed = start.elapsed().as_secs_f64();
    let audio_seconds = (total_blocks * block) as f64 / sample_rate as f64;
    let ratio = elapsed / audio_seconds;

    println!("blocks       : {total_blocks} × {block} frames @ {sample_rate} Hz");
    println!("audio        : {audio_seconds:.2} s");
    println!("cpu          : {elapsed:.3} s");
    println!("realtime     : {:.1}% of one core", ratio * 100.0);
    println!("peak         : {peak:.3}");
    println!(
        "headroom     : {}",
        if ratio < 0.15 {
            "in budget (<15% per PLAN)"
        } else if ratio < 0.5 {
            "usable, watch polyphony"
        } else {
            "over budget — simplify DSP or cut voices"
        }
    );
}
