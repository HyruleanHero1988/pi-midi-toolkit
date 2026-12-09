//! Native jambox kiosk. Deploy beside jambox-engine on the Pi.
//!
//! Default presenter is SDL + OpenGL ES 2 (KMSDRM on the Pi). fbdev is an
//! explicit fallback; dummy is for host tests and `--frames` dumps.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use clap::Parser;
use tracing::{error, info, warn};

use pidi_native::client::NativeClient;
use pidi_native::input::TouchEvent;
use pidi_native::model::NativeModel;
use pidi_native::render::{rasterize, Frame};
use pidi_native::scene;

#[derive(Parser)]
#[command(
    name = "pidi-native",
    about = "Native 800x480 jambox kiosk for jambox-engine (SDL/GLES)"
)]
struct Cli {
    /// Control socket path or host:port.
    #[arg(long, default_value = "/tmp/jambox.sock")]
    control: String,
    /// Connect over TCP instead of a Unix socket.
    #[arg(long)]
    tcp: bool,
    /// Presenter: sdl, auto, dummy, or fb. auto prefers SDL, then fb, then dummy.
    #[arg(long, default_value = "auto")]
    display: String,
    /// Touch source: auto, sdl, evdev, or none.
    /// auto prefers evdev (stable MT slots) when a panel is open; SDL FingerId
    /// is the fallback for --touch sdl or when evdev is unavailable.
    #[arg(long, default_value = "auto")]
    touch: String,
    /// Linux framebuffer device (only for --display fb).
    #[arg(long, default_value = "/dev/fb0")]
    fb: String,
    /// Linux evdev node (empty = autodetect capacitive panel).
    #[arg(long, default_value = "")]
    evdev: String,
    /// Directory of pad-01.json … pad-16.json (overrides PIDI_PHRASES_DIR).
    #[arg(long, default_value = "")]
    phrases: String,
    /// Run N frames then exit (0 = forever).
    #[arg(long, default_value_t = 0)]
    frames: u64,
    /// Write the last frame as a PPM screenshot.
    #[arg(long)]
    dump: Option<PathBuf>,
    /// Target refresh in Hz.
    #[arg(long, default_value_t = 60)]
    hz: u32,
    /// Windowed host mode (default is fullscreen for the Pi kiosk).
    #[arg(long)]
    windowed: bool,
}

fn copy_wave(src: &[i16], dst: &mut [i16]) {
    let n = src.len().min(dst.len());
    dst[..n].copy_from_slice(&src[..n]);
    dst[n..].fill(0);
}

