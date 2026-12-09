//! Batched draw list for the 800×480 surface.
//!
//! GLES consumes this as two meshes (color quads + glyph quads). The CPU
//! rasterizer uses the same list so dummy/PPM output matches the GPU path.

use crate::font::{self, FontStyle, GLYPH_H, GLYPH_STRIDE, GLYPH_W};
use crate::kaoss_ui;
use crate::kaoss_viz;
use crate::layout::{Layout, Rect, HUD_H};
use crate::text_layout::{fit_single_line, TextAlign};
use crate::mode::UiMode;
use crate::model::{NativeModel, RepeatDivisionChoice, LED_COLS, LED_ROWS};
use crate::phrases;
use crate::piano_roll;
use crate::render::{SCREEN_H, SCREEN_W};
use crate::screensaver;
use crate::song_viz;
use crate::waves;
use jambox_core::{drum_model_for_note, DrumModel};
use crate::seq::BACKBONE_GRID_STEPS;
use jambox_protocol::SCOPE_COLUMNS;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorQuad {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub color: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlyphQuad {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
    pub color: u32,
}

/// Thick polyline submitted as one vector stroke. Both backends expand it
/// through [`stroke_mesh`] into two triangles per segment, so a 256-point
/// wave costs a few hundred vertices instead of thousands of square fills.
#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    pub points: Vec<(f32, f32)>,
    pub color: u32,
    pub thickness: f32,
}

impl Stroke {
    /// Triangle-list vertices (x, y) in screen pixels: six per segment.
    pub fn mesh(&self) -> Vec<[f32; 2]> {
        stroke_mesh(&self.points, self.thickness)
    }
}

/// Extrude a polyline into a triangle list with mitered joins.
///
/// Each point gets a left/right offset along the averaged normal of its two
/// neighbouring segments (miter length capped so acute kick spikes do not
/// grow a tail). Consecutive duplicate points are dropped. The result is
/// `6 * (segments)` vertices, independent of how many pixels the line spans.
pub fn stroke_mesh(pts: &[(f32, f32)], thickness: f32) -> Vec<[f32; 2]> {
    const MITER_LIMIT: f32 = 2.0;
    let half = thickness.clamp(1.0, 8.0) * 0.5;

    let mut path: Vec<(f32, f32)> = Vec::with_capacity(pts.len());
    for &p in pts {
        if !p.0.is_finite() || !p.1.is_finite() {
            continue;
        }
        match path.last() {
            Some(&(lx, ly)) if (lx - p.0).abs() < 1e-3 && (ly - p.1).abs() < 1e-3 => {}
            _ => path.push(p),
        }
    }
    if path.len() < 2 {
        return Vec::new();
    }

    // Unit normal of each segment. Zero-length → no normal (skip later) so we
    // never push Inf/NaN verts that can stall the GLES batch on the Pi.
    let normals: Vec<(f32, f32)> = path
        .windows(2)
        .map(|w| {
            let dx = w[1].0 - w[0].0;
            let dy = w[1].1 - w[0].1;
            let len = (dx * dx + dy * dy).sqrt();
            if len < 1e-6 {
                (0.0, 0.0)
            } else {
                (-dy / len, dx / len)
            }
        })
        .collect();

    // Per-point offset vector (already scaled to half thickness).
    let offsets: Vec<(f32, f32)> = (0..path.len())
        .map(|i| {
            if i == 0 {
                let n = normals[0];
                (n.0 * half, n.1 * half)
            } else if i == path.len() - 1 {
                let n = normals[i - 1];
                (n.0 * half, n.1 * half)
            } else {
                let a = normals[i - 1];
                let b = normals[i];
                let sx = a.0 + b.0;
                let sy = a.1 + b.1;
                let slen = (sx * sx + sy * sy).sqrt();
                if slen < 1e-4 {
                    // 180° reversal: fall back to the incoming normal.
                    return (a.0 * half, a.1 * half);
                }
                let mx = sx / slen;
                let my = sy / slen;
                let cos = (mx * a.0 + my * a.1).max(1.0 / MITER_LIMIT);
                let scale = half / cos;
                (mx * scale, my * scale)
            }
        })
        .collect();

    let mut out = Vec::with_capacity((path.len() - 1) * 6);
    for i in 0..path.len() - 1 {
        if normals[i].0 == 0.0 && normals[i].1 == 0.0 {
            continue;
        }
        let (p0, o0) = (path[i], offsets[i]);
        let (p1, o1) = (path[i + 1], offsets[i + 1]);
        let l0 = [p0.0 + o0.0, p0.1 + o0.1];
        let r0 = [p0.0 - o0.0, p0.1 - o0.1];
        let l1 = [p1.0 + o1.0, p1.1 + o1.1];
        let r1 = [p1.0 - o1.0, p1.1 - o1.1];
        out.extend_from_slice(&[l0, r0, r1, l0, r1, l1]);
    }
    out
}

/// Submission order. A later fill covers earlier text. GLES and the CPU
/// rasterizer both walk this list, so one screen cannot leave glyphs on the next.
#[derive(Debug, Clone, Copy)]
enum DrawOp {
    Color(u32),
    Glyph(u32),
    Stroke(u32),
}