fn copy_scope(src: &[i16], dst: &mut [i16]) {
    dst.fill(0);
    for (slot, sample) in dst.iter_mut().zip(src.iter()) {
        *slot = *sample;
    }
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let cli = Cli::parse();
    if !cli.phrases.is_empty() {
        std::env::set_var("PIDI_PHRASES_DIR", &cli.phrases);
    }
    midi_core::apply_default_overlay_dirs();
    let mut model = NativeModel::new();
    let mut frame = Frame::new();
    let mut client = NativeClient::new(cli.control.clone(), cli.tcp);
    let mut presenter = Presenter::open(&cli);
    // Paint the brand plate immediately so Plymouth → UI has no black/cursor gap
    // while phrases/library load (Trello LC3EaWzq).
    presenter.present(&scene::boot_splash(), &mut frame);
    let mut input = match cli.touch.as_str() {
        "none" | "sdl" => Input::None,
        _ => Input::open(&cli.evdev),
    };
    let evdev_live = input.is_evdev();
    let sdl_touch = presenter.is_sdl()
        && (cli.touch == "sdl" || (cli.touch == "auto" && !evdev_live));
    if cli.touch == "sdl" && !presenter.is_sdl() {
        warn!("native: --touch sdl ignored without an SDL presenter");
    }
    if cli.touch == "evdev" && !evdev_live {
        warn!("native: --touch evdev requested but no capacitive panel opened");
    }
    // SDL FingerId can change across FT5x06 rebinds; evdev already stabilizes slots.
    #[cfg(target_os = "linux")]
    let mut touch_filter = if sdl_touch {
        Some(pidi_native::touch_stabilize::TouchFilter::default())
    } else {
        None
    };
    #[cfg(not(target_os = "linux"))]
    let mut touch_filter: Option<pidi_native::touch_stabilize::TouchFilter> = None;
    info!(
        display = presenter.name(),
        input = if sdl_touch { "sdl" } else { input.name() },
        data_root = ?std::env::var("PIDI_DATA_ROOT").ok(),
        phrases = %pidi_native::phrases::phrases_dir_from_env().display(),
        songs = %pidi_native::songs::songs_dir_from_env().display(),
        presets = %pidi_native::presets::presets_dir_from_env().display(),
        settings = %pidi_native::session::session_path_from_env().display(),
        "pidi-native: starting"
    );

    model.ensure_phrases_loaded(&mut client.outbox);
    model.ensure_library_loaded_with(Some(&mut client.outbox));
    client.flush();

    let frame_time = Duration::from_secs_f64(1.0 / cli.hz.max(1) as f64);
    let mut last = Instant::now();
    let mut status_tick = Instant::now();
    // Match jambox-engine MIDI hotplug poll (~400 ms) so piano visibility tracks USB plug/unplug.
    const MIDI_PORTS_POLL: Duration = Duration::from_millis(400);
    let mut midi_ports_tick = Instant::now();
    let mut n = 0u64;
    let mut ota_reload = false;

    loop {
        let now = Instant::now();
        let dt = (now - last).as_secs_f32();
        last = now;

        let mut events = Vec::new();
        if !presenter.poll_window(sdl_touch, &mut events) {
            break;
        }
        events.extend(input.poll());
        #[cfg(target_os = "linux")]
        if let Some(filter) = touch_filter.as_mut() {
            events.extend(filter.expire(now));
            events = filter.ingest(events, now);
        }
        for event in events {
            match event {
                TouchEvent::Down { id, x, y } => model.finger_down(id, x, y, &mut client.outbox),
                TouchEvent::Move { id, x, y } => model.finger_move(id, x, y, &mut client.outbox),
                TouchEvent::Up { id, x, y } => model.finger_up_at(id, x, y, &mut client.outbox),
            }
        }

        if status_tick.elapsed() > Duration::from_millis(50) {
            client.outbox.status();
            status_tick = Instant::now();
        }
        if client.connected && midi_ports_tick.elapsed() >= MIDI_PORTS_POLL {
            client.outbox.midi_ports();
            midi_ports_tick = Instant::now();
        }
        if client.scope_waiting && client.scope_sent.elapsed() > Duration::from_millis(100) {
            client.scope_waiting = false;
        }
        if client.connected && !client.scope_waiting {
            let wave = matches!(
                model.mode,
                pidi_native::mode::UiMode::Wave
                    | pidi_native::mode::UiMode::Synth
                    | pidi_native::mode::UiMode::Fm
                    | pidi_native::mode::UiMode::Br
                    | pidi_native::mode::UiMode::Space
            );
            // Stereo traces are 256 points each. 30 Hz is enough to look live
            // and leaves the audio callback its period.
            let due = !wave || client.scope_sent.elapsed() > Duration::from_millis(33);
            if due {
                let sub_hz = if model.mode == pidi_native::mode::UiMode::Wave {
                    model.wave_sub_hz
                } else {
                    0.0
                };
                client.outbox.scope(wave, sub_hz);
                client.scope_waiting = true;
                client.scope_sent = Instant::now();
            }
        }
        client.flush();
        if !client.connected {
            client.scope_waiting = false;
        }
        for notice in client.midi_inbox.drain(..) {
            model.on_midi_notice(&notice, &mut client.outbox);
        }
        for action in client.ui_inbox.drain(..) {
            model.on_ui_action(&action, &mut client.outbox);
        }
        model.note_engine_link(client.connected, &mut client.outbox);
        model.status = client.last_status;
        if let Some(info) = client.last_dj_info.take() {
            model.dj.set_info(info);
        }
        copy_scope(&client.last_scope.min, &mut model.scope_min);
        copy_scope(&client.last_scope.max, &mut model.scope_max);
        copy_wave(&client.last_scope.left, &mut model.wave_left);
        copy_wave(&client.last_scope.right, &mut model.wave_right);
        copy_wave(&client.last_scope.sub, &mut model.wave_sub);
        model.sync_arp_pattern_from_status();
        model.apply_midi_ports_with(&client.last_midi_ports, Some(&mut client.outbox));
        model.apply_audio_devices(&client.last_audio_devices);
        model.tick(dt, &mut client.outbox);
        model.maybe_autosave();
        if model.take_reexec() {
            info!("pidi-native: reloading after OTA");
            model.cancel_all(&mut client.outbox);
            client.flush();
            ota_reload = true;
            break;
        }
        let scene = scene::build(&model);
        presenter.present(&scene, &mut frame);

        n += 1;
        if cli.frames > 0 && n >= cli.frames {
            break;
        }
        // SDL already waits on VSync; an extra sleep makes Pi 2 hitches worse.
        if !presenter.paces_with_vsync() {
            let spent = last.elapsed();
            if spent < frame_time {
                std::thread::sleep(frame_time - spent);
            }
        }
    }

    if ota_reload {
        drop(input);
        drop(presenter);
        if let Err(err) = pidi_native::host::reexec_current_process() {
            error!(%err, "pidi-native: OTA reload failed — exiting so systemd can restart");
            std::process::exit(1);
        }
        return;
    }

    model.cancel_all(&mut client.outbox);
    client.flush();
    if let Some(path) = cli.dump {
        rasterize(&mut frame, &scene::build(&model));
        if let Err(err) = frame.write_ppm(&path) {
            warn!(%err, "native: dump failed");
        } else {
            info!(path = %path.display(), "native: wrote frame");
        }
    }
}

enum Presenter {
    Dummy,
    #[cfg(target_os = "linux")]
    Fb(linux_fb::FbDev),
    #[cfg(feature = "sdl")]
    Sdl(pidi_native::sdl_backend::SdlDisplay),
}

impl Presenter {
    fn open(cli: &Cli) -> Self {
        let fullscreen = !cli.windowed;
        match cli.display.as_str() {
            "dummy" => Self::Dummy,
            "fb" => Self::open_fb(&cli.fb).unwrap_or_else(|| {
                warn!("native: framebuffer open failed; using dummy");
                Self::Dummy
            }),
            "sdl" => match Self::open_sdl(fullscreen) {
                Some(p) => p,
                None if cli.frames > 0 => {
                    warn!("native: SDL/GLES unavailable; dummy for --frames");
                    Self::Dummy
                }
                None => {
                    error!("native: SDL/GLES is required for --display sdl");
                    std::process::exit(1);
                }
            },
            _ => {
                if let Some(p) = Self::open_sdl(fullscreen) {
                    return p;
                }
                if cli.frames == 0 {
                    if let Some(p) = Self::open_fb(&cli.fb) {
                        warn!("native: SDL/GLES unavailable; falling back to fbdev");
                        return p;
                    }
                }
                warn!("native: SDL/GLES unavailable; using dummy");
                Self::Dummy
            }
        }
    }

    fn open_sdl(fullscreen: bool) -> Option<Self> {
        #[cfg(feature = "sdl")]
        {
            return match pidi_native::sdl_backend::SdlDisplay::open(fullscreen) {
                Ok(d) => Some(Self::Sdl(d)),
                Err(err) => {
                    warn!(%err, "native: SDL/GLES open failed");
                    None
                }
            };
        }
        #[cfg(not(feature = "sdl"))]
        {
            let _ = fullscreen;
            None
        }
    }

    fn open_fb(path: &str) -> Option<Self> {
        #[cfg(target_os = "linux")]
        {
            return linux_fb::FbDev::open(path).ok().map(Self::Fb);
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = path;
            None
        }
    }

    fn is_sdl(&self) -> bool {
        #[cfg(feature = "sdl")]
        {
            return matches!(self, Self::Sdl(_));
        }
        #[cfg(not(feature = "sdl"))]
        {
            false
        }
    }