pub enum PaintOp<'a> {
    Fill(&'a ColorQuad),
    Glyph(&'a GlyphQuad),
    Stroke(&'a Stroke),
}

/// One bounded text draw (tests only): glyphs must stay inside `rect`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TextSlot {
    pub rect: Rect,
    pub glyph_start: usize,
    pub glyph_end: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Scene {
    pub clear: u32,
    pub font_style: FontStyle,
    pub color: Vec<ColorQuad>,
    pub glyphs: Vec<GlyphQuad>,
    pub strokes: Vec<Stroke>,
    order: Vec<DrawOp>,
    /// Optional scissor for scroll viewports (content must not paint over chrome).
    clip: Option<Rect>,
    pub(crate) text_slots: Vec<TextSlot>,
}

/// Unpack 0xRRGGBB (or 0xAARRGGBB) into RGBA floats for GLES.
pub fn unpack_rgb(color: u32) -> [f32; 4] {
    let r = ((color >> 16) & 0xff) as f32 / 255.0;
    let g = ((color >> 8) & 0xff) as f32 / 255.0;
    let b = (color & 0xff) as f32 / 255.0;
    let a = if color > 0x00ff_ffff {
        ((color >> 24) & 0xff) as f32 / 255.0
    } else {
        1.0
    };
    [r, g, b, a]
}

impl Scene {
    /// Restrict subsequent draws to `clip` until [`Self::clear_clip`].
    pub fn set_clip(&mut self, clip: Rect) {
        self.clip = Some(clip);
    }

    pub fn clear_clip(&mut self) {
        self.clip = None;
    }

    pub fn fill_rect(&mut self, rect: Rect, color: u32) {
        let rect = match self.clip.and_then(|c| rect.intersection(c)) {
            Some(r) => r,
            None if self.clip.is_some() => return,
            None => rect,
        };
        self.fill(
            rect.x as f32,
            rect.y as f32,
            rect.w as f32,
            rect.h as f32,
            color,
        );
    }

    /// Tk-style touch button: light border around a solid fill.
    pub fn button(&mut self, rect: Rect, fill: u32) {
        const BORDER: u32 = 0xa89984;
        self.fill_rect(rect, BORDER);
        if rect.w > 2 && rect.h > 2 {
            self.fill_rect(
                Rect {
                    x: rect.x + 1,
                    y: rect.y + 1,
                    w: rect.w - 2,
                    h: rect.h - 2,
                },
                fill,
            );
        }
    }

    pub fn fill(&mut self, x: f32, y: f32, w: f32, h: f32, color: u32) {
        let (x, y, w, h) = if let Some(c) = self.clip {
            let r = Rect {
                x: x as i32,
                y: y as i32,
                w: w.ceil() as i32,
                h: h.ceil() as i32,
            };
            let Some(clipped) = r.intersection(c) else {
                return;
            };
            (
                clipped.x as f32,
                clipped.y as f32,
                clipped.w as f32,
                clipped.h as f32,
            )
        } else {
            (x, y, w, h)
        };
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let index = self.color.len() as u32;
        self.color.push(ColorQuad { x, y, w, h, color });
        self.order.push(DrawOp::Color(index));
    }

    fn push_glyph(&mut self, glyph: GlyphQuad) {
        if let Some(c) = self.clip {
            let gy = glyph.y as i32;
            let gh = glyph.h.ceil() as i32;
            if gy + gh <= c.y || gy >= c.y + c.h {
                return;
            }
            let gx = glyph.x as i32;
            let gw = glyph.w.ceil() as i32;
            if gx + gw <= c.x || gx >= c.x + c.w {
                return;
            }
        }
        let index = self.glyphs.len() as u32;
        self.glyphs.push(glyph);
        self.order.push(DrawOp::Glyph(index));
    }

    /// Thick polyline as a single vector stroke (one mesh per call).
    pub fn stroke(&mut self, points: &[(f32, f32)], color: u32, thickness: f32) {
        if points.len() < 2 {
            return;
        }
        let index = self.strokes.len() as u32;
        self.strokes.push(Stroke {
            points: points.to_vec(),
            color,
            thickness: thickness.clamp(1.0, 8.0),
        });
        self.order.push(DrawOp::Stroke(index));
    }

    /// Walk fills, glyphs, and strokes in the order they were submitted.
    pub fn paint<'a>(&'a self, mut visit: impl FnMut(PaintOp<'a>)) {
        for op in &self.order {
            match *op {
                DrawOp::Color(index) => {
                    if let Some(quad) = self.color.get(index as usize) {
                        visit(PaintOp::Fill(quad));
                    }
                }
                DrawOp::Glyph(index) => {
                    if let Some(quad) = self.glyphs.get(index as usize) {
                        visit(PaintOp::Glyph(quad));
                    }
                }
                DrawOp::Stroke(index) => {
                    if let Some(stroke) = self.strokes.get(index as usize) {
                        visit(PaintOp::Stroke(stroke));
                    }
                }
            }
        }
    }

    pub fn fill_disc(&mut self, cx: f32, cy: f32, radius: f32, color: u32) {
        self.fill_disc_clipped(cx, cy, radius, color, None);
    }

    /// Filled disc, optionally clipped to a rect (for pad-local glows).
    pub fn fill_disc_clipped(
        &mut self,
        cx: f32,
        cy: f32,
        radius: f32,
        color: u32,
        clip: Option<Rect>,
    ) {
        if radius < 1.0 {
            return;
        }
        let r = radius.ceil() as i32;
        let r2 = radius * radius;
        for dy in -r..=r {
            let y = cy + dy as f32;
            if let Some(c) = clip {
                if y < c.y as f32 || y >= (c.y + c.h) as f32 {
                    continue;
                }
            }
            let dx_max_sq = r2 - (dy as f32 * dy as f32);
            if dx_max_sq <= 0.0 {
                continue;
            }
            let half_w = dx_max_sq.sqrt();
            let mut x0 = cx - half_w;
            let mut x1 = cx + half_w;
            if let Some(c) = clip {
                x0 = x0.max(c.x as f32);
                x1 = x1.min((c.x + c.w) as f32);
            }
            let w = x1 - x0;
            if w > 0.0 {
                self.fill(x0, y, w, 1.0, color);
            }
        }
    }

    pub fn stroke_disc(&mut self, cx: f32, cy: f32, radius: f32, width: f32, color: u32, bg: u32) {
        if radius < width + 1.0 {
            return;
        }
        self.fill_disc(cx, cy, radius, color);
        self.fill_disc(cx, cy, (radius - width).max(0.0), bg);
    }

    /// Default UI text scale depends on font style.
    pub fn text(&mut self, x: i32, y: i32, s: &str, color: u32) {
        let scale = self.font_style.resolved().default_text_scale();
        self.text_scaled(x, y, s, color, scale);
    }

    pub fn text_scaled(&mut self, mut x: i32, y: i32, s: &str, color: u32, scale: i32) {
        let style = self.font_style.resolved();
        match style {
            FontStyle::Retro => self.text_scaled_retro(&mut x, y, s, color, scale.max(1)),
            FontStyle::Smooth => self.text_scaled_smooth(&mut x, y, s, color, scale.max(1)),
        }
    }

    fn text_scaled_retro(&mut self, x: &mut i32, y: i32, s: &str, color: u32, scale: i32) {
        let gw = GLYPH_W * scale;
        let gh = GLYPH_H * scale;
        let stride = GLYPH_STRIDE * scale;
        for ch in s.chars() {
            let (u0, v0, u1, v1) = font::glyph_uv(ch);
            self.push_glyph(GlyphQuad {
                x: *x as f32,
                y: y as f32,
                w: gw as f32,
                h: gh as f32,
                u0,
                v0,
                u1,
                v1,
                color,
            });
            *x += stride;
        }
    }

    fn text_scaled_smooth(&mut self, x: &mut i32, y: i32, text: &str, color: u32, scale: i32) {
        let Some(atlas) = font::smooth_atlas() else {
            self.font_style = FontStyle::Retro;
            self.text_scaled_retro(x, y, text, color, scale.max(2));
            return;
        };
        // `y` is the top of the line box (same contract as retro). Baseline sits
        // ascent below that; glyph tops use fontdue ymin (bottom vs baseline).
        let ds = atlas.draw_scale(scale);
        // Snap baseline once so every glyph shares the same pixel row.
        let baseline = (y as f32 + atlas.ascent * ds).round();
        let mut pen_x = *x as f32;
        for ch in text.chars() {
            let g = atlas.glyph(ch);
            if g.width < 0.5 || g.height < 0.5 {
                pen_x += g.advance * ds;
                continue;
            }
            // Snap the baseline edge (ymin) first, then height — capitals with
            // ymin≈0 then share one bottom pixel row instead of drifting ±1.
            let bottom = (baseline - g.ymin * ds).round();
            let gh = (g.height * ds).round().max(1.0);
            let gy = bottom - gh;
            let gx = (pen_x + g.xmin * ds).round();
            let gw = (g.width * ds).round().max(1.0);
            self.push_glyph(GlyphQuad {
                x: gx,
                y: gy,
                w: gw,
                h: gh,
                u0: g.u0,
                v0: g.v0,
                u1: g.u1,
                v1: g.v1,
                color,
            });
            pen_x += g.advance * ds;
        }
        *x = pen_x.round() as i32;
    }

    /// Pixel size `(w, h)` that `text_scaled(.., scale)` will occupy in the active font.
    pub fn measure_text(&self, s: &str, scale: i32) -> (i32, i32) {
        let scale = scale.max(1);
        let retro = || {
            (
                (s.chars().count() as i32) * GLYPH_STRIDE * scale,
                GLYPH_H * scale,
            )
        };
        match self.font_style.resolved() {
            FontStyle::Retro => retro(),
            FontStyle::Smooth => match font::smooth_atlas() {
                Some(atlas) => atlas.measure(s, scale),
                None => retro(),
            },
        }
    }

    /// Largest scale `<= max_scale` (never below 1) at which every string fits `max_w`.
    pub fn fit_scale(&self, labels: &[&str], max_w: i32, max_scale: i32) -> i32 {
        let mut scale = max_scale.max(1);
        while scale > 1
            && labels
                .iter()
                .any(|l| self.measure_text(l, scale).0 > max_w)
        {
            scale -= 1;
        }
        scale
    }

    /// Draw `s` inside `rect`, shrinking and ellipsizing as needed.
    pub fn text_cell(
        &mut self,
        rect: Rect,
        s: &str,
        color: u32,
        max_scale: i32,
        align: TextAlign,
    ) {
        let measure = |text: &str, scale: i32| self.measure_text(text, scale);
        let (line, scale) = fit_single_line(measure, s, rect, max_scale);
        let (w, h) = self.measure_text(&line, scale);
        let x = match align {
            TextAlign::Left => rect.x + 2,
            TextAlign::Center => rect.x + (rect.w - w).max(0) / 2,
            TextAlign::Right => rect.x + rect.w - 2 - w,
        };
        let y = rect.y + (rect.h - h).max(0) / 2;
        #[cfg(test)]
        let glyph_start = self.glyphs.len();
        self.text_scaled(x, y, &line, color, scale);
        #[cfg(test)]
        self.text_slots.push(TextSlot {
            rect,
            glyph_start,
            glyph_end: self.glyphs.len(),
        });
    }

    pub fn text_centered(&mut self, rect: Rect, s: &str, color: u32, scale: i32) {
        self.text_cell(rect, s, color, scale, TextAlign::Center);
    }
}

// Per-mode draw in scene/*.
mod arp;
mod br;
mod chords;
mod chrome;
mod dj;
mod drums;
mod eng;
mod fm;
mod fx;
mod helpers;
mod home;
mod kaoss;
mod library;
mod map;
mod pads;
mod presets;
mod seq;
mod settings;
mod songs;
mod space;
mod synth;
mod wave;

pub fn build(model: &NativeModel) -> Scene {
    let mut scene = Scene {
        clear: 0x111111,
        font_style: model.font_style.resolved(),
        color: Vec::with_capacity(if model.song_viz_open { 900 } else { 200 }),
        glyphs: Vec::with_capacity(240),
        strokes: Vec::new(),
        order: Vec::with_capacity(if model.song_viz_open { 1100 } else { 440 }),
        clip: None,
        text_slots: Vec::new(),
    };
    if model.song_viz_open && !model.screensaver_active() && !model.power_menu_open {
        songs::draw_song_viz(&mut scene, model);
        chrome::draw_power_warn(&mut scene, model);
        return scene;
    }
    if model.mode == UiMode::Wave
        && model.wave_fullscreen
        && !model.wave_setup
        && !model.screensaver_active()
        && !model.power_menu_open
        && !model.update_panel_open
    {
        wave::draw_wave(&mut scene, model);
        chrome::draw_power_warn(&mut scene, model);
        return scene;
    }
    chrome::draw_chrome(&mut scene, model);
    if model.screensaver_active() {
        chrome::draw_screensaver(&mut scene, model);
    } else if model.power_menu_open {
        chrome::draw_power_menu(&mut scene, model);
    } else if model.update_panel_open {
        chrome::draw_update_panel(&mut scene, model);
    } else if let Some(kind) = model.settings_picker {
        chrome::draw_settings_picker(&mut scene, model, kind);
    } else if model.midi_panel_open {
        chrome::draw_midi_panel(&mut scene, model);
    } else if model.wifi_kb_open {
        chrome::draw_wifi_keyboard(&mut scene, model);
    } else if model.wifi_panel_open {
        chrome::draw_wifi_panel(&mut scene, model);
    } else {
        match model.mode {
            UiMode::Kaoss => kaoss::draw_kaoss(&mut scene, model),
            UiMode::Pads => pads::draw_pads(&mut scene, model),
            UiMode::Home => home::draw_home(&mut scene, model),
            UiMode::Synth => synth::draw_synth(&mut scene, model),
            UiMode::Fm => fm::draw_fm(&mut scene, model),
            UiMode::Br => br::draw_br(&mut scene, model),
            UiMode::Eng => eng::draw_eng(&mut scene, model),
            UiMode::Space => space::draw_space(&mut scene, model),
            UiMode::Drums => drums::draw_drums(&mut scene, model),
            UiMode::Seq => seq::draw_seq(&mut scene, model),
            UiMode::SeqGrid => seq::draw_seq_backbone_grid_page(&mut scene, model),
            UiMode::Presets => presets::draw_presets(&mut scene, model),
            UiMode::Songs => songs::draw_songs(&mut scene, model),
            UiMode::Library => library::draw_library(&mut scene, model),
            UiMode::Dj => dj::draw_dj(&mut scene, model),
            UiMode::Map => map::draw_map(&mut scene, model),
            UiMode::Ports => map::draw_ports(&mut scene, model),
            UiMode::Settings => settings::draw_settings(&mut scene, model),
            UiMode::Fx if model.fx_settings_open => fx::draw_fx_settings(&mut scene, model),
            UiMode::Fx => fx::draw_fx(&mut scene, model),
            UiMode::Effects if model.effects_edit.is_some() => {
                fx::draw_effects_edit(&mut scene, model)
            }
            UiMode::Effects => fx::draw_effects(&mut scene, model),
            UiMode::Mix => fx::draw_mix(&mut scene, model),
            UiMode::Env => fx::draw_env(&mut scene, model),
            UiMode::Log => fx::draw_log(&mut scene, model),
            UiMode::Wave => wave::draw_wave(&mut scene, model),
            UiMode::Chords => chords::draw_chords(&mut scene, model),
            UiMode::Arp => arp::draw_arp(&mut scene, model),
        }
        apply_content_shift(&mut scene, model.ui_shift, crate::layout::HUD_H);
    }
    chrome::draw_power_warn(&mut scene, model);
    let _ = (SCREEN_W, SCREEN_H);
    scene
}
fn apply_content_shift(scene: &mut Scene, shift: (i32, i32), hud_h: i32) {
    if shift == (0, 0) {
        return;
    }
    let (dx, dy) = shift;
    let hud = hud_h as f32;
    for q in &mut scene.color {
        if q.y >= hud {
            q.x += dx as f32;
            q.y += dy as f32;
        }
    }
    for g in &mut scene.glyphs {
        if g.y >= hud {
            g.x += dx as f32;
            g.y += dy as f32;
        }
    }
}
fn clip_text(s: &str, max_px: i32, scale: i32) -> String {
    let stride = crate::font::GLYPH_STRIDE * scale.max(1);
    let max_chars = (max_px / stride.max(1)).max(1) as usize;
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let keep = max_chars.saturating_sub(1);
        let mut out: String = s.chars().take(keep).collect();
        out.push('…');
        out
    }
}
pub fn draw_piano_overview(
    scene: &mut Scene,
    notes: &[song_viz::VizNote],
    length: u32,
    playhead: u32,
    bar: Rect,
) {
    scene.fill_rect(bar, 0x12141f);
    if notes.is_empty() {
        return;
    }
    let (lo, hi) = piano_roll::pitch_range(notes);
    let span = (hi - lo).max(1) as f32;
    let w = bar.w.max(1) as f32;
    let h = bar.h.max(1) as f32;
    let length = length.max(1);
    for note in notes {
        let x0 = bar.x as f32 + (note.start as f32 / length as f32) * w;
        let x1 = bar.x as f32 + (note.end.min(length) as f32 / length as f32) * w;
        let y = bar.y as f32 + (1.0 - (note.note.saturating_sub(lo) as f32 + 0.5) / span) * h;
        scene.fill(
            x0,
            y,
            (x1 - x0).max(1.5),
            2.0,
            song_viz::note_color(note, false),
        );
    }
    let px = bar.x as f32 + (playhead.min(length) as f32 / length as f32) * w;
    scene.fill(px, bar.y as f32, 2.0, h, 0xfbf1c7);
}
pub fn draw_piano_roll(
    scene: &mut Scene,
    notes: &[song_viz::VizNote],
    length: u32,
    playhead: u32,
    playing: bool,
    looping: bool,
    roll: Rect,
) {
    let keys = piano_roll::key_gutter(roll);
    scene.fill_rect(roll, 0x0c0e18);
    if notes.is_empty() {
        scene.text_centered(roll, "empty clip", 0x7c6f64, 2);
        return;
    }
    let (lo, hi) = piano_roll::pitch_range(notes);
    let rows = (hi - lo + 1).max(1) as f32;
    let row_h = roll.h as f32 / rows;
    let (behind, ahead) = piano_roll::window_ticks();
    let win_lo = playhead.saturating_sub(behind);
    let win_hi = playhead.saturating_add(ahead);
    let ph_x = piano_roll::playhead_x(roll);

    for n in lo..=hi {
        let row = (hi - n) as f32;
        let y = roll.y as f32 + row * row_h;
        if n % 12 == 0 {
            scene.fill(roll.x as f32, y, roll.w as f32, 1.0, 0x1d2233);
        }
        let key_color = if song_viz::key_is_black(n) {
            0x1a1c28
        } else {
            0x2a2d3c
        };
        scene.fill(keys.x as f32, y, keys.w as f32, row_h.max(1.0), key_color);
    }

    let draw_note = |scene: &mut Scene, note: &song_viz::VizNote, start: i64, end: i64| {
        if end <= win_lo as i64 || start >= win_hi as i64 {
            return;
        }
        if note.note < lo || note.note > hi {
            return;
        }
        let x0 =
            piano_roll::tick_x(start, playhead as i64, roll).max(keys.x as f32 + keys.w as f32);
        let x1 = piano_roll::tick_x(end, playhead as i64, roll).min((roll.x + roll.w) as f32);
        if x1 < keys.x as f32 + keys.w as f32 || x0 > (roll.x + roll.w) as f32 {
            return;
        }
        let nw = (x1 - x0).max(2.0);
        let row = (hi - note.note) as f32;
        let y = roll.y as f32 + row * row_h + 1.0;
        let nh = (row_h - 2.0).max(2.0);
        let active = playing && note.sounding_at(playhead);
        let color = song_viz::note_color(note, active);
        if active {
            scene.fill(x0 - 1.0, y - 1.0, nw + 2.0, nh + 2.0, 0xffffff);
        }
        scene.fill(x0, y, nw, nh, color);
    };

    for note in notes {
        draw_note(scene, note, note.start as i64, note.end as i64);
        if looping && playing {
            draw_note(
                scene,
                note,
                note.start as i64 + length as i64,
                note.end as i64 + length as i64,
            );
            draw_note(
                scene,
                note,
                note.start as i64 - length as i64,
                note.end as i64 - length as i64,
            );
        }
    }

    scene.fill(ph_x - 3.0, roll.y as f32, 7.0, roll.h as f32, 0x1d3344);
    scene.fill(ph_x, roll.y as f32, 2.0, roll.h as f32, 0x8ec07c);
}
mod tests {
    use super::*;
    use super::dj::DJ_DECK_COL;
    use super::dj::DJ_SCRUB_NEEDLE;
    use super::songs::{SONG_NAME, SONG_BPM};
    use super::helpers::{adsr_curve_norm, SCOPE_LEFT, SCOPE_RIGHT};
    use super::library::BrowserView;
    use crate::client::Outbox;
    use crate::model::NativeModel;

    fn glyph_box(g: &GlyphQuad) -> (f32, f32, f32, f32) {
        (g.x, g.y, g.x + g.w, g.y + g.h)
    }

    fn inside(g: &GlyphQuad, r: Rect) -> bool {
        let (x0, y0, x1, y1) = glyph_box(g);
        x0 >= r.x as f32 - 0.5
            && y0 >= r.y as f32 - 0.5
            && x1 <= (r.x + r.w) as f32 + 0.5
            && y1 <= (r.y + r.h) as f32 + 0.5
    }

    fn center_in(g: &GlyphQuad, r: Rect) -> bool {
        let (x0, y0, x1, y1) = glyph_box(g);
        let (cx, cy) = ((x0 + x1) * 0.5, (y0 + y1) * 0.5);
        cx >= r.x as f32 && cx < (r.x + r.w) as f32 && cy >= r.y as f32 && cy < (r.y + r.h) as f32
    }

    #[derive(Debug, Clone, Copy)]
    enum DjCase {
        Empty,
        Loaded,
        Extreme,
        Picker,
        /// Mid-drag on deck B's waveform with a LOAD tap pending on deck A.
        Scrubbing,
    }

    fn dj_model(style: FontStyle, case: DjCase) -> NativeModel {
        use jambox_protocol::{DjDeckInfo, DjDeckStatusReply, DjInfoReply};
        let mut m = NativeModel::new();
        m.font_style = style;
        m.set_mode(UiMode::Dj);
        let long = "WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW";
        let extreme = matches!(case, DjCase::Extreme | DjCase::Picker);
        if !matches!(case, DjCase::Empty) {
            m.dj.set_info(DjInfoReply {
                gen: 1,
                decks: (0..2)
                    .map(|d| DjDeckInfo {
                        path: format!("/music/{d}.mp3"),
                        title: if extreme { long.into() } else { "Track Two - Artist".into() },
                        bpm: 174.0,
                        duration_sec: 899.0,
                        overview: (0..480).map(|i| (i * 7 % 256) as u8).collect(),
                        loading: extreme && d == 1,
                        error: String::new(),
                    })
                    .collect(),
            });
            for d in 0..2 {
                m.status.dj.decks[d] = DjDeckStatusReply {
                    loaded: true,
                    playing: true,
                    position_sec: 898.0,
                    duration_sec: 899.0,
                    cue_sec: if extreme { 897.0 } else { 0.0 },
                    bpm: 187.9,
                    track_bpm: 174.0,
                    beat: 3.5,
                    tempo_pct: 8.0,
                    level: 1.0,
                    filter: if d == 0 { 0.0 } else { 1.0 },
                    tempo: if extreme { 0.0 } else { 1.0 },
                    synced: d == 1,
                    loop_active: extreme,
                    loop_capturing: extreme && d == 1,
                    loop_captured: extreme && d == 1,
                    loop_beats: 13.37,
                    loop_exp: if extreme { jambox_core::DJ_LOOP_EXP_MIN } else { 2 },
                    loop_start_sec: 890.0,
                    loop_end_sec: 890.1,
                };
            }
            m.status.dj.crossfader = 1.0;
            m.status.dj.master = 1.0;
        }
        if matches!(case, DjCase::Picker) {
            m.library.entries = (0..9)
                .map(|i| pidi_tracks::BrowseEntry {
                    kind: pidi_tracks::BrowseKind::Track,
                    path: format!("/music/{i}.mp3").into(),
                    name: format!("{i} {long}.mp3"),
                    meta: None,
                })
                .collect();
            m.dj.open_picker(0);
            m.library.selected = 8;
        }
        if matches!(case, DjCase::Scrubbing) {
            m.dj.scrub_to(1, 0.999);
            let mut outbox = crate::client::Outbox::new();
            m.dj.tap_load(
                0,
                true,
                std::time::Instant::now(),
                std::time::Duration::from_secs(60),
                &mut outbox,
            );
        }
        m
    }

    #[test]
    fn dj_screen_text_stays_in_its_box_and_never_overlaps() {
        for style in [FontStyle::Retro, FontStyle::Smooth] {
            for case in [
                DjCase::Empty,
                DjCase::Loaded,
                DjCase::Extreme,
                DjCase::Picker,
                DjCase::Scrubbing,
            ] {
                let model = dj_model(style, case);
                let layout = model.layout;
                let scene = build(&model);
                let tag = format!("{style:?} {case:?}");
                let body: Vec<&GlyphQuad> = scene
                    .glyphs
                    .iter()
                    .filter(|g| g.y >= HUD_H as f32)
                    .collect();
                assert!(!body.is_empty(), "{tag}: no text");
                for g in &body {
                    assert!(
                        g.x >= 0.0 && g.x + g.w <= SCREEN_W as f32 && g.y + g.h <= SCREEN_H as f32,
                        "{tag}: glyph off screen {:?}",
                        glyph_box(g)
                    );
                }
                // Retro is monospace, so any glyph overlap is two strings on top
                // of each other. Smooth kerns lowercase pairs ("mp") by a pixel
                // or two; there the per-box check below carries the guarantee
                // (layout tests already prove the boxes are disjoint).
                if style == FontStyle::Retro {
                    for (i, a) in body.iter().enumerate() {
                        let (ax0, ay0, ax1, ay1) = glyph_box(a);
                        for b in &body[i + 1..] {
                            let (bx0, by0, bx1, by1) = glyph_box(b);
                            let ow = ax1.min(bx1) - ax0.max(bx0);
                            let oh = ay1.min(by1) - ay0.max(by0);
                            assert!(
                                !(ow > 1.5 && oh > 1.5),
                                "{tag}: glyphs overlap at {:?} / {:?}",
                                glyph_box(a),
                                glyph_box(b)
                            );
                        }
                    }
                }

                // Every labelled box keeps its text inside, and every glyph
                // belongs to one of them.
                let mut boxes: Vec<Rect> = (0..8).map(|i| layout.dj_pad_cell(i)).collect();
                if model.dj.picker.is_some() {
                    let b = layout.dj_browser();
                    boxes.extend(browser_boxes(b, &DJ_COLUMNS, true));
                    for rect in [b.bar_button(), b.up(), b.down(), b.page_label()] {
                        assert!(body.iter().any(|g| center_in(g, rect)), "{tag}: {rect:?} unlabeled");
                    }
                    let page = body.iter().filter(|g| center_in(g, b.page_label())).count();
                    assert_eq!(page, "2/2".len(), "{tag}: selection 9 of 9 is on page 2/2");
                    let toggle = body.iter().filter(|g| center_in(g, b.bar_button())).count();
                    assert!(toggle >= "TODECKB".len(), "{tag}: TO DECK B fits whole, got {toggle}");
                    let load = body.iter().filter(|g| center_in(g, layout.dj_pad_cell(4))).count();
                    assert!((5..=6).contains(&load), "{tag}: pad 1 reads LOAD A, got {load}");
                } else {
                    for index in 0..Layout::DJ_SLIDER_COUNT {
                        let rect = layout.dj_slider(index);
                        assert!(body.iter().any(|g| center_in(g, rect)), "{tag}: slider {index} unlabeled");
                        boxes.push(rect);
                    }
                    for deck in 0..2 {
                        boxes.push(layout.dj_load_btn(deck));
                        boxes.push(layout.dj_title_rect(deck));
                        boxes.push(layout.dj_bpm_rect(deck));
                        boxes.push(layout.dj_tempo_rect(deck));
                        boxes.push(layout.dj_time_rect(deck));
                        boxes.push(layout.dj_loop_chip(deck));
                        assert!(
                            body.iter().any(|g| center_in(g, layout.dj_loop_chip(deck))),
                            "{tag}: loop length must be on screen"
                        );
                    }
                }
                for g in &body {
                    let owner = boxes.iter().find(|r| center_in(g, **r));
                    let Some(owner) = owner else {
                        panic!("{tag}: stray glyph {:?}", glyph_box(g));
                    };
                    assert!(inside(g, *owner), "{tag}: text spills out of {owner:?}: {:?}", glyph_box(g));
                }
            }
        }
    }

    fn library_model(style: FontStyle, view: Option<crate::library::TransferView>) -> NativeModel {
        use crate::library::{LibrarySource, RowStatus};
        let mut m = NativeModel::new();
        m.font_style = style;
        m.set_mode(UiMode::Library);
        let long = "WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW";
        m.library.source = LibrarySource::Usb;
        m.library.usb = pidi_tracks::UsbVolumeState::Present {
            mount: "/media/pi/STICK".into(),
            label: "STICK".into(),
            read_only: true,
            has_audio: true,
        };
        m.library.entries = (0..70)
            .map(|i| {
                let path: std::path::PathBuf = format!("/media/pi/STICK/{i}.mp3").into();
                let mut meta = pidi_tracks::TrackMeta::from_path(&path);
                meta.title = Some(format!("{i} {long}"));
                meta.artist = (i % 2 == 0).then(|| long.to_string());
                meta.duration_secs = Some(3_725.0 + i as f32);
                pidi_tracks::BrowseEntry {
                    kind: pidi_tracks::BrowseKind::Track,
                    path,
                    name: format!("{i}.mp3"),
                    meta: Some(meta),
                }
            })
            .collect();
        m.library.test_transfer = view.map(|v| (v, RowStatus::NoSpace));
        m
    }

    const DJ_COLUMNS: [crate::browser::Column; 4] = [
        crate::browser::ARTIST,
        crate::browser::TITLE,
        crate::browser::LENGTH,
        DJ_DECK_COL,
    ];

    /// Every text box the shared browser draws into, cells before rows.
    fn browser_boxes(
        b: crate::browser::BrowserLayout,
        cols: &[crate::browser::Column],
        with_button: bool,
    ) -> Vec<Rect> {
        let mut boxes = vec![b.title(with_button), b.page_label(), b.up(), b.down()];
        if with_button {
            boxes.push(b.bar_button());
        }
        boxes.extend(b.columns(b.header(), cols));
        for row in 0..b.rows() {
            boxes.extend(b.columns(b.row(row), cols));
        }
        boxes
    }

    fn assert_text_boxed(tag: &str, body: &[&GlyphQuad], boxes: &[Rect], retro: bool) {
        if retro {
            for (i, a) in body.iter().enumerate() {
                let (ax0, ay0, ax1, ay1) = glyph_box(a);
                for b in &body[i + 1..] {
                    let (bx0, by0, bx1, by1) = glyph_box(b);
                    let ow = ax1.min(bx1) - ax0.max(bx0);
                    let oh = ay1.min(by1) - ay0.max(by0);
                    assert!(!(ow > 1.5 && oh > 1.5), "{tag}: glyphs overlap");
                }
            }
        }
        for g in body {
            let Some(owner) = boxes.iter().find(|r| center_in(g, **r)) else {
                panic!("{tag}: stray glyph {:?}", glyph_box(g));
            };
            assert!(inside(g, *owner), "{tag}: text spills out of {owner:?}");
        }
    }

    #[test]
    fn library_columns_progress_and_buttons_never_overlap() {
        use crate::browser::{ARTIST, LENGTH, STATUS, TITLE};
        use crate::library::{TransferKind, TransferView};
        let views = [
            None,
            Some(TransferView {
                kind: TransferKind::Copying,
                headline: "COPYING 188/188  100%".into(),
                file: 0.45,
                overall: 0.9,
                keep_usb_in: true,
            }),
            Some(TransferView {
                kind: TransferKind::Ejecting,
                headline: "EJECTING USB".into(),
                file: 0.0,
                overall: 0.0,
                keep_usb_in: true,
            }),
            Some(TransferView {
                kind: TransferKind::Failed,
                headline: "EJECT FAILED: USB busy (a file is still open) and more words".into(),
                file: 0.0,
                overall: 0.0,
                keep_usb_in: false,
            }),
        ];
        for style in [FontStyle::Retro, FontStyle::Smooth] {
            for view in &views {
                let model = library_model(style, view.clone());
                let layout = model.layout;
                let b = layout.library_browser();
                let scene = build(&model);
                let tag = format!("{style:?} {:?}", view.as_ref().map(|v| v.kind));
                let body: Vec<&GlyphQuad> =
                    scene.glyphs.iter().filter(|g| g.y >= HUD_H as f32).collect();
                let mut boxes: Vec<Rect> = (0..8).map(|i| layout.library_btn_cell(i)).collect();
                if view.as_ref().is_some_and(|v| v.keep_usb_in) {
                    boxes.push(b.banner_headline());
                    boxes.push(b.banner_warning());
                }
                boxes.extend(browser_boxes(b, &[ARTIST, TITLE, LENGTH, STATUS], false));
                assert_text_boxed(&tag, &body, &boxes, style == FontStyle::Retro);
                assert!(b.rows() >= 6, "{tag}: the list fills its height");
                let row0 = b.columns(b.row(0), &[ARTIST, TITLE, LENGTH, STATUS]);
                let last = b.columns(b.row(b.rows() - 1), &[ARTIST, TITLE, LENGTH, STATUS]);
                assert!(
                    body.iter().any(|g| center_in(g, last[1])),
                    "{tag}: the bottom row is populated"
                );
                let status_chars = body.iter().filter(|g| center_in(g, row0[3])).count();
                if view.is_some() {
                    assert!(status_chars >= "NOSPACE".len(), "{tag}: NO SPACE fits whole");
                }
                assert_eq!(
                    body.iter().filter(|g| center_in(g, row0[2])).count(),
                    "62:05".len(),
                    "{tag}: m:ss fits"
                );
                assert!(
                    body.iter().any(|g| center_in(g, row0[1])),
                    "{tag}: long titles are cut with an ellipsis, not dropped"
                );
                if view.as_ref().is_some_and(|v| v.keep_usb_in) {
                    let warn = b.banner_warning();
                    assert!(
                        body.iter().filter(|g| center_in(g, warn)).count() >= "DONOTREMOVEUSB".len(),
                        "{tag}: warning fits whole"
                    );
                } else if view.is_none() {
                    assert_eq!(
                        body.iter().filter(|g| center_in(g, b.page_label())).count(),
                        "1/12".len(),
                        "{tag}: 70 tracks at 6 a page"
                    );
                }
            }
        }
    }

    #[test]
    fn song_browser_text_stays_in_its_columns() {
        for style in [FontStyle::Retro, FontStyle::Smooth] {
            for count in [0usize, 30] {
                let mut model = NativeModel::new();
                model.font_style = style;
                model.set_mode(UiMode::Songs);
                model.song_files = (0..count)
                    .map(|i| format!("/songs/{i:02} WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW.mid").into())
                    .collect();
                model.song_bpms = (0..count).map(|i| (i % 2 == 1).then_some(128.0)).collect();
                model.song_selected = count.saturating_sub(1);
                let layout = model.layout;
                let b = layout.song_browser();
                let scene = build(&model);
                let tag = format!("{style:?} songs={count}");
                let list_area = |g: &&GlyphQuad| {
                    let r = b.rect;
                    let (cx, cy) = (g.x + g.w / 2.0, g.y + g.h / 2.0);
                    cx >= r.x as f32 && cx < (r.x + r.w) as f32 && cy >= r.y as f32 && cy < (r.y + r.h) as f32
                };
                let body: Vec<&GlyphQuad> = scene.glyphs.iter().filter(list_area).collect();
                let mut boxes = browser_boxes(b, &[SONG_NAME, SONG_BPM], false);
                if count == 0 {
                    // The empty-list hint spans the whole first row.
                    boxes.insert(0, b.row(0));
                }
                assert_text_boxed(&tag, &body, &boxes, style == FontStyle::Retro);
                if count > 0 {
                    let rows = b.rows();
                    let last_page_rows = (count - 1) % rows + 1;
                    let bpm = b.columns(b.row(last_page_rows - 1), &[SONG_NAME, SONG_BPM])[1];
                    assert!(body.iter().any(|g| center_in(g, bpm)), "{tag}: BPM shows");
                }
            }
        }
    }

    #[test]
    fn dj_shows_loop_length_and_halve_double_labels() {
        let model = dj_model(FontStyle::Retro, DjCase::Extreme);
        let scene = build(&model);
        let chip = model.layout.dj_loop_chip(0);
        let chars = scene.glyphs.iter().filter(|g| center_in(g, chip)).count();
        assert_eq!(chars, "LOOP 1/32".chars().count());
        let st = &model.status.dj.decks[0];
        assert_eq!(crate::dj::pad_label(st, 0, jambox_core::DjButton::Cue), "A HALVE");
        assert_eq!(crate::dj::pad_label(st, 0, jambox_core::DjButton::Loop), "A LOOP 1/32");
        let b = &model.status.dj.decks[1];
        assert_eq!(crate::dj::pad_label(b, 1, jambox_core::DjButton::Loop), "B CAPTURE");
        let chip_b = model.layout.dj_loop_chip(1);
        let chars = scene.glyphs.iter().filter(|g| center_in(g, chip_b)).count();
        assert_eq!(chars, "LOOP 13.4".chars().count());
    }

    #[test]
    fn dj_bpm_shows_dashes_when_analysis_failed_or_is_running() {
        let bpm_text = |model: &NativeModel, deck: usize| {
            let rect = model.layout.dj_bpm_rect(deck);
            build(model)
                .glyphs
                .iter()
                .filter(|g| center_in(g, rect))
                .count()
        };
        let mut model = dj_model(FontStyle::Retro, DjCase::Loaded);
        assert_eq!(bpm_text(&model, 0), "187.9 (174.0)".len(), "real analysis result");
        model.status.dj.decks[0].bpm = 0.0;
        assert_eq!(bpm_text(&model, 0), "-- BPM".len(), "no pulse found");
        model.dj.info.decks[1].loading = true;
        assert_eq!(bpm_text(&model, 1), "-- BPM".len(), "still analysing");
        let empty = dj_model(FontStyle::Retro, DjCase::Empty);
        assert_eq!(bpm_text(&empty, 0), 0, "empty deck shows nothing");
    }

    #[test]
    fn dj_deck_shows_tempo_percent_and_the_original_bpm() {
        let text_in_rect = |model: &NativeModel, rect: Rect| {
            build(model)
                .glyphs
                .iter()
                .filter(|g| center_in(g, rect))
                .count()
        };
        let mut model = dj_model(FontStyle::Retro, DjCase::Loaded);
        let st = &mut model.status.dj.decks[1];
        st.bpm = 120.0;
        st.track_bpm = 107.0;
        st.tempo_pct = 12.149;
        st.synced = true;
        let layout = model.layout;
        assert_eq!(text_in_rect(&model, layout.dj_bpm_rect(1)), "120.0 (107.0)".len());
        assert_eq!(text_in_rect(&model, layout.dj_tempo_rect(1)), "+12.1%".len());
        let index = crate::dj::tempo_slider_index(1).unwrap();
        assert_eq!(
            crate::dj::slider_label(index, model.dj.shown_slider(&model.status.dj, index)),
            "B TEMPO +12.1%"
        );
        // Past the ±16 % range the fader pins but the readout stays true.
        model.status.dj.decks[1].tempo_pct = 25.0;
        let shown = model.dj.shown_slider(&model.status.dj, index);
        assert!(shown > 1.0);
        assert_eq!(crate::dj::slider_label(index, shown), "B TEMPO +25.0%");
        assert_eq!(text_in_rect(&model, layout.dj_tempo_rect(1)), "+25.0%".len());
    }

    #[test]
    fn dj_scrub_draws_a_needle_and_the_target_time() {
        let mut model = dj_model(FontStyle::Retro, DjCase::Loaded);
        model.dj.scrub_to(1, 0.5);
        let scene = build(&model);
        let wave = model.layout.dj_overview_rect(1);
        let needle: Vec<&ColorQuad> = scene
            .color
            .iter()
            .filter(|q| q.color == DJ_SCRUB_NEEDLE)
            .collect();
        assert_eq!(needle.len(), 1, "one needle, on the scrubbed deck only");
        let mid = (wave.x + wave.w / 2) as f32;
        assert!((needle[0].x + needle[0].w / 2.0 - mid).abs() <= 3.0);
        assert!(needle[0].y >= wave.y as f32 && needle[0].y + needle[0].h <= (wave.y + wave.h) as f32);
        let time = model.layout.dj_time_rect(1);
        let seek_glyphs = scene
            .glyphs
            .iter()
            .filter(|g| center_in(g, time) && g.color == DJ_SCRUB_NEEDLE)
            .count();
        assert!(seek_glyphs >= "SEEK 7:29".len(), "target time shown while dragging");
    }

    fn fm_model(style: FontStyle, extreme: bool, keys: bool) -> NativeModel {
        let mut m = NativeModel::new();
        m.font_style = style;
        m.set_mode(UiMode::Fm);
        m.layout.show_on_screen_keys = keys;
        if !keys {
            m.midi_in_connected = "MPK mini".into();
        }
        if extreme {
            // Longer than the 12-char editor limit: a session file can hold more.
            m.fm_patch_name = "WWWWWWWWWWWWWWWWWWWWWWWWWWWWWW".into();
            m.fm_params = [1.0, 1.0, 1.0, 1.0];
            m.fm_width = 1.0;
            m.fm_selected = 5;
            for op in m.fm_ops.iter_mut() {
                op.fold = 1.0;
                op.audio = 1.0;
            }
        }
        m
    }

    #[test]
    fn fm_screen_text_stays_in_its_box_and_never_overlaps() {
        let labels = ["RATIO", "OUT", "FOLD", "ENV", "WIDE", "GLIDE"];
        for style in [FontStyle::Retro, FontStyle::Smooth] {
            for (extreme, keys) in [(false, true), (true, true), (true, false), (false, false)] {
                for clang in [0.0f32, 0.35, 0.75, 1.0] {
                    let mut model = fm_model(style, extreme, keys);
                    model.fm_params[0] = clang;
                    let layout = model.layout;
                    let scene = build(&model);
                    let tag = format!("{style:?} extreme={extreme} keys={keys} clang={clang}");

                    let body: Vec<&GlyphQuad> = scene
                        .glyphs
                        .iter()
                        .filter(|g| g.y >= HUD_H as f32)
                        .collect();
                    assert!(!body.is_empty());
                    for g in &body {
                        assert!(
                            g.x >= 0.0 && g.x + g.w <= SCREEN_W as f32 && g.y + g.h <= SCREEN_H as f32,
                            "{tag}: glyph off screen {:?}",
                            glyph_box(g)
                        );
                    }

                    // No two glyphs may overlap (ignores 1px antialias touching).
                    for (i, a) in body.iter().enumerate() {
                        let (ax0, ay0, ax1, ay1) = glyph_box(a);
                        for b in &body[i + 1..] {
                            let (bx0, by0, bx1, by1) = glyph_box(b);
                            let ow = ax1.min(bx1) - ax0.max(bx0);
                            let oh = ay1.min(by1) - ay0.max(by0);
                            assert!(
                                !(ow > 1.5 && oh > 1.5),
                                "{tag}: glyphs overlap at {:?} / {:?}",
                                glyph_box(a),
                                glyph_box(b)
                            );
                        }
                    }

                    // Every control's text stays inside the control.
                    let controls = [
                        layout.fm_patch_button(),
                        layout.fm_undo(),
                        layout.fm_save(),
                        layout.fm_clear(),
                        layout.fm_oct_down(),
                        layout.fm_oct_up(),
                        layout.fm_mono(),
                    ];
                    for rect in controls {
                        let owned: Vec<_> = body.iter().filter(|g| center_in(g, rect)).collect();
                        assert!(!owned.is_empty(), "{tag}: control {rect:?} has no text");
                        for g in owned {
                            assert!(inside(g, rect), "{tag}: text spills out of {rect:?}");
                        }
                    }

                    // Slider names: inside their own column, never touching a neighbour.
                    let mut spans = Vec::new();
                    for index in 0..Layout::FM_SLIDER_COUNT {
                        let col = layout.fm_slider(index);
                        let band = layout.fm_slider_label(index);
                        let owned: Vec<_> = body
                            .iter()
                            .filter(|g| center_in(g, band))
                            .collect();
                        assert!(
                            !owned.is_empty(),
                            "{tag}: {} label must be visible in {}",
                            labels[index],
                            index
                        );
                        for g in &owned {
                            assert!(
                                inside(g, col),
                                "{tag}: {} spills out of its fader column",
                                labels[index]
                            );
                        }
                        let left = owned.iter().map(|g| g.x).fold(f32::MAX, f32::min);
                        let right = owned.iter().map(|g| g.x + g.w).fold(0.0, f32::max);
                        spans.push((left, right));
                    }
                    for pair in spans.windows(2) {
                        assert!(pair[0].1 + 2.0 <= pair[1].0, "{tag}: slider names touch: {pair:?}");
                    }
                    assert!(
                        spans.last().unwrap().1 <= SCREEN_W as f32 - 8.0,
                        "{tag}: WIDE runs into the screen edge"
                    );

                    // Ratio readout sits under RATIO, inside its column and clear of the keys.
                    let readout = layout.fm_ratio_readout();
                    let owned: Vec<_> = body.iter().filter(|g| center_in(g, readout)).collect();
                    assert!(!owned.is_empty(), "{tag}: ratio readout missing");
                    assert!(owned.iter().all(|g| inside(g, readout)), "{tag}: readout spills");
                    if keys {
                        assert!(readout.y + readout.h <= layout.synth_keys.y, "{tag}: readout hits keys");
                    }
                }
            }
        }
    }

    #[test]
    fn fm_patch_list_and_name_entry_keep_text_inside_their_boxes() {
        for style in [FontStyle::Retro, FontStyle::Smooth] {
            let mut model = fm_model(style, false, true);
            let long = "W".repeat(40);
            let patch = crate::session::FmUserPatch::from_six([[0.0; 5]; 6], [[0.0; 6]; 6]);
            model.fm_patches = vec![
                crate::session::FmNamedPatch { name: long.clone(), patch },
                crate::session::FmNamedPatch { name: "W".into(), patch },
            ];
            model.fm_patches_open = true;
            let scene = build(&model);
            let n = jambox_core::FM_RECIPE_COUNT + model.fm_patches.len();
            let grid = model.layout.fm_patch_grid(n);
            for index in grid.visible_range(model.fm_patch_scroll) {
                let cell = grid.cell_rect(index, model.fm_patch_scroll);
                if cell.y < grid.viewport.y || cell.y + cell.h > grid.viewport.y + grid.viewport.h {
                    continue;
                }
                for g in scene.glyphs.iter().filter(|g| center_in(g, cell)) {
                    assert!(inside(g, cell), "{style:?}: patch {index} label spills out of its cell");
                }
            }

            model.fm_patches_open = false;
            model.fm_name_open = true;
            model.fm_name_buf = "WWWWWWWWWWWW".into();
            let scene = build(&model);
            let entry = model.layout.fm_name_entry();
            let owned: Vec<_> = scene.glyphs.iter().filter(|g| center_in(g, entry)).collect();
            assert_eq!(owned.len(), 12);
            assert!(owned.iter().all(|g| inside(g, entry)), "{style:?}: name spills out of the entry box");
        }
    }

    #[test]
    fn fm_layout_columns_do_not_collide() {
        let layout = NativeModel::new().layout;
        let graph = layout.fm_graph();
        let scope = layout.fm_scope();
        assert!(graph.x + graph.w < scope.x, "graph and scope touch");
        let first = layout.fm_slider_label(0);
        assert!(scope.x + scope.w < first.x, "scope runs into the sliders");
        let last = layout.fm_slider_label(Layout::FM_SLIDER_COUNT - 1);
        assert!(last.x + last.w <= crate::layout::SCREEN_W - 8);
        for i in 1..Layout::FM_SLIDER_COUNT {
            let (a, b) = (layout.fm_slider_label(i - 1), layout.fm_slider_label(i));
            assert!(a.x + a.w <= b.x, "label columns {i} overlap");
        }
        // Operator decoration never reaches a neighbouring operator.
        let reach = layout.fm_op_extent();
        for a in 0..jambox_core::FM_OP_COUNT {
            for b in (a + 1)..jambox_core::FM_OP_COUNT {
                let (ax, ay) = layout.fm_op_center(a);
                let (bx, by) = layout.fm_op_center(b);
                let d = (((ax - bx).pow(2) + (ay - by).pow(2)) as f32).sqrt();
                assert!(d >= 2.0 * reach, "ops {a}/{b} can overlap: d={d} reach={reach}");
            }
        }
    }

    #[test]
    fn nav_brand_reads_pidi_with_lowercase_i_and_fits_before_back() {
        for style in [FontStyle::Retro, FontStyle::Smooth] {
            let mut model = NativeModel::new();
            model.font_style = style;
            let scene = build(&model);
            let brand: Vec<&GlyphQuad> = scene
                .glyphs
                .iter()
                .filter(|g| g.color == 0x00d4ff && g.y < model.layout.nav.h as f32)
                .collect();
            assert_eq!(brand.len(), 4, "{style:?}: P i D I");
            let i_quad = brand[1];
            let cap_i = brand[3];
            assert_ne!(
                (i_quad.u0, i_quad.v0),
                (cap_i.u0, cap_i.v0),
                "{style:?}: second glyph must be the lowercase i, not a capital I"
            );
            let right = brand.iter().map(|g| g.x + g.w).fold(0.0f32, f32::max);
            assert!(
                right < model.layout.nav_back().x as f32 - 4.0,
                "{style:?}: brand must clear the back button, right edge {right}"
            );
        }
    }

    #[test]
    fn punch_grid_division_flips_exactly_at_the_drawn_dividers() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        let scene = build(&model);
        for pad in [0usize, 5] {
            let cell = model.layout.punch_pad_cell(pad);
            let mut dividers: Vec<&ColorQuad> = scene
                .color
                .iter()
                .filter(|q| {
                    q.color == 0x7c6f64
                        && q.h <= 2.5
                        && q.w > 20.0
                        && q.x >= cell.x as f32 - 0.5
                        && q.x + q.w <= (cell.x + cell.w) as f32 + 1.0
                        && q.y > cell.y as f32
                        && q.y < (cell.y + cell.h) as f32
                })
                .collect();
            dividers.sort_by(|a, b| a.y.total_cmp(&b.y));
            assert_eq!(dividers.len(), jambox_core::PUNCH_GRID_TICKS.len());
            // Top divider separates the last two divisions, and so on down.
            for (k, quad) in dividers.iter().enumerate() {
                let upper = jambox_core::PUNCH_GRID_LABELS.len() - 1 - k;
                let top_row = quad.y as i32;
                let at = |py: i32| {
                    jambox_core::punch_grid_index(model.layout.punch_amount_at(pad, py))
                };
                assert_eq!(at(top_row), upper, "pad {pad}: row above divider {k}");
                assert_eq!(at(top_row + 1), upper - 1, "pad {pad}: row below divider {k}");
                assert_eq!(at(top_row - 6), upper, "pad {pad}: well above divider {k}");
                assert_eq!(at(top_row + 7), upper - 1, "pad {pad}: well below divider {k}");
            }
            // Slider ends clamp to the first and last division.
            let track = model.layout.punch_pad_track(pad);
            assert_eq!(
                jambox_core::punch_grid_index(model.layout.punch_amount_at(pad, track.y + track.h + 20)),
                0
            );
            assert_eq!(
                jambox_core::punch_grid_index(model.layout.punch_amount_at(pad, cell.y)),
                3
            );
        }
    }

    #[test]
    fn punch_fill_top_matches_touch_position() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        model.punch_amount[2] = 0.6;
        let scene = build(&model);
        let track = model.layout.punch_pad_track(2);
        let fill = scene
            .color
            .iter()
            .find(|q| q.color == 0x3c3836 && q.x == track.x as f32 && q.w == track.w as f32 && q.y > track.y as f32)
            .expect("fill quad");
        let amount_at_top = model.layout.punch_amount_at(2, fill.y as i32);
        assert!((amount_at_top - 0.6).abs() < 0.02, "fill edge reads {amount_at_top}");
        assert_eq!(fill.y + fill.h, (track.y + track.h) as f32);
    }

    #[test]
    fn punch_rpt_and_slice_draw_grid_ticks() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        let scene = build(&model);
        let ticks_in = |cell: Rect| {
            scene
                .color
                .iter()
                .filter(|q| {
                    q.color == 0x7c6f64
                        && q.h <= 2.5
                        && q.w > 20.0
                        && q.x >= cell.x as f32 - 0.5
                        && q.x + q.w <= (cell.x + cell.w) as f32 + 1.0
                        && q.y > cell.y as f32
                        && q.y < (cell.y + cell.h) as f32
                })
                .count()
        };
        assert!(
            ticks_in(model.layout.punch_pad_cell(0)) >= 3,
            "RPT should mark 1/8 1/16 1/32"
        );
        assert!(
            ticks_in(model.layout.punch_pad_cell(5)) >= 3,
            "SLICE should mark the same grid"
        );
        assert_eq!(
            ticks_in(model.layout.punch_pad_cell(1)),
            0,
            "continuous pads should not get grid ticks"
        );
        let labels = scene.glyphs.iter().filter(|g| g.color == 0xa89984).count();
        assert!(labels >= 8, "RPT and SLICE should label 1/4 1/8 1/16 1/32");
    }

    #[test]
    fn cells_are_one_batched_field() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Kaoss);
        assert!(model.kaoss_viz_style.is_cells());
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        model.finger_down(1, k.x + 40, k.y + 40, &mut out);
        model.tick(1.0 / 60.0, &mut out);
        let scene = build(&model);
        let cells = scene
            .color
            .iter()
            .filter(|q| {
                q.x >= model.layout.kaoss.x as f32
                    && q.y >= model.layout.kaoss.y as f32
                    && q.x < (model.layout.kaoss.x + model.layout.kaoss.w) as f32
                    && q.y < (model.layout.kaoss.y + model.layout.kaoss.h) as f32
                    && q.w >= 20.0
                    && q.h >= 20.0
                    && q.w < 80.0
                    && q.h < 80.0
            })
            .count();
        assert_eq!(cells, LED_COLS * LED_ROWS);
        assert!(!scene.glyphs.is_empty());
    }

    #[test]
    fn glow_mode_skips_led_grid() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Kaoss);
        model.kaoss_viz_style = kaoss_viz::KaossVizStyle::Glow;
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        model.finger_down(1, k.x + 40, k.y + 40, &mut out);
        for _ in 0..10 {
            model.tick(1.0 / 60.0, &mut out);
        }
        let scene = build(&model);
        let grid_cells = scene
            .color
            .iter()
            .filter(|q| {
                q.x >= model.layout.kaoss.x as f32
                    && q.y >= model.layout.kaoss.y as f32
                    && q.x < (model.layout.kaoss.x + model.layout.kaoss.w) as f32
                    && q.y < (model.layout.kaoss.y + model.layout.kaoss.h) as f32
                    && q.w >= 20.0
                    && q.h >= 20.0
                    && q.w < 80.0
                    && q.h < 80.0
            })
            .count();
        assert_eq!(grid_cells, 0, "GLOW should not paint the 12×7 LED grid");
        assert!(
            model.kaoss_glow_amp() > 0.1,
            "touch should ramp the glow envelope"
        );
        let field_cells = scene
            .color
            .iter()
            .filter(|q| {
                q.x >= model.layout.kaoss.x as f32
                    && q.y >= model.layout.kaoss.y as f32
                    && q.w > 0.0
                    && q.h > 0.0
                    && q.w < 40.0
                    && q.h < 40.0
            })
            .count();
        assert!(
            field_cells > 20,
            "GLOW should paint a soft light-field, got {field_cells}"
        );
    }

    #[test]
    fn program_picker_colors_note_and_fx_families() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Kaoss);
        model.kaoss_picker = Some(kaoss_ui::KaossPicker::Program);
        model.layout.apply_kaoss_prog_favs(true);
        model.kaoss_show_all = true;
        // Default NOTE filter — only teal tiles in the grid.
        assert_eq!(model.kaoss_prog_filter, kaoss_ui::KaossProgramFilter::Note);
        let scene = build(&model);
        let note_tile = scene
            .color
            .iter()
            .any(|q| q.color == 0x458588 && q.w > 40.0);
        assert!(note_tile, "NOTE programs should paint teal tiles");
        // Filter chips are always drawn.
        let note_chip = model.layout.kaoss_prog_filter_chip(0);
        assert!(scene.color.iter().any(|q| {
            (q.x - note_chip.x as f32).abs() < 2.0
                && (q.y - note_chip.y as f32).abs() < 2.0
                && q.color == 0x458588
        }));
        // ALL shows NOTE + FX families together.
        model.kaoss_prog_filter = kaoss_ui::KaossProgramFilter::All;
        let scene = build(&model);
        let fx_tile = scene
            .color
            .iter()
            .any(|q| q.color == 0xd65d0e && q.w > 40.0);
        let midi_tile = scene
            .color
            .iter()
            .any(|q| q.color == 0xb16286 && q.w > 40.0);
        assert!(fx_tile, "FX programs should paint orange tiles");
        assert!(midi_tile, "MIDI programs should paint purple tiles");
    }

    #[test]
    fn program_filter_chip_hit_switches_list() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Kaoss);
        model.kaoss_picker = Some(kaoss_ui::KaossPicker::Program);
        model.layout.apply_kaoss_prog_favs(true);
        let fx = model.layout.kaoss_prog_filter_chip(1);
        assert_eq!(
            model.layout.hit_kaoss_prog_filter(fx.x + 2, fx.y + 2),
            Some(crate::layout::Hit::KaossProgFilter(
                kaoss_ui::KaossProgramFilter::Fx
            ))
        );
        let mut out = Outbox::new();
        model.finger_down(1, fx.x + 2, fx.y + 2, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.kaoss_prog_filter, kaoss_ui::KaossProgramFilter::Fx);
        // MIDI chip still hit-able when Local-only (chip never hidden).
        model.kaoss_out = crate::session::OutMode::Local;
        let midi = model.layout.kaoss_prog_filter_chip(2);
        model.finger_down(2, midi.x + 2, midi.y + 2, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(model.kaoss_prog_filter, kaoss_ui::KaossProgramFilter::Midi);
    }

    #[test]
    fn note_program_draws_scale_grid_lines() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Kaoss);
        assert!(model.kaoss_show_grid_lines);
        assert!(kaoss_ui::program(model.kaoss_program).note);
        let scene = build(&model);
        let pad = model.layout.kaoss;
        let vert = scene
            .color
            .iter()
            .filter(|q| {
                q.w <= 8.0
                    && q.h >= (pad.h as f32) * 0.9
                    && q.x >= pad.x as f32 - 4.0
                    && q.x <= (pad.x + pad.w) as f32 + 4.0
                    && q.y >= pad.y as f32 - 2.0
            })
            .count();
        let horiz = scene
            .color
            .iter()
            .filter(|q| {
                q.h <= 8.0
                    && q.w >= (pad.w as f32) * 0.9
                    && q.y >= pad.y as f32 - 4.0
                    && q.y <= (pad.y + pad.h) as f32 + 4.0
                    && q.x >= pad.x as f32 - 2.0
            })
            .count();
        assert!(vert >= 8, "expected scale-note vertical lines, got {vert}");
        assert_eq!(horiz, 3, "expected Y guides at 25/50/75%, got {horiz}");
    }

    #[test]
    fn c8_one_octave_grid_uses_the_selected_start() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Kaoss);
        model.kaoss_root_midi = 108;
        model.kaoss_octaves = 1;
        let scene = build(&model);
        let pad = model.layout.kaoss;
        let vert = scene
            .color
            .iter()
            .filter(|q| {
                q.w <= 8.0
                    && q.h >= (pad.h as f32) * 0.9
                    && q.x >= pad.x as f32 - 4.0
                    && q.x <= (pad.x + pad.w) as f32 + 4.0
                    && q.y >= pad.y as f32 - 2.0
            })
            .count();
        // Ionian C8..C9 is 8 notes → 9 cell edges.
        assert!(
            (8..=12).contains(&vert),
            "C8 × 1 OCT should draw one-octave scale lines, got {vert}"
        );
    }

    #[test]
    fn mix_marks_playing_phrase() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Mix);
        model.phrases[0].empty = false;
        model.phrases[0].gain = 1.2;
        model.phrase_playing[0] = true;
        let scene = build(&model);
        let cell = model.layout.mix_pad_cell(0);
        let in_cell = |q: &ColorQuad| {
            q.x >= cell.x as f32 - 1.0
                && q.y >= cell.y as f32 - 1.0
                && q.x + q.w <= (cell.x + cell.w) as f32 + 1.0
                && q.y + q.h <= (cell.y + cell.h) as f32 + 1.0
        };
        assert!(
            scene
                .color
                .iter()
                .any(|q| q.color == 0x689d6a && in_cell(q)),
            "playing mix pad should paint green"
        );
        assert!(
            scene.glyphs.iter().any(|g| g.color == 0xb8bb26),
            "playing mix pad should label ON"
        );

        model.phrase_playing[0] = false;
        let scene = build(&model);
        assert!(
            !scene
                .color
                .iter()
                .any(|q| q.color == 0x689d6a && in_cell(q)),
            "idle mix pad should not use the playing green"
        );
    }

    #[test]
    fn pads_mode_draws_sixteen_tiles() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Pads);
        let scene = build(&model);
        let tiles = scene
            .color
            .iter()
            .filter(|q| {
                q.w > 100.0
                    && q.h > 50.0
                    && q.x >= model.layout.phrase_grid.x as f32
                    && q.y >= model.layout.phrase_grid.y as f32
            })
            .count();
        assert!(tiles >= 16);
    }

    #[test]
    fn fx_settings_does_not_draw_the_punch_pads() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        model.fx_settings_open = true;
        model.punch_grid_mode = jambox_core::PunchGridMode::Beat;
        let scene = build(&model);
        assert!(
            scene.color.iter().all(|q| q.color != 0xfb4934),
            "punch pad fills must not be in the settings scene"
        );
        assert!(scene
            .color
            .iter()
            .any(|q| { q.w > 700.0 && q.y >= crate::layout::HUD_H as f32 }));
    }

    #[test]
    fn stroke_mesh_is_linear_in_points_not_pixels() {
        // A 256-point trace with a full-height kick spike on every other
        // sample. The old rasterizer emitted a square per step, so this
        // would have been thousands of fills.
        let pts: Vec<(f32, f32)> = (0..256)
            .map(|i| {
                let x = 10.0 + i as f32 * 3.0;
                let y = if i % 2 == 0 { 20.0 } else { 460.0 };
                (x, y)
            })
            .collect();
        let mesh = stroke_mesh(&pts, 3.0);
        let segments = pts.len() - 1;
        assert_eq!(mesh.len(), segments * 6, "six vertices per segment");
        assert!(mesh.len() % 3 == 0);
        // Far fewer primitives than one fill per pixel of span.
        let pixel_fills: usize = pts
            .windows(2)
            .map(|w| ((w[1].1 - w[0].1).abs().max((w[1].0 - w[0].0).abs())) as usize)
            .sum();
        assert!(
            mesh.len() / 3 < pixel_fills / 20,
            "{} triangles vs {} per-pixel fills",
            mesh.len() / 3,
            pixel_fills
        );
        // Degenerate input produces nothing rather than NaN geometry.
        assert!(stroke_mesh(&[(5.0, 5.0)], 3.0).is_empty());
        assert!(stroke_mesh(&[(5.0, 5.0), (5.0, 5.0)], 3.0).is_empty());
        assert!(mesh.iter().all(|v| v[0].is_finite() && v[1].is_finite()));
    }

    #[test]
    fn env_mode_draws_live_adsr_curve_stroke() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Env);
        model.synth_params[3] = 0.2;
        model.env_decay = 0.4;
        model.env_sustain = 0.55;
        model.synth_params[4] = 0.7;
        let scene = build(&model);
        assert!(
            scene.strokes.iter().any(|s| s.color == 0xd3869b && s.points.len() == 5),
            "ENV must stroke the 5-corner ADSR outline, got {} strokes",
            scene.strokes.len()
        );
        // No shaded body under the curve — only the plot backdrop + thin guides
        // + corner markers (keeps ENV cheap on the Pi).
        let plot = model.layout.env_plot();
        let under_fill = scene.color.iter().filter(|q| {
            q.color == 0x3d2c40
                && q.x >= plot.x as f32
                && q.x <= (plot.x + plot.w) as f32
                && q.h > 8.0
        }).count();
        assert_eq!(under_fill, 0, "ENV must not shade under the ADSR curve");
        let a = adsr_curve_norm(0.1, 0.2, 1.0, 0.3);
        let b = adsr_curve_norm(0.9, 0.2, 0.2, 0.3);
        assert!(
            (a[1].0 - b[1].0).abs() > 0.05,
            "longer attack must widen the first stage"
        );
        assert!((a[2].1 - 1.0).abs() < 1e-4);
        assert!((b[2].1 - 0.2).abs() < 1e-4);
    }

    #[test]
    fn wave_mode_submits_one_stroke_per_trace() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Wave);
        for (i, s) in model.wave_left.iter_mut().enumerate() {
            *s = ((i % 7) as i16 - 3) * 4000;
        }
        for (i, s) in model.wave_right.iter_mut().enumerate() {
            *s = ((i % 5) as i16 - 2) * 6000;
        }
        for (i, s) in model.wave_sub.iter_mut().enumerate() {
            *s = if i % 32 == 0 { 20000 } else { 0 };
        }
        let scene = build(&model);
        assert_eq!(scene.strokes.len(), 3, "left, right, sub");
        for (stroke, signal) in scene.strokes.iter().zip(model.wave_signals) {
            assert_eq!(stroke.color, signal.color());
            assert_eq!(stroke.thickness, signal.thickness.clamp(1.0, 8.0));
            assert!(stroke.points.len() >= jambox_protocol::WAVE_VIZ_POINTS);
        }
        // No per-pixel square spam: the fill count is chrome only, so it does
        // not move when the waves go from silence to full-scale spikes.
        let mut silent = NativeModel::new();
        silent.set_mode(UiMode::Wave);
        let quiet = build(&silent);
        assert_eq!(
            scene.color.len(),
            quiet.color.len(),
            "wave samples must not change the number of color quads"
        );
    }

    #[test]
    fn synth_live_scope_draws_left_and_right_traces() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Synth);
        model.scope_live = true;
        for (i, s) in model.wave_left.iter_mut().enumerate() {
            *s = ((i % 7) as i16 - 3) * 4000;
        }
        for (i, s) in model.wave_right.iter_mut().enumerate() {
            *s = ((i % 5) as i16 - 2) * 6000;
        }
        let scene = build(&model);
        let left = scene
            .strokes
            .iter()
            .find(|s| s.color == SCOPE_LEFT)
            .expect("left trace");
        let right = scene
            .strokes
            .iter()
            .find(|s| s.color == SCOPE_RIGHT)
            .expect("right trace");
        assert!(left.points.len() >= jambox_protocol::WAVE_VIZ_POINTS);
        assert!(right.points.len() >= jambox_protocol::WAVE_VIZ_POINTS);
        assert_ne!(left.points, right.points, "L and R collapsed into one path");
        let ys_differ = left
            .points
            .iter()
            .zip(right.points.iter())
            .any(|(l, r)| (l.1 - r.1).abs() > 1.0);
        assert!(ys_differ, "L and R traces occupy the same line");
    }

    #[test]
    fn synth_width_slider_paints_a_visible_fill() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Synth);
        assert!((model.synth_width - 0.6).abs() < 1e-6);
        let scene = build(&model);
        let track = model.layout.synth_slider(crate::layout::Layout::SYNTH_SLIDER_COUNT - 1);
        let fill = scene
            .color
            .iter()
            .find(|q| {
                q.color == 0x458588
                    && q.x >= track.x as f32 - 1.0
                    && q.y >= track.y as f32 - 1.0
                    && q.x + q.w <= (track.x + track.w) as f32 + 1.0
                    && q.y + q.h <= (track.y + track.h) as f32 + 1.0
            })
            .expect("WIDTH fill");
        assert!(
            fill.h >= 2.0,
            "nine-row tracks must still show WIDTH, h={}",
            fill.h
        );
        assert!(
            fill.w > track.w as f32 * 0.4,
            "default 0.6 should cover most of the bar, w={}",
            fill.w
        );
    }

    #[test]
    fn fm_live_scope_draws_left_and_right_traces() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fm);
        model.scope_live = true;
        model.wave_left[8] = 12_000;
        model.wave_right[8] = -12_000;
        let scene = build(&model);
        assert!(scene.strokes.iter().any(|s| s.color == SCOPE_LEFT));
        assert!(scene.strokes.iter().any(|s| s.color == SCOPE_RIGHT));
    }

    #[test]
    fn cpu_rasterizer_paints_stroke_at_its_thickness() {
        let mut scene = Scene {
            clear: 0x000000,
            font_style: FontStyle::Retro,
            color: Vec::new(),
            glyphs: Vec::new(),
            strokes: Vec::new(),
            order: Vec::new(),
            clip: None,
            #[cfg(test)]
            text_slots: Vec::new(),
        };
        // Horizontal run then a vertical spike: exercises the miter join.
        scene.stroke(
            &[(100.0, 200.0), (300.0, 200.0), (300.0, 50.0)],
            0x00ff00,
            4.0,
        );
        let mut frame = crate::render::Frame::new();
        crate::render::rasterize(&mut frame, &scene);
        let lit_in_col = |x: usize| {
            (0..480)
                .filter(|y| frame.pixels[y * 800 + x] == 0x00ff00)
                .count()
        };
        let lit_in_row = |y: usize| {
            (0..800)
                .filter(|x| frame.pixels[y * 800 + x] == 0x00ff00)
                .count()
        };
        assert_eq!(lit_in_col(200), 4, "horizontal run is 4px tall");
        assert_eq!(lit_in_row(120), 4, "vertical spike is 4px wide");
        assert_eq!(lit_in_col(50), 0, "nothing before the first point");
        // The outer corner of the join is filled, not notched.
        assert_eq!(frame.pixels[198 * 800 + 301], 0x00ff00);
    }

    #[test]
    fn a_later_fill_covers_earlier_text() {
        let mut scene = Scene {
            clear: 0x111111,
            font_style: FontStyle::Retro,
            color: Vec::new(),
            glyphs: Vec::new(),
            strokes: Vec::new(),
            order: Vec::new(),
            clip: None,
            #[cfg(test)]
            text_slots: Vec::new(),
        };
        scene.fill(0.0, 0.0, 80.0, 20.0, 0xff0000);
        scene.text(2, 2, "BEAT", 0xffffff);
        scene.fill(0.0, 0.0, 80.0, 20.0, 0x00ff00);
        let mut frame = crate::render::Frame::new();
        crate::render::rasterize(&mut frame, &scene);
        let leaked = frame.pixels[..20 * 800].iter().any(|px| *px == 0xffffff);
        assert!(
            !leaked,
            "text submitted before a fill must not paint over it"
        );
    }

    #[test]
    fn fm_mode_draws_recipe_chips_and_keyboard() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fm);
        let scene = build(&model);
        let patch = model.layout.fm_patch_button();
        let chips = scene
            .color
            .iter()
            .filter(|q| {
                (q.x - patch.x as f32).abs() < 2.0
                    && (q.y - patch.y as f32).abs() < 2.0
                    && q.w > 200.0
            })
            .count();
        assert!(chips >= 1, "expected the patch button");
        let whites = scene
            .color
            .iter()
            .filter(|q| q.color == 0xf2f2ea && q.h > 40.0)
            .count();
        assert!(whites >= Layout::SYNTH_WHITE_COUNT);
        let clear = model.layout.fm_clear();
        let clear_btn = scene
            .color
            .iter()
            .filter(|q| {
                q.color == 0x9d0006
                    && (q.x - clear.x as f32).abs() < 2.0
                    && (q.y - clear.y as f32).abs() < 2.0
            })
            .count();
        assert!(clear_btn >= 1, "CLEAR button missing");
    }

    #[test]
    fn undervolt_draws_low_pwr_badge() {
        let mut model = NativeModel::new();
        model.power_warn = true;
        model.throttle = crate::throttle::ThrottleState::parse("throttled=0x50005").unwrap();
        let scene = build(&model);
        let bolts = scene
            .color
            .iter()
            .filter(|q| q.color == 0xfabd2f && q.w <= 12.0 && q.h <= 6.0)
            .count();
        assert!(bolts >= 4, "expected lightning bolt quads, got {bolts}");
        let pill = scene
            .color
            .iter()
            .any(|q| q.color == 0x9d0006 && q.w > 100.0 && q.h < 28.0);
        assert!(pill, "expected LOW PWR status pill");
        assert!(
            scene
                .glyphs
                .iter()
                .any(|g| g.color == 0x1d2021 || g.color == 0xfbf1c7),
            "badge label missing"
        );
    }

    #[test]
    fn healthy_supply_has_no_power_badge() {
        let model = NativeModel::new();
        assert!(!model.throttle.power_fault());
        let scene = build(&model);
        let bolts = scene
            .color
            .iter()
            .filter(|q| q.color == 0xfabd2f && q.w <= 12.0 && q.h <= 6.0)
            .count();
        assert_eq!(bolts, 0);
    }

    #[test]
    fn power_warn_off_hides_low_pwr_badge() {
        let mut model = NativeModel::new();
        assert!(!model.power_warn);
        model.throttle = crate::throttle::ThrottleState::parse("throttled=0x50005").unwrap();
        let scene = build(&model);
        let bolts = scene
            .color
            .iter()
            .filter(|q| q.color == 0xfabd2f && q.w <= 12.0 && q.h <= 6.0)
            .count();
        assert_eq!(bolts, 0, "LOW PWR badge should stay hidden until SET→PWR");
    }

    #[test]
    fn chrome_rec_stays_armed_red_while_backbone_plays() {
        let mut model = NativeModel::new();
        model.seq.seed_playing_backbone(
            vec![crate::seq::RecEvent {
                t: 0.0,
                on: true,
                channel: 9,
                note: 36,
                velocity: 100,
            }],
            1.0,
        );
        let scene = build(&model);
        let rec = model.layout.nav_chrome_rec();
        let armed = scene.color.iter().any(|q| {
            q.color == 0x9d0006
                && (q.x - rec.x as f32).abs() < 3.0
                && (q.y - rec.y as f32).abs() < 3.0
        });
        assert!(
            armed,
            "chrome REC should stay record-ready after the backbone"
        );
        let idle_gray = scene.color.iter().any(|q| {
            q.color == 0x504945
                && (q.x - rec.x as f32).abs() < 3.0
                && (q.y - rec.y as f32).abs() < 3.0
        });
        assert!(
            !idle_gray,
            "chrome REC must not look disabled after backbone"
        );
    }

    #[test]
    fn song_viz_draws_the_midi_notes() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Songs);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("pidi-song-viz-draw-{stamp}"));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("roll.mid");
        let events = vec![
            jambox_protocol::WireClipEvent::midi(0, true, 0, 60, 110),
            jambox_protocol::WireClipEvent::midi(480, false, 0, 60, 0),
        ];
        assert!(crate::songs::write_smf_type0(&path, &events, 960, 120.0));
        model.song_files = vec![path];
        model.song_selected = 0;
        let mut out = Outbox::new();
        let play = model.layout.song_play;
        model.finger_down(1, play.x + 8, play.y + 8, &mut out);
        model.finger_up(1, &mut out);
        model.song_viz_open = true;
        let scene = build(&model);
        assert_eq!(scene.clear, 0x07080f);
        assert!(
            scene.color.len() > 20,
            "falling-notes stage should emit many quads, got {}",
            scene.color.len()
        );
        let no_hit_line = !scene
            .color
            .iter()
            .any(|q| q.color == 0x8ec07c && q.h <= 4.0 && q.w > 200.0);
        assert!(no_hit_line, "song viz should not draw a playhead line");
        let lit_key = scene.color.iter().any(|q| {
            q.color != 0xe8e0d0
                && q.color != 0x1d2021
                && q.h > 20.0
                && q.y >= crate::layout::Layout::song_viz_keyboard().y as f32
        });
        assert!(lit_key, "playing notes should light the matching keys");
        let overview = crate::layout::Layout::song_viz_overview();
        let window = scene.color.iter().any(|q| {
            q.color == 0xfbf1c7 && (q.y - overview.y as f32).abs() < 1.0 && q.h <= 3.0 && q.w > 4.0
        });
        assert!(
            window,
            "overview should frame the visible falling-notes span"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn piano_roll_still_draws_for_seq_editing() {
        let notes = crate::song_viz::pair_notes(
            &[
                jambox_protocol::WireClipEvent::midi(0, true, 0, 60, 110),
                jambox_protocol::WireClipEvent::midi(480, false, 0, 60, 0),
            ],
            960,
        );
        let mut scene = Scene {
            clear: 0x111111,
            font_style: FontStyle::Retro,
            color: Vec::new(),
            glyphs: Vec::new(),
            strokes: Vec::new(),
            order: Vec::new(),
            clip: None,
            #[cfg(test)]
            text_slots: Vec::new(),
        };
        draw_piano_roll(
            &mut scene,
            &notes,
            960,
            0,
            true,
            false,
            Layout::piano_roll_viewport(),
        );
        let playhead = scene
            .color
            .iter()
            .any(|q| q.color == 0x8ec07c && q.w <= 3.0 && q.h > 200.0);
        assert!(playhead, "horizontal roll should keep a tall playhead");
        assert!(scene.color.len() > 8);
    }

    fn glyphs_overlap(a: &GlyphQuad, b: &GlyphQuad) -> bool {
        let (ax0, ay0, ax1, ay1) = glyph_box(a);
        let (bx0, by0, bx1, by1) = glyph_box(b);
        // Ignores 1px antialias touching, same as the FM screen check.
        ax1.min(bx1) - ax0.max(bx0) > 1.5 && ay1.min(by1) - ay0.max(by0) > 1.5
    }

    fn program_index(id: &str) -> usize {
        kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == id)
            .unwrap()
    }

    #[test]
    fn kaoss_prog_picker_text_fits_and_never_overlaps() {
        let kind = kaoss_ui::KaossPicker::Program;
        for style in [FontStyle::Retro, FontStyle::Smooth] {
            for show_all in [false, true] {
                for filter in kaoss_ui::KaossProgramFilter::ALL {
                    let mut model = NativeModel::new();
                    let mut out = Outbox::new();
                    model.font_style = style;
                    model.set_mode(UiMode::Kaoss);
                    let prog = model.layout.kaoss_prog;
                    model.finger_down(1, prog.x + prog.w / 2, prog.y + prog.h / 2, &mut out);
                    model.finger_up(1, &mut out);
                    assert_eq!(model.kaoss_picker, Some(kind));
                    model.kaoss_show_all = show_all;
                    model.kaoss_prog_filter = filter;
                    model.kaoss_prog_favs[0] = program_index("sweep") as u16;
                    model.kaoss_prog_favs[1] = program_index("pan") as u16;
                    model.kaoss_prog_favs[2] = kaoss_ui::KAOSS_FAV_EMPTY;
                    let layout = model.layout;
                    let n = kaoss_ui::picker_count(kind, show_all, filter);
                    let grid = layout.kaoss_picker_grid(kind, n, show_all);
                    let mut seen = vec![false; n];
                    let mut scroll = 0;
                    loop {
                        model.kaoss_picker_scroll = scroll;
                        let scene = build(&model);
                        let tag = format!("{style:?} all={show_all} {filter:?} scroll={scroll}");

                        let mut rects = Vec::new();
                        for (index, shown) in seen.iter_mut().enumerate() {
                            let cell = grid.cell_rect(index, scroll);
                            let view = grid.viewport;
                            if cell.y < view.y || cell.y + cell.h > view.y + view.h {
                                continue;
                            }
                            *shown = true;
                            let prog = kaoss_ui::program_at(show_all, filter, index);
                            assert!(
                                scene.measure_text(prog.label, 2).0 <= cell.w - 4,
                                "{tag}: tile {} is clipped",
                                prog.label
                            );
                            rects.push((cell, format!("{} tile", prog.display_label())));
                        }
                        for slot in 0..kaoss_ui::KAOSS_FAV_SLOTS {
                            let cell = layout.kaoss_fav_cell(slot);
                            let fav = model.kaoss_prog_favs[slot];
                            if fav != kaoss_ui::KAOSS_FAV_EMPTY {
                                let name = kaoss_ui::program(fav as usize).display_label();
                                assert!(
                                    scene.measure_text(&name, 1).0 <= cell.w - 4,
                                    "{tag}: fav {name} is clipped"
                                );
                            }
                            rects.push((cell, format!("fav F{}", slot + 1)));
                        }
                        for (i, _) in kaoss_ui::KaossProgramFilter::ALL.iter().enumerate() {
                            rects.push((layout.kaoss_prog_filter_chip(i), format!("chip {i}")));
                        }
                        rects.push((layout.kaoss_prog, "PROG".into()));

                        let mut owned_all: Vec<&GlyphQuad> = Vec::new();
                        for (rect, what) in &rects {
                            let owned: Vec<&GlyphQuad> = scene
                                .glyphs
                                .iter()
                                .filter(|g| center_in(g, *rect))
                                .collect();
                            assert!(!owned.is_empty(), "{tag}: {what} has no text");
                            for g in &owned {
                                assert!(
                                    inside(g, *rect),
                                    "{tag}: {what} text spills out of {rect:?}: {:?}",
                                    glyph_box(g)
                                );
                            }
                            owned_all.extend(owned);
                        }
                        for (i, a) in owned_all.iter().enumerate() {
                            for b in &owned_all[i + 1..] {
                                assert!(
                                    !glyphs_overlap(a, b),
                                    "{tag}: glyphs overlap at {:?} / {:?}",
                                    glyph_box(a),
                                    glyph_box(b)
                                );
                            }
                        }

                        if scroll >= grid.max_scroll() {
                            break;
                        }
                        scroll = (scroll + grid.cell_h).min(grid.max_scroll());
                    }
                    assert!(
                        seen.iter().all(|&s| s),
                        "{style:?} all={show_all} {filter:?}: a tile was never fully on screen"
                    );
                }
            }
        }
    }

    #[test]
    fn kaoss_prog_button_name_sits_below_its_family_tag() {
        for style in [FontStyle::Retro, FontStyle::Smooth] {
            for (index, prog) in kaoss_ui::KAOSS_PROGRAMS.iter().enumerate() {
                let mut model = NativeModel::new();
                model.font_style = style;
                model.set_mode(UiMode::Kaoss);
                model.kaoss_program = index;
                let button = model.layout.kaoss_prog;
                let scene = build(&model);
                let what = format!("{style:?} {}", prog.display_label());

                assert!(
                    scene.measure_text(prog.label, 2).0 <= button.w - 4,
                    "{what}: name is shrunk or clipped on PROG"
                );
                let tag_h = scene
                    .measure_text(prog.family_tag(), scene.font_style.default_text_scale())
                    .1;
                let split = (button.y + 2 + tag_h) as f32;
                let owned: Vec<&GlyphQuad> = scene
                    .glyphs
                    .iter()
                    .filter(|g| center_in(g, button))
                    .collect();
                let (tag, name): (Vec<&GlyphQuad>, Vec<&GlyphQuad>) =
                    owned.iter().partition(|g| g.y + g.h * 0.5 < split);
                assert!(!tag.is_empty(), "{what}: PROG lost its family tag");
                assert!(!name.is_empty(), "{what}: PROG lost its name");
                for g in &owned {
                    assert!(inside(g, button), "{what}: text spills out of PROG");
                }
                let tag_bottom = tag.iter().map(|g| g.y + g.h).fold(f32::MIN, f32::max);
                let name_top = name.iter().map(|g| g.y).fold(f32::MAX, f32::min);
                assert!(
                    tag_bottom <= name_top,
                    "{what}: tag (bottom {tag_bottom}) touches the name (top {name_top})"
                );
            }
        }
    }

    const STRESS: &str = "WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW";

    fn overlap_area(a: &GlyphQuad, b: &GlyphQuad) -> (f32, f32) {
        let (ax0, ay0, ax1, ay1) = glyph_box(a);
        let (bx0, by0, bx1, by1) = glyph_box(b);
        (
            ax1.min(bx1) - ax0.max(bx0),
            ay1.min(by1) - ay0.max(by0),
        )
    }

    fn audit_text_slots(scene: &Scene, tag: &str) {
        for slot in &scene.text_slots {
            for g in scene.glyphs[slot.glyph_start..slot.glyph_end].iter() {
                assert!(
                    inside(g, slot.rect),
                    "{tag}: glyph {:?} spills out of text slot {:?}",
                    glyph_box(g),
                    slot.rect
                );
            }
        }
        for (i, a) in scene.text_slots.iter().enumerate() {
            for b in &scene.text_slots[i + 1..] {
                if a.rect.intersects(b.rect) {
                    continue;
                }
                for ga in scene.glyphs[a.glyph_start..a.glyph_end].iter() {
                    for gb in scene.glyphs[b.glyph_start..b.glyph_end].iter() {
                        let (ow, oh) = overlap_area(ga, gb);
                        assert!(
                            !(ow > 1.5 && oh > 1.5),
                            "{tag}: disjoint cells {:?} / {:?} overlap at {:?} / {:?}",
                            a.rect,
                            b.rect,
                            glyph_box(ga),
                            glyph_box(gb)
                        );
                    }
                }
            }
        }
    }

    fn audit_content_glyphs(scene: &Scene, tag: &str, strict_overlap: bool) {
        let body: Vec<&GlyphQuad> = scene
            .glyphs
            .iter()
            .filter(|g| g.y >= HUD_H as f32)
            .collect();
        for g in &body {
            assert!(
                g.x >= 0.0
                    && g.x + g.w <= SCREEN_W as f32
                    && g.y >= 0.0
                    && g.y + g.h <= SCREEN_H as f32,
                "{tag}: glyph off screen {:?}",
                glyph_box(g)
            );
        }
        if strict_overlap {
            for (i, a) in body.iter().enumerate() {
                for b in &body[i + 1..] {
                    let (ow, oh) = overlap_area(a, b);
                    assert!(
                        !(ow > 1.5 && oh > 1.5),
                        "{tag}: glyphs overlap at {:?} / {:?}",
                        glyph_box(a),
                        glyph_box(b)
                    );
                }
            }
        }
    }

    fn stress_base(style: FontStyle) -> NativeModel {
        let mut m = NativeModel::new();
        m.font_style = style;
        m.status_line = format!("{STRESS} BPM 999 GATE 100%");
        m
    }

    fn with_entries(m: &mut NativeModel) {
        m.library.entries = (0..40)
            .map(|i| {
                let path: std::path::PathBuf = format!("/music/{i}.mp3").into();
                let mut meta = pidi_tracks::TrackMeta::from_path(&path);
                meta.title = Some(format!("{i} {STRESS}"));
                meta.artist = Some(STRESS.into());
                pidi_tracks::BrowseEntry {
                    kind: pidi_tracks::BrowseKind::Track,
                    path,
                    name: format!("{i} {STRESS}.mp3"),
                    meta: Some(meta),
                }
            })
            .collect();
    }

    fn audit_screen(tag: &str, model: &NativeModel) {
        let scene = build(model);
        let strict = model.font_style.resolved() == FontStyle::Retro;
        audit_text_slots(&scene, tag);
        audit_content_glyphs(&scene, tag, strict);
    }

    #[test]
    fn every_screen_and_overlay_passes_text_audit_under_stress() {
        use crate::kaoss_ui::KaossPicker;
        use crate::model::SettingsPicker;
        use jambox_protocol::{DjDeckInfo, DjDeckStatusReply, DjInfoReply};

        for style in [FontStyle::Retro, FontStyle::Smooth] {
            for &mode in UiMode::ALL.iter() {
                let mut m = stress_base(style);
                m.set_mode(mode);
                match mode {
                    UiMode::Library => {
                        with_entries(&mut m);
                        m.library.selected = 35;
                    }
                    UiMode::Dj => {
                        with_entries(&mut m);
                        m.dj.set_info(DjInfoReply {
                            gen: 1,
                            decks: (0..2)
                                .map(|d| DjDeckInfo {
                                    path: format!("/music/{d}.mp3"),
                                    title: STRESS.into(),
                                    bpm: 174.0,
                                    duration_sec: 899.0,
                                    overview: (0..480).map(|i| (i * 7 % 256) as u8).collect(),
                                    loading: false,
                                    error: String::new(),
                                })
                                .collect(),
                        });
                        for d in 0..2 {
                            m.status.dj.decks[d] = DjDeckStatusReply {
                                loaded: true,
                                playing: true,
                                position_sec: 898.0,
                                duration_sec: 899.0,
                                cue_sec: 0.0,
                                bpm: 187.9,
                                track_bpm: 174.0,
                                beat: 3.5,
                                tempo_pct: 8.0,
                                level: 1.0,
                                filter: 0.5,
                                tempo: 0.5,
                                synced: true,
                                loop_active: true,
                                loop_capturing: false,
                                loop_captured: true,
                                loop_beats: 13.37,
                                loop_exp: 2,
                                loop_start_sec: 890.0,
                                loop_end_sec: 890.1,
                            };
                        }
                    }
                    UiMode::Songs => {
                        m.song_files = (0..30)
                            .map(|i| format!("/songs/{i:02} {STRESS}.mid").into())
                            .collect();
                        m.song_selected = 29;
                    }
                    UiMode::Fm => {
                        m.fm_patch_name = STRESS.into();
                    }
                    UiMode::Home => {
                        m.home_edit = true;
                    }
                    UiMode::Eng => {
                        m.eng_engine = jambox_core::ClipperEngineId::Lofi as usize;
                    }
                    _ => {}
                }
                audit_screen(&format!("{style:?} {mode:?}"), &m);
            }

            let overlays: Vec<(&str, Box<dyn Fn(FontStyle) -> NativeModel>)> = vec![
                ("power_menu", Box::new(|s| {
                    let mut m = stress_base(s);
                    m.power_menu_open = true;
                    m
                })),
                ("settings_picker_map_out", Box::new(|s| {
                    let mut m = stress_base(s);
                    m.set_mode(UiMode::Settings);
                    m.settings_picker = Some(SettingsPicker::MapOut);
                    m
                })),
                ("wifi_panel", Box::new(|s| {
                    let mut m = stress_base(s);
                    m.wifi_panel_open = true;
                    m
                })),
                ("midi_panel", Box::new(|s| {
                    let mut m = stress_base(s);
                    m.midi_panel_open = true;
                    m
                })),
                ("fx_settings", Box::new(|s| {
                    let mut m = stress_base(s);
                    m.set_mode(UiMode::Fx);
                    m.fx_settings_open = true;
                    m
                })),
                ("fm_patches", Box::new(|s| {
                    let mut m = stress_base(s);
                    m.set_mode(UiMode::Fm);
                    m.fm_patches_open = true;
                    m
                })),
                ("kaoss_prog_picker", Box::new(|s| {
                    let mut m = stress_base(s);
                    m.set_mode(UiMode::Kaoss);
                    m.kaoss_picker = Some(KaossPicker::Program);
                    m
                })),
                ("dj_load_picker", Box::new(|s| {
                    let mut m = stress_base(s);
                    m.set_mode(UiMode::Dj);
                    with_entries(&mut m);
                    m.open_dj_picker_for_test(0);
                    m
                })),
                ("song_viz", Box::new(|s| {
                    let mut m = stress_base(s);
                    m.set_mode(UiMode::Songs);
                    m.song_viz_open = true;
                    m
                })),
            ];

            for (name, build) in overlays {
                let m = build(style);
                audit_screen(&format!("{style:?} {name}"), &m);
            }
        }
    }

    #[test]
    fn engines_page_text_uses_bounded_cells() {
        for style in [FontStyle::Retro, FontStyle::Smooth] {
            let mut model = NativeModel::new();
            model.font_style = style;
            model.set_mode(UiMode::Eng);
            model.eng_engine = jambox_core::ClipperEngineId::Lofi as usize;
            model.status_line = "LOFI #3 — chip sounds".into();
            let scene = build(&model);
            audit_text_slots(&scene, "ENG");
            assert!(
                !scene.text_slots.is_empty(),
                "ENG should record text_cell slots"
            );
        }
    }
}