    /// SDL present blocks on the display refresh; don't also sleep for `--hz`.
    fn paces_with_vsync(&self) -> bool {
        self.is_sdl()
    }

    fn name(&self) -> &'static str {
        match self {
            Self::Dummy => "dummy",
            #[cfg(target_os = "linux")]
            Self::Fb(_) => "fbdev",
            #[cfg(feature = "sdl")]
            Self::Sdl(_) => "sdl-gles",
        }
    }

    fn poll_window(&mut self, collect_touch: bool, out: &mut Vec<TouchEvent>) -> bool {
        #[cfg(feature = "sdl")]
        {
            if let Self::Sdl(dev) = self {
                return dev.poll(collect_touch, out);
            }
        }
        let _ = (collect_touch, out);
        true
    }

    fn present(&mut self, scene: &scene::Scene, frame: &mut Frame) {
        match self {
            Self::Dummy => {
                rasterize(frame, scene);
            }
            #[cfg(target_os = "linux")]
            Self::Fb(dev) => {
                rasterize(frame, scene);
                dev.blit(frame);
            }
            #[cfg(feature = "sdl")]
            Self::Sdl(dev) => {
                if let Err(err) = dev.present(scene) {
                    warn!(%err, "native: SDL present failed");
                }
            }
        }
    }
}

enum Input {
    None,
    #[cfg(target_os = "linux")]
    Evdev(linux_evdev::Device),
}

impl Input {
    #[cfg(target_os = "linux")]
    fn is_evdev(&self) -> bool {
        matches!(self, Self::Evdev(_))
    }

    #[cfg(not(target_os = "linux"))]
    fn is_evdev(&self) -> bool {
        false
    }

    fn open(path: &str) -> Self {
        #[cfg(target_os = "linux")]
        {
            match linux_evdev::Device::open(path) {
                Ok(dev) => return Self::Evdev(dev),
                Err(err) => {
                    if !path.is_empty() {
                        warn!(%err, path, "native: evdev open failed");
                    }
                }
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = path;
        }
        Self::None
    }

    fn name(&self) -> &'static str {
        match self {
            Self::None => "none",
            #[cfg(target_os = "linux")]
            Self::Evdev(_) => "evdev",
        }
    }

    fn poll(&mut self) -> Vec<TouchEvent> {
        match self {
            Self::None => Vec::new(),
            #[cfg(target_os = "linux")]
            Self::Evdev(dev) => dev.poll(),
        }
    }
}

#[cfg(target_os = "linux")]
mod linux_fb {
    use std::fs::OpenOptions;
    use std::os::unix::io::AsRawFd;
    use std::ptr;

    use pidi_native::render::{Frame, SCREEN_H, SCREEN_W};

    const FBIOGET_VSCREENINFO: libc::c_ulong = 0x4600;
    const FBIOGET_FSCREENINFO: libc::c_ulong = 0x4602;

    #[repr(C)]
    #[derive(Default)]
    struct FbBitfield {
        offset: u32,
        length: u32,
        msb_right: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct FbVarScreeninfo {
        xres: u32,
        yres: u32,
        xres_virtual: u32,
        yres_virtual: u32,
        xoffset: u32,
        yoffset: u32,
        bits_per_pixel: u32,
        grayscale: u32,
        red: FbBitfield,
        green: FbBitfield,
        blue: FbBitfield,
        transp: FbBitfield,
        nonstd: u32,
        activate: u32,
        height: u32,
        width: u32,
        accel_flags: u32,
        pixclock: u32,
        left_margin: u32,
        right_margin: u32,
        upper_margin: u32,
        lower_margin: u32,
        hsync_len: u32,
        vsync_len: u32,
        sync: u32,
        vmode: u32,
        rotate: u32,
        colorspace: u32,
        reserved: [u32; 4],
    }

    #[repr(C)]
    #[derive(Default)]
    struct FbFixScreeninfo {
        id: [u8; 16],
        smem_start: libc::c_ulong,
        smem_len: u32,
        type_: u32,
        type_aux: u32,
        visual: u32,
        xpanstep: u16,
        ypanstep: u16,
        ywrapstep: u16,
        line_length: u32,
        mmio_start: libc::c_ulong,
        mmio_len: u32,
        accel: u32,
        capabilities: u16,
        reserved: [u16; 2],
    }

    pub struct FbDev {
        _file: std::fs::File,
        map: *mut u8,
        map_len: usize,
        line_length: usize,
        bpp: u32,
        xres: u32,
        yres: u32,
    }

    impl FbDev {
        pub fn open(path: &str) -> std::io::Result<Self> {
            let file = OpenOptions::new().read(true).write(true).open(path)?;
            let fd = file.as_raw_fd();
            let mut vinfo = FbVarScreeninfo::default();
            let mut finfo = FbFixScreeninfo::default();
            let rc1 = unsafe { libc::ioctl(fd, FBIOGET_VSCREENINFO as _, &mut vinfo) };
            let rc2 = unsafe { libc::ioctl(fd, FBIOGET_FSCREENINFO as _, &mut finfo) };
            if rc1 != 0 || rc2 != 0 {
                return Err(std::io::Error::last_os_error());
            }
            let map_len = finfo.smem_len as usize;
            let map = unsafe {
                libc::mmap(
                    ptr::null_mut(),
                    map_len,
                    libc::PROT_READ | libc::PROT_WRITE,
                    libc::MAP_SHARED,
                    fd,
                    0,
                )
            };
            if map == libc::MAP_FAILED {
                return Err(std::io::Error::last_os_error());
            }
            tracing::info!(
                path,
                xres = vinfo.xres,
                yres = vinfo.yres,
                bpp = vinfo.bits_per_pixel,
                "native: framebuffer"
            );
            Ok(Self {
                _file: file,
                map: map as *mut u8,
                map_len,
                line_length: finfo.line_length as usize,
                bpp: vinfo.bits_per_pixel,
                xres: vinfo.xres,
                yres: vinfo.yres,
            })
        }

        pub fn blit(&mut self, frame: &Frame) {
            let w = SCREEN_W.min(self.xres as usize);
            let h = SCREEN_H.min(self.yres as usize);
            unsafe {
                match self.bpp {
                    32 | 24 => {
                        for y in 0..h {
                            let src = y * SCREEN_W;
                            let dst = self.map.add(y * self.line_length);
                            for x in 0..w {
                                let px = frame.pixels[src + x];
                                let p = dst.add(x * 4);
                                *p = px as u8;
                                *p.add(1) = (px >> 8) as u8;
                                *p.add(2) = (px >> 16) as u8;
                                if self.bpp == 32 {
                                    *p.add(3) = 0;
                                }
                            }
                        }
                    }
                    16 => {
                        for y in 0..h {
                            let src = y * SCREEN_W;
                            let dst = self.map.add(y * self.line_length) as *mut u16;
                            for x in 0..w {
                                let px = frame.pixels[src + x];
                                let r = ((px >> 16) as u16) >> 3;
                                let g = (((px >> 8) & 0xff) as u16) >> 2;
                                let b = ((px & 0xff) as u16) >> 3;
                                *dst.add(x) = (r << 11) | (g << 5) | b;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    impl Drop for FbDev {
        fn drop(&mut self) {
            unsafe {
                libc::munmap(self.map as *mut _, self.map_len);
            }
        }
    }

    unsafe impl Send for FbDev {}
}

#[cfg(target_os = "linux")]
mod linux_evdev {
    use std::fs::{File, OpenOptions};
    use std::io::Read;
    use std::os::unix::io::AsRawFd;
    use std::path::PathBuf;
    use std::time::Instant;

    use pidi_native::input::TouchEvent;
    use pidi_native::touch_stabilize::SlotStabilizer;

    const EV_SYN: u16 = 0;
    const EV_ABS: u16 = 3;
    const ABS_MT_SLOT: u16 = 0x2f;
    const ABS_MT_POSITION_X: u16 = 0x35;
    const ABS_MT_POSITION_Y: u16 = 0x36;
    const ABS_MT_TRACKING_ID: u16 = 0x39;

    #[derive(Clone, Copy)]
    struct Slot {
        tracking: i32,
        x: i32,
        y: i32,
        dirty: bool,
        was_active: bool,
    }

    impl Slot {
        const fn new() -> Self {
            Self {
                tracking: -1,
                x: 0,
                y: 0,
                dirty: false,
                was_active: false,
            }
        }
    }

    pub struct Device {
        file: File,
        slots: [Slot; 10],
        stabilizer: [SlotStabilizer; 10],
        current: usize,
        min_x: i32,
        max_x: i32,
        min_y: i32,
        max_y: i32,
        buf: Vec<u8>,
        pending: Vec<u8>,
    }

    impl Device {
        pub fn open(preferred: &str) -> std::io::Result<Self> {
            let path = if preferred.is_empty() {
                find_touch_device().ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::NotFound, "no touch device")
                })?
            } else {
                PathBuf::from(preferred)
            };
            let file = OpenOptions::new().read(true).open(&path)?;
            let fd = file.as_raw_fd();
            unsafe {
                let flags = libc::fcntl(fd, libc::F_GETFL);
                libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
            }
            let (min_x, max_x) = read_abs_range(fd, ABS_MT_POSITION_X, (0, 800));
            let (min_y, max_y) = read_abs_range(fd, ABS_MT_POSITION_Y, (0, 480));
            tracing::info!(
                path = %path.display(),
                min_x,
                max_x,
                min_y,
                max_y,
                "native: evdev"
            );
            Ok(Self {
                file,
                slots: [Slot::new(); 10],
                stabilizer: [SlotStabilizer::default(); 10],
                current: 0,
                min_x,
                max_x,
                min_y,
                max_y,
                buf: vec![0; 16 * 64],
                pending: Vec::new(),
            })
        }

        pub fn poll(&mut self) -> Vec<TouchEvent> {
            let now = Instant::now();
            let mut out = Vec::new();
            loop {
                match self.file.read(&mut self.buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        self.pending.extend_from_slice(&self.buf[..n]);
                        self.ingest_pending(&mut out);
                    }
                    Err(err)
                        if err.kind() == std::io::ErrorKind::WouldBlock
                            || err.kind() == std::io::ErrorKind::TimedOut =>
                    {
                        break;
                    }
                    Err(_) => break,
                }
            }
            self.expire_stabilizers(now, &mut out);
            out
        }

        fn ingest_pending(&mut self, out: &mut Vec<TouchEvent>) {
            let size = std::mem::size_of::<libc::input_event>();
            while self.pending.len() >= size {
                let chunk: Vec<u8> = self.pending.drain(..size).collect();
                let ev = unsafe { ptr_read(&chunk) };
                match ev.type_ {
                    EV_ABS => match ev.code {
                        ABS_MT_SLOT => self.current = (ev.value as usize).min(self.slots.len() - 1),
                        ABS_MT_TRACKING_ID => {
                            self.slots[self.current].tracking = ev.value;
                            self.slots[self.current].dirty = true;
                        }
                        // Type-B only: ignore legacy ABS_X/ABS_Y (they mirror a
                        // single "primary" contact and corrupt other slots).
                        ABS_MT_POSITION_X => {
                            self.slots[self.current].x = ev.value;
                            self.slots[self.current].dirty = true;
                        }
                        ABS_MT_POSITION_Y => {
                            self.slots[self.current].y = ev.value;
                            self.slots[self.current].dirty = true;
                        }
                        _ => {}
                    },
                    EV_SYN => {
                        if ev.code == 0 {
                            self.flush_slots(out);
                        }
                    }
                    _ => {}
                }
            }
        }

        fn flush_slots(&mut self, out: &mut Vec<TouchEvent>) {
            let now = Instant::now();
            for (i, slot) in self.slots.iter_mut().enumerate() {
                if !slot.dirty {
                    continue;
                }
                slot.dirty = false;
                let id = i as i32;
                let x = map(slot.x, self.min_x, self.max_x, 800);
                let y = map(slot.y, self.min_y, self.max_y, 480);
                let stab = &mut self.stabilizer[i];
                if slot.tracking < 0 {
                    if slot.was_active {
                        stab.note_move(now, x, y);
                        if !stab.defer_lift(now) {
                            out.push(TouchEvent::Up {
                                id,
                                x: Some(x),
                                y: Some(y),
                            });
                            slot.was_active = false;
                            stab.reset();
                        }
                    }
                } else if stab.pending_up().is_some() {
                    stab.absorb_rebind();
                    stab.note_move(now, x, y);
                    out.push(TouchEvent::Move { id, x, y });
                } else if !slot.was_active {
                    stab.note_down(now, x, y);
                    out.push(TouchEvent::Down { id, x, y });
                    slot.was_active = true;
                } else {
                    stab.note_move(now, x, y);
                    out.push(TouchEvent::Move { id, x, y });
                }
            }
        }

        fn expire_stabilizers(&mut self, now: Instant, out: &mut Vec<TouchEvent>) {
            for (i, slot) in self.slots.iter_mut().enumerate() {
                let stab = &mut self.stabilizer[i];
                if !stab.expire(now) || !slot.was_active {
                    continue;
                }
                let id = i as i32;
                let (x, y) = stab.pos();
                out.push(TouchEvent::Up {
                    id,
                    x: Some(x),
                    y: Some(y),
                });
                slot.was_active = false;
                stab.reset();
            }
        }
    }

    fn map(v: i32, min: i32, max: i32, screen: i32) -> i32 {
        if max <= min {
            return v.clamp(0, screen - 1);
        }
        ((v - min) as i64 * (screen as i64 - 1) / (max - min) as i64).clamp(0, screen as i64 - 1)
            as i32
    }

    fn find_touch_device() -> Option<PathBuf> {
        // Prefer capacitive panels (Goodix/FT5x06) over resistive leftovers
        // like ADS7846, which also match a naive "touch" substring.
        let mut best: Option<(i32, PathBuf)> = None;
        let dir = std::fs::read_dir("/dev/input").ok()?;
        for entry in dir.flatten() {
            let path = entry.path();
            let name = path.file_name()?.to_string_lossy();
            if !name.starts_with("event") {
                continue;
            }
            let Ok(file) = File::open(&path) else {
                continue;
            };
            let mut buf = [0u8; 256];
            let rc = unsafe { libc::ioctl(file.as_raw_fd(), 0x81004506, buf.as_mut_ptr()) };
            if rc < 0 {
                continue;
            }
            let lower = String::from_utf8_lossy(&buf).to_ascii_lowercase();
            let score = if lower.contains("goodix")
                || lower.contains("gt911")
                || lower.contains("ft5")
                || lower.contains("fts")
            {
                100
            } else if lower.contains("ads7846") {
                10
            } else if lower.contains("touch") {
                50
            } else {
                continue;
            };
            if best.as_ref().map(|(s, _)| *s).unwrap_or(0) < score {
                best = Some((score, path));
            }
        }
        best.map(|(_, path)| path)
    }

    unsafe fn ptr_read(bytes: &[u8]) -> libc::input_event {
        let mut ev = std::mem::MaybeUninit::<libc::input_event>::uninit();
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ev.as_mut_ptr() as *mut u8, bytes.len());
        ev.assume_init()
    }

    fn read_abs_range(fd: libc::c_int, axis: u16, fallback: (i32, i32)) -> (i32, i32) {
        #[repr(C)]
        struct InputAbsinfo {
            value: i32,
            minimum: i32,
            maximum: i32,
            fuzz: i32,
            flat: i32,
            resolution: i32,
        }
        let mut info = InputAbsinfo {
            value: 0,
            minimum: 0,
            maximum: 0,
            fuzz: 0,
            flat: 0,
            resolution: 0,
        };
        let ioc = 0x8018_4500u32 | (0x40 + axis as u32);
        let rc = unsafe { libc::ioctl(fd, ioc as libc::c_ulong, &mut info) };
        if rc == 0 && info.maximum > info.minimum {
            (info.minimum, info.maximum)
        } else {
            fallback
        }
    }
}
