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
#[cfg(test)]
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
    #[cfg(test)]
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

pub fn build(model: &NativeModel) -> Scene {
    let mut scene = Scene {
        clear: 0x111111,
        font_style: model.font_style.resolved(),
        color: Vec::with_capacity(if model.song_viz_open { 900 } else { 200 }),
        glyphs: Vec::with_capacity(240),
        strokes: Vec::new(),
        order: Vec::with_capacity(if model.song_viz_open { 1100 } else { 440 }),
        clip: None,
        #[cfg(test)]
        text_slots: Vec::new(),
    };
    if model.song_viz_open && !model.screensaver_active() && !model.power_menu_open {
        draw_song_viz(&mut scene, model);
        draw_power_warn(&mut scene, model);
        return scene;
    }
    if model.mode == UiMode::Wave
        && model.wave_fullscreen
        && !model.wave_setup
        && !model.screensaver_active()
        && !model.power_menu_open
        && !model.update_panel_open
    {
        draw_wave(&mut scene, model);
        draw_power_warn(&mut scene, model);
        return scene;
    }
    draw_chrome(&mut scene, model);
    if model.screensaver_active() {
        draw_screensaver(&mut scene, model);
    } else if model.power_menu_open {
        draw_power_menu(&mut scene, model);
    } else if model.update_panel_open {
        draw_update_panel(&mut scene, model);
    } else if let Some(kind) = model.settings_picker {
        draw_settings_picker(&mut scene, model, kind);
    } else if model.midi_panel_open {
        draw_midi_panel(&mut scene, model);
    } else if model.wifi_kb_open {
        draw_wifi_keyboard(&mut scene, model);
    } else if model.wifi_panel_open {
        draw_wifi_panel(&mut scene, model);
    } else {
        match model.mode {
            UiMode::Kaoss => draw_kaoss(&mut scene, model),
            UiMode::Pads => draw_pads(&mut scene, model),
            UiMode::Home => draw_home(&mut scene, model),
            UiMode::Synth => draw_synth(&mut scene, model),
            UiMode::Fm => draw_fm(&mut scene, model),
            UiMode::Br => draw_br(&mut scene, model),
            UiMode::Eng => draw_eng(&mut scene, model),
            UiMode::Space => draw_space(&mut scene, model),
            UiMode::Drums => draw_drums(&mut scene, model),
            UiMode::Seq => draw_seq(&mut scene, model),
            UiMode::SeqGrid => draw_seq_backbone_grid_page(&mut scene, model),
            UiMode::Presets => draw_presets(&mut scene, model),
            UiMode::Songs => draw_songs(&mut scene, model),
            UiMode::Library => draw_library(&mut scene, model),
            UiMode::Dj => draw_dj(&mut scene, model),
            UiMode::Map => draw_map(&mut scene, model),
            UiMode::Ports => draw_ports(&mut scene, model),
            UiMode::Settings => draw_settings(&mut scene, model),
            UiMode::Fx if model.fx_settings_open => draw_fx_settings(&mut scene, model),
            UiMode::Fx => draw_fx(&mut scene, model),
            UiMode::Effects if model.effects_edit.is_some() => {
                draw_effects_edit(&mut scene, model)
            }
            UiMode::Effects => draw_effects(&mut scene, model),
            UiMode::Mix => draw_mix(&mut scene, model),
            UiMode::Env => draw_env(&mut scene, model),
            UiMode::Log => draw_log(&mut scene, model),
            UiMode::Wave => draw_wave(&mut scene, model),
            UiMode::Chords => draw_chords(&mut scene, model),
            UiMode::Arp => draw_arp(&mut scene, model),
        }
        apply_content_shift(&mut scene, model.ui_shift, crate::layout::HUD_H);
    }
    draw_power_warn(&mut scene, model);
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

fn draw_power_menu(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    scene.fill_rect(layout.content, 0x111111);
    scene.text_scaled(
        layout.content.x + 12,
        layout.content.y + 12,
        "POWER",
        0xfbf1c7,
        3,
    );
    let blank_label = screensaver::timeout_label_dynamic(model.screensaver.timeout_sec);
    scene.button(layout.power_blank_cycle, 0x3c3836);
    scene.text_centered(layout.power_blank_cycle, &blank_label, 0xffffff, 2);
    scene.text(
        layout.content.x + 12,
        layout.content.y + 36,
        "Unplug only after shut down.",
        0xa89984,
    );
    scene.button(layout.power_shutdown, 0x9d0006);
    scene.text_centered(layout.power_shutdown, "SHUT DOWN", 0xfbf1c7, 3);
    scene.button(layout.power_reboot, 0xd79921);
    scene.text_centered(layout.power_reboot, "REBOOT", 0x1d2021, 3);
    scene.button(layout.power_screen_off, 0x1d2021);
    scene.text_centered(layout.power_screen_off, "SCREEN OFF", 0xfbf1c7, 2);
}

fn draw_midi_panel(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    scene.fill_rect(layout.content, 0x111111);
    scene.text_scaled(
        layout.content.x + 12,
        layout.content.y + 12,
        "MIDI",
        0xfbf1c7,
        3,
    );
    scene.button(layout.midi_close(), 0x504945);
    scene.text_centered(layout.midi_close(), "CLOSE", 0xffffff, 2);
    scene.text(
        layout.content.x + 16,
        layout.content.y + 48,
        "Tap a control, then a destination. RANGE sets the travel.",
        0xa89984,
    );
    for (i, source) in midi_core::MidiSource::ALL.iter().enumerate() {
        let row = layout.midi_source_row(i);
        let dest = model.midi_dest_for(i);
        let selected = model.midi_assign_pick == i;
        scene.button(row, if selected { 0x458588 } else { 0x3c3836 });
        scene.text(row.x + 12, row.y + 16, source.label(), 0xfbf1c7);
        let range_cell = layout.midi_range_cell(i);
        if range_cell.w > 0 {
            let range = model.midi_range_for(i);
            let bipolar = range == midi_core::StickRange::Bipolar;
            scene.button(range_cell, if bipolar { 0x076678 } else { 0x79740e });
            scene.text_centered(range_cell, range.label(), 0xffffff, 2);
        }
        scene.text_centered(
            Rect {
                x: row.x + row.w - 200,
                y: row.y,
                w: 188,
                h: row.h,
            },
            dest.label(),
            if selected { 0xfabd2f } else { 0xebdbb2 },
            2,
        );
    }
    for (i, dest) in midi_core::MidiDest::ALL.iter().enumerate() {
        let cell = layout.midi_dest_cell(i);
        let current = model.midi_dest_for(model.midi_assign_pick);
        scene.button(cell, if *dest == current { 0x689d6a } else { 0x3c3836 });
        scene.text_centered(cell, dest.label(), 0xffffff, 2);
    }
}

fn draw_update_panel(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    scene.fill_rect(layout.content, 0x111111);
    scene.text_scaled(
        layout.content.x + 12,
        layout.content.y + 12,
        "UPDATE",
        0xfbf1c7,
        3,
    );
    scene.button(layout.update_close, 0x504945);
    scene.text_centered(layout.update_close, "CLOSE", 0xffffff, 2);

    // Status body — wrap by drawing lines.
    let mut y = layout.content.y + 72;
    let status_bottom = layout.update_check.y - 6;
    for line in model.update_status.lines().take(12) {
        if y + 16 > status_bottom {
            break;
        }
        let color = if line.contains("available")
            || line.contains("UPDATE available")
            || line.contains("Reloading")
        {
            0xb8bb26
        } else if line.contains("stale") || line.contains("INSTALL failed") {
            0xfb4934
        } else if line.starts_with("Running:") {
            0xfabd2f
        } else {
            0xebdbb2
        };
        scene.text(layout.content.x + 16, y, line, color);
        y += 22;
    }

    let check_label = if model.update_confirming {
        "CANCEL"
    } else if model.update_busy {
        "…"
    } else {
        "CHECK"
    };
    let check_bg = if model.update_confirming {
        0x504945
    } else if model.update_busy {
        0x3c3836
    } else {
        0x458588
    };
    scene.button(layout.update_check, check_bg);
    scene.text_centered(layout.update_check, check_label, 0xffffff, 2);

    let (apply_label, apply_bg) = if model.update_busy {
        ("…", 0x3c3836)
    } else if model.update_confirming {
        ("INSTALL NOW", 0x9d0006)
    } else if model.update_available {
        ("UPDATE", 0x689d6a)
    } else {
        ("UPDATE", 0x3c3836)
    };
    scene.button(layout.update_apply, apply_bg);
    scene.text_centered(layout.update_apply, apply_label, 0xffffff, 2);
}

fn draw_wifi_panel(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    scene.fill_rect(layout.content, 0x111111);
    scene.text_scaled(
        layout.content.x + 12,
        layout.content.y + 12,
        "WIFI",
        0xfbf1c7,
        3,
    );
    scene.button(layout.wifi_close(), 0x504945);
    scene.text_centered(layout.wifi_close(), "CLOSE", 0xffffff, 2);

    scene.text(
        layout.content.x + 16,
        layout.wifi_status_y(),
        &model.wifi_status,
        0xfabd2f,
    );

    for i in 0..crate::wifi::LIST_VISIBLE {
        let cell = layout.wifi_row(i);
        let idx = model.wifi_scroll + i;
        match model.wifi_networks.get(idx) {
            Some(net) => {
                let bg = if net.in_use { 0x458588 } else { 0x3c3836 };
                scene.button(cell, bg);
                let label = net.label();
                let short = if label.len() > 36 {
                    format!("{}…", &label[..35])
                } else {
                    label
                };
                scene.text(cell.x + 10, cell.y + 16, &short, 0xfbf1c7);
            }
            None => {
                scene.button(cell, 0x1d2021);
            }
        }
    }

    scene.button(layout.wifi_scroll_up(), 0x504945);
    scene.text_centered(layout.wifi_scroll_up(), "^", 0xffffff, 2);
    scene.button(layout.wifi_scroll_down(), 0x504945);
    scene.text_centered(layout.wifi_scroll_down(), "v", 0xffffff, 2);

    let scan_bg = if model.wifi_busy { 0x3c3836 } else { 0x458588 };
    let rejoin_bg = if model.wifi_busy { 0x3c3836 } else { 0xd79921 };
    scene.button(layout.wifi_scan_btn(), scan_bg);
    scene.text_centered(
        layout.wifi_scan_btn(),
        if model.wifi_busy { "…" } else { "SCAN" },
        0xffffff,
        2,
    );
    scene.button(layout.wifi_rejoin_btn(), rejoin_bg);
    scene.text_centered(
        layout.wifi_rejoin_btn(),
        if model.wifi_busy { "…" } else { "REJOIN" },
        0xffffff,
        2,
    );
}

fn draw_wifi_keyboard(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    scene.fill_rect(layout.content, 0x111111);
    scene.text_scaled(
        layout.content.x + 12,
        layout.content.y + 10,
        "PASSWORD",
        0xfbf1c7,
        2,
    );
    let sub = if model.wifi_kb_ssid.len() > 28 {
        format!("{}…", &model.wifi_kb_ssid[..27])
    } else {
        model.wifi_kb_ssid.clone()
    };
    scene.text(
        layout.content.x + 200,
        layout.content.y + 14,
        &sub,
        0xa89984,
    );
    scene.button(layout.wifi_kb_cancel(), 0x9d0006);
    scene.text_centered(layout.wifi_kb_cancel(), "CANCEL", 0xffffff, 1);

    let entry = layout.wifi_kb_entry();
    scene.fill_rect(entry, 0x1d2021);
    let shown = if model.wifi_kb_show {
        model.wifi_kb_text.clone()
    } else {
        "*".repeat(model.wifi_kb_text.chars().count())
    };
    let shown = if shown.len() > 40 {
        format!("…{}", &shown[shown.len().saturating_sub(39)..])
    } else {
        shown
    };
    scene.text(entry.x + 8, entry.y + 12, &shown, 0xfbf1c7);
    scene.button(layout.wifi_kb_show(), 0x504945);
    scene.text_centered(
        layout.wifi_kb_show(),
        if model.wifi_kb_show { "HIDE" } else { "SHOW" },
        0xffffff,
        1,
    );

    let rows = if model.wifi_kb_sym {
        crate::wifi::keyboard_sym_rows()
    } else {
        crate::wifi::keyboard_abc_rows(model.wifi_kb_shift)
    };
    for (ri, row) in rows.iter().enumerate() {
        let mut col = 0i32;
        for (label, action, span) in row {
            if *action == "pad" {
                col += i32::from(*span);
                continue;
            }
            let cell = layout.wifi_kb_key(ri, col, *span);
            let bg = match *action {
                "ok" => 0x689d6a,
                "shift" if model.wifi_kb_shift => 0xd79921,
                "sym" | "abc" | "shift" | "back" => 0x504945,
                _ => 0x3c3836,
            };
            scene.button(cell, bg);
            scene.text_centered(cell, label, 0xffffff, 1);
            col += i32::from(*span);
        }
    }
}

fn draw_screensaver(scene: &mut Scene, model: &NativeModel) {
    scene.fill(0.0, 0.0, SCREEN_W as f32, SCREEN_H as f32, 0x000000);
    let hint = "TAP TO WAKE";
    let gw = (crate::font::GLYPH_W * 3) as f32;
    let gh = (crate::font::GLYPH_H * 3) as f32;
    let span_x = (SCREEN_W as f32 - gw * hint.len() as f32 - 32.0).max(0.0);
    let span_y = (SCREEN_H as f32 - gh - 32.0).max(0.0);
    let t = model.screensaver_orbit();
    let x = 16.0 + ((t * 2.0 * std::f32::consts::PI / 47.0).sin() * 0.5 + 0.5) * span_x;
    let y = 16.0 + ((t * 2.0 * std::f32::consts::PI / 31.0 + 1.2).sin() * 0.5 + 0.5) * span_y;
    scene.text_scaled(x as i32, y as i32, hint, 0x665c54, 3);
}

fn draw_chrome(scene: &mut Scene, model: &NativeModel) {
    use crate::layout::JAM_MODES;

    let layout = model.layout;
    // Tk top bar: warm charcoal, cyan brand, ← BACK / HOME / POWER, jam tabs.
    scene.fill_rect(layout.nav, 0x1d2021);
    scene.text_scaled(10, 16, crate::font::BRAND, 0x00d4ff, 3);

    let back = layout.nav_back();
    scene.button(
        back,
        if model.can_nav_back() {
            0x3c3836
        } else {
            0x1d2021
        },
    );
    scene.text_centered(back, "<", 0xfbf1c7, 2);

    let home = layout.nav_home();
    scene.button(
        home,
        if model.mode == UiMode::Home {
            0x458588
        } else {
            0x3c3836
        },
    );
    scene.text_centered(home, "HOME", 0xfbf1c7, 2);

    let power = layout.nav_power();
    scene.button(
        power,
        if model.power_menu_open {
            0xb16286
        } else {
            0x9d0006
        },
    );
    scene.text_centered(power, "POWER", 0xfbf1c7, 2);

    let rec = layout.nav_chrome_rec();
    let (rec_label, rec_bg) = model.seq.chrome_rec_label();
    scene.button(rec, rec_bg);
    scene.text_centered(rec, rec_label, 0xffffff, 2);

        for (i, mode) in JAM_MODES.iter().enumerate() {
        let cell = layout.nav_jam(i);
        // SeqGrid is a SEQ sub-page — keep the SEQ jam tab lit.
        let active = *mode == model.mode
            || (*mode == UiMode::Seq && model.mode == UiMode::SeqGrid);
        let recording_seq = *mode == UiMode::Seq && model.seq.is_recording();
        scene.button(
            cell,
            if active {
                0x458588
            } else if recording_seq {
                0x9d0006
            } else {
                0x3c3836
            },
        );
        scene.text_centered(cell, mode.label(), 0xfbf1c7, 2);
    }

    scene.fill_rect(layout.status_bar, 0x161616);
    draw_live_scope(scene, layout.status_bar, model, 0x3a4a28);
    let status = chrome_status(model);
    if !status.is_empty() {
        scene.text_centered(layout.status_bar, &status, 0xfe8019, 2);
    }
}

fn draw_power_warn(scene: &mut Scene, model: &NativeModel) {
    if !model.power_warn {
        return;
    }
    let Some(label) = model.throttle.badge_label() else {
        return;
    };
    let active = model.throttle.power_fault_now();
    let flash_on = !active || (model.frame / 20) % 2 == 0;
    let bolt = if active && flash_on {
        0xfabd2f
    } else if active {
        0xfb4934
    } else {
        0xd79921
    };
    let pill_bg = if active { 0x9d0006 } else { 0x3c3836 };
    let fg = if active && flash_on {
        0x1d2021
    } else {
        0xfbf1c7
    };

    // Overlay only — never grows HUD or shifts mode layout.
    let bar = model.layout.status_bar;
    let pill = crate::layout::Rect {
        x: bar.x + 4,
        y: bar.y + 3,
        w: 118,
        h: (bar.h - 6).max(12),
    };
    scene.fill_rect(pill, pill_bg);
    draw_lightning_bolt(scene, (pill.x + 4) as f32, (pill.y + 3) as f32, bolt);
    scene.text(pill.x + 20, pill.y + 2, label, fg);
}

fn draw_lightning_bolt(scene: &mut Scene, x: f32, y: f32, color: u32) {
    scene.fill(x + 5.0, y, 4.0, 2.0, color);
    scene.fill(x + 3.0, y + 2.0, 5.0, 2.0, color);
    scene.fill(x + 1.0, y + 4.0, 6.0, 2.0, color);
    scene.fill(x + 4.0, y + 6.0, 5.0, 2.0, color);
    scene.fill(x + 2.0, y + 8.0, 4.0, 3.0, color);
}

fn chrome_status(model: &NativeModel) -> String {
    // Short live readout for the status strip — long hints use status_line in content.
    match model.mode {
        UiMode::Kaoss => {
            if model.kaoss_bpm_open {
                if !model.status_line.is_empty() {
                    return model.status_line.chars().take(18).collect();
                }
                return "TEMPO".into();
            }
            if model.kaoss_prog_name_open {
                return "NAME".into();
            }
            if model.kaoss_prog_editor_open {
                return "PROGRAM".into();
            }
            if model.kaoss_settings_open {
                return "SETTINGS".into();
            }
            if model.kaoss_color_picker_open {
                return "PAD COLOR".into();
            }
            format!(
                "{:.0} BPM {}",
                model.bpm,
                kaoss_ui::gate(model.kaoss_gate).label
            )
        }
        UiMode::Seq | UiMode::SeqGrid => format!("{:.0} BPM", model.bpm),
        UiMode::Arp => {
            return if model.status.arp_latched {
                format!(
                    "LATCHED {}",
                    kaoss_ui::midi_note_label(model.status.arp_root)
                )
            } else {
                format!("{:.0} BPM {}", model.bpm, model.arp.order.label())
            };
        }
        UiMode::Chords => {
            let name = model
                .chords_current
                .map(|c| c.name())
                .unwrap_or_else(|| "CHORDS".into());
            if model.seq.is_recording() {
                format!("REC {name}")
            } else if model.pads_recording.is_some() {
                format!("PAD {name}")
            } else {
                name
            }
        }
        UiMode::Presets => format!("SLOT {}", model.preset_selected + 1),
        UiMode::Fm if model.fm_name_open => "NAME".into(),
        UiMode::Fm if model.fm_patches_open => "PATCHES".into(),
        UiMode::Fm => format!(
            "{} · {}",
            model.fm_patch_name,
            jambox_core::OP_NAMES[model.fm_selected]
        ),
        UiMode::Synth if model.synth_vib_open => "VIB".into(),
        UiMode::Drums if model.kit_edit_open => "WAVE".into(),
        UiMode::Drums if model.kit_repeat_open => "REPEAT".into(),
        UiMode::Fx => {
            if model.status_line.is_empty() {
                "FX".into()
            } else {
                model.status_line.chars().take(24).collect()
            }
        }
        UiMode::Effects => {
            if let Some(effect) = model.effects_edit {
                let name = NativeModel::FX_INSERT_LABELS
                    .get(effect)
                    .copied()
                    .unwrap_or("FX");
                format!("{name} EDIT")
            } else if model.status_line.is_empty() {
                "EFFECTS".into()
            } else {
                model.status_line.chars().take(24).collect()
            }
        }
        UiMode::Mix => {
            if model.status_line.is_empty() {
                "MIX".into()
            } else {
                model.status_line.chars().take(24).collect()
            }
        }
        UiMode::Settings => {
            if model.probe && model.status_line.is_empty() {
                "PROBE ON".into()
            } else if model.status_line.is_empty() {
                "SETTINGS".into()
            } else {
                model.status_line.chars().take(24).collect()
            }
        }
        UiMode::Map => {
            if let Some(ch) = model.map_out_edit {
                format!("CH {} →", ch + 1)
            } else {
                "MAP".into()
            }
        }
        UiMode::Wave => {
            if model.wave_setup {
                format!("SPLIT {:.0} HZ", model.wave_sub_hz)
            } else {
                "WAVE".into()
            }
        }
        UiMode::Ports => {
            if model.status_line.is_empty() {
                "PORTS".into()
            } else {
                model.status_line.chars().take(24).collect()
            }
        }
        _ => {
            if !model.status_line.is_empty() && model.status_line.chars().count() <= 18 {
                model.status_line.clone()
            } else {
                String::new()
            }
        }
    }
}

fn draw_kaoss(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;

    if model.kaoss_color_picker_open {
        draw_kaoss_color_picker(scene, model);
        return;
    }

    if model.kaoss_bpm_open {
        if model.kaoss_bpm_numpad {
            draw_kaoss_bpm_numpad(scene, model);
        } else {
            draw_kaoss_bpm_sheet(scene, model);
        }
        return;
    }

    if model.kaoss_prog_name_open {
        draw_kaoss_prog_name(scene, model);
        return;
    }

    if model.kaoss_prog_editor_open {
        if model.kaoss_axis_picker_open {
            draw_kaoss_axis_picker(scene, model);
        } else {
            draw_kaoss_prog_editor(scene, model);
        }
        return;
    }

    if model.kaoss_settings_open {
        draw_kaoss_settings(scene, model);
        return;
    }

    if let Some(kind) = model.kaoss_picker {
        scene.fill_rect(layout.kaoss, 0x08040a);
        let filter = model.kaoss_prog_filter;
        let n = model.kaoss_picker_count(kind);
        let grid = layout.kaoss_picker_grid(kind, n, model.kaoss_show_all);
        let selected = match kind {
            kaoss_ui::KaossPicker::Program => kaoss_ui::program_picker_index_with_users(
                model.kaoss_show_all,
                filter,
                &model.user_kaoss_programs,
                model.active_kaoss_ref(),
            )
            .unwrap_or(usize::MAX),
            kaoss_ui::KaossPicker::Scale => {
                kaoss_ui::scale_picker_index(model.kaoss_show_all, model.kaoss_scale_index)
            }
            kaoss_ui::KaossPicker::Key => model.kaoss_key as usize,
            kaoss_ui::KaossPicker::Octave => usize::MAX, // dual-select below
            kaoss_ui::KaossPicker::Gate => model.kaoss_gate,
        };
        if matches!(kind, kaoss_ui::KaossPicker::Program) {
            for (i, chip) in kaoss_ui::KaossProgramFilter::ALL.iter().enumerate() {
                let cell = layout.kaoss_prog_filter_chip(i);
                let on = *chip == filter;
                let fill = if on {
                    chip.selected_color()
                } else {
                    0x3c3836
                };
                scene.button(cell, fill);
                scene.text_centered(cell, chip.label(), 0xffffff, 1);
            }
            let new_btn = layout.kaoss_prog_new_btn();
            scene.button(new_btn, 0x689d6a);
            scene.text_centered(new_btn, "NEW", 0x1d2021, 2);
            let edit_btn = layout.kaoss_prog_edit_btn();
            let can_edit = model.active_user_kaoss().is_some();
            scene.button(edit_btn, if can_edit { 0xd79921 } else { 0x3c3836 });
            scene.text_centered(
                edit_btn,
                "EDIT",
                if can_edit { 0x1d2021 } else { 0x7c6f64 },
                2,
            );
            scene.text(
                edit_btn.x + edit_btn.w + 12,
                edit_btn.y + 12,
                "NOTE plays · FX sculpts · MIDI = USB CC",
                0xa89984,
            );
        } else {
            scene.text(
                layout.kaoss.x + 8,
                layout.kaoss.y + 4,
                if matches!(kind, kaoss_ui::KaossPicker::Octave) {
                    "start C + width · tap outside to close"
                } else {
                    "drag to scroll"
                },
                0xa89984,
            );
        }
        let oct_start = kaoss_ui::root_octave_index(model.kaoss_root_midi);
        let oct_wide =
            kaoss_ui::ROOT_OCTAVE_MIDI.len() + (model.kaoss_octaves as usize).saturating_sub(1);
        let midi_dim = !model.kaoss_out.includes_usb();
        let view = grid.viewport;
        // The clip trims tile fills, but it keeps any glyph that is partly inside,
        // so a half-scrolled row only gets text that fits wholly in the grid.
        // Otherwise cut names land on the filter chips or the fav strip.
        let text_fits = |top: i32, h: i32| top >= view.y && top + h <= view.y + view.h;
        scene.set_clip(view);
        for index in grid.visible_range(model.kaoss_picker_scroll) {
            let cell = grid.cell_rect(index, model.kaoss_picker_scroll);
            if cell.y + cell.h < view.y || cell.y > view.y + view.h {
                continue;
            }
            let on = if matches!(kind, kaoss_ui::KaossPicker::Octave) {
                index == oct_start || index == oct_wide
            } else {
                index == selected
            };
            let prog_cat = if matches!(kind, kaoss_ui::KaossPicker::Program) {
                Some(kaoss_program_cat_at(model, index))
            } else {
                None
            };
            let fill = if let Some(cat) = prog_cat {
                let dim_midi = midi_dim && cat == kaoss_ui::KaossProgramCategory::Midi && !on;
                if on {
                    cat.picker_selected_color()
                } else if dim_midi {
                    cat.picker_dim_color()
                } else {
                    cat.picker_color()
                }
            } else if on {
                0x458588
            } else {
                0x2a2a38
            };
            scene.button(cell, fill);
            let label = if matches!(kind, kaoss_ui::KaossPicker::Program) {
                kaoss_program_label_at(model, index)
            } else {
                kaoss_ui::picker_label(kind, index, model.kaoss_show_all, filter)
            };
            let label_h = scene.measure_text(&label, 2).1;
            if text_fits(cell.y + (cell.h - label_h).max(0) / 2, label_h) {
                scene.text_centered(cell, &label, 0xffffff, 2);
            }
            if let Some(cat) = prog_cat {
                let tag = cat.tag();
                let tag_h = scene
                    .measure_text(tag, scene.font_style.default_text_scale())
                    .1;
                if text_fits(cell.y + 4, tag_h) {
                    scene.text(
                        cell.x + 4,
                        cell.y + 4,
                        tag,
                        if on { 0xfbf1c7 } else { 0xebdbb2 },
                    );
                }
            }
        }
        scene.clear_clip();
    } else {
        let prog = model.kaoss_prog();
        let category = model.kaoss_prog_category();
        scene.fill_rect(layout.kaoss, 0x08040a);
        if model.kaoss_viz_style.is_glow() {
            draw_kaoss_glow(scene, layout.kaoss, model);
        } else {
            for row in 0..LED_ROWS {
                for col in 0..LED_COLS {
                    let cell = layout.kaoss_cell(col, row);
                    let color = model.cell(col, row);
                    if color != 0 {
                        scene.fill(
                            cell.x as f32,
                            cell.y as f32,
                            (cell.w - 1) as f32,
                            (cell.h - 1) as f32,
                            color,
                        );
                    }
                }
            }
        }
        draw_kaoss_axes(scene, layout.kaoss, model);
        // Note HUD uses overlay rect so it clears the Punch strip (56px).
        draw_kaoss_note_readout(
            scene,
            layout.kaoss_overlay_rect(
                model.kaoss_punch_link.is_some() || model.kaoss_prog_slider_active(),
            ),
            model,
        );
        // Punch link strip: rack lives on the right edge, not in PROG.
        if let Some(index) = model.kaoss_punch_link {
            let strip = layout.kaoss_punch_strip();
            scene.fill_rect(strip, 0x1d2021);
            let fill_h = ((strip.h as f32) * model.punch_amount[index].clamp(0.0, 1.0)) as i32;
            if fill_h > 0 {
                scene.fill_rect(
                    crate::layout::Rect {
                        x: strip.x,
                        y: strip.y + strip.h - fill_h,
                        w: strip.w,
                        h: fill_h,
                    },
                    if model.punch_armed[index] {
                        0xcc241d
                    } else {
                        0x504945
                    },
                );
            }
            scene.text(
                strip.x + 4,
                strip.y + 8,
                jambox_core::PUNCH_LABELS[index],
                0xfbf1c7,
            );
        } else if model.kaoss_prog_slider_active() {
            let strip = layout.kaoss_punch_strip();
            scene.fill_rect(strip, 0x1d2021);
            let fill_h = ((strip.h as f32) * model.kaoss_slider_value.clamp(0.0, 1.0)) as i32;
            if fill_h > 0 {
                scene.fill_rect(
                    crate::layout::Rect {
                        x: strip.x,
                        y: strip.y + strip.h - fill_h,
                        w: strip.w,
                        h: fill_h,
                    },
                    0x458588,
                );
            }
            if let Some(user) = model.active_user_kaoss() {
                let label = user.slider_chrome();
                scene.text(strip.x + 4, strip.y + 8, &label, 0xfbf1c7);
            }
        }
        // Corner family cue on the play surface (picker already tags every tile).
        // Product rule: pad = gesture instrument; Punch = rack.
        let cue = if let Some(index) = model.kaoss_punch_link {
            if prog.note {
                format!("NOTE · strip={}", jambox_core::PUNCH_LABELS[index])
            } else {
                format!("FX · strip={}", jambox_core::PUNCH_LABELS[index])
            }
        } else if prog.note {
            "NOTE · pad plays".into()
        } else if category == kaoss_ui::KaossProgramCategory::Midi {
            if model.kaoss_out.includes_usb() {
                "MIDI · USB gestures".into()
            } else {
                "MIDI · needs USB out".into()
            }
        } else if prog.uses_punch_destroy() {
            format!("DESTROY · {} (Punch DSP)", model.kaoss_prog_label())
        } else {
            "FX · latch a note first".into()
        };
        let cue_color = match category {
            kaoss_ui::KaossProgramCategory::Note => 0x8ec07c,
            kaoss_ui::KaossProgramCategory::Fx => 0xfe8019,
            kaoss_ui::KaossProgramCategory::Midi => 0xd3869b,
        };
        scene.text(
            layout.kaoss.x + 8,
            layout.kaoss.y + 8,
            &cue,
            cue_color,
        );
    }

    let category = model.kaoss_prog_category();
    let prog_label = model.kaoss_prog_label();
    let scale = jambox_core::kaoss_scale(model.kaoss_scale_index as usize);
    let key = jambox_core::NOTE_NAMES[model.kaoss_key as usize];
    let oct = format!(
        "{}·{}",
        kaoss_ui::midi_note_label(model.kaoss_root_midi),
        model.kaoss_octaves
    );
    let gate = kaoss_ui::gate(model.kaoss_gate).label;

    // Fav chips only while the program picker is open (layout synced to match).
    if layout.kaoss_favs.w > 0
        && matches!(model.kaoss_picker, Some(kaoss_ui::KaossPicker::Program))
    {
        for i in 0..kaoss_ui::KAOSS_FAV_SLOTS {
            let cell = layout.kaoss_fav_cell(i);
            let fav = model.kaoss_prog_favs[i];
            let active = fav != kaoss_ui::KAOSS_FAV_EMPTY
                && kaoss_ui::fav_to_active(fav) == Some(model.active_kaoss_ref());
            let cat = kaoss_ui::fav_to_active(fav).map(|r| match r {
                kaoss_ui::ActiveKaossRef::Builtin(i) => kaoss_ui::program(i).category(),
                kaoss_ui::ActiveKaossRef::User(ui) => model
                    .user_kaoss_programs
                    .get(ui)
                    .map(|u| u.category())
                    .unwrap_or(kaoss_ui::KaossProgramCategory::Fx),
            });
            let fill = if fav == kaoss_ui::KAOSS_FAV_EMPTY {
                0x1d2021
            } else if active {
                cat.map(|c| c.picker_selected_color())
                    .unwrap_or(0x689d6a)
            } else {
                cat.map(|c| c.picker_color()).unwrap_or(0x504945)
            };
            scene.button(cell, fill);
            let label = if fav == kaoss_ui::KAOSS_FAV_EMPTY {
                format!("F{}", i + 1)
            } else {
                kaoss_ui::fav_program_label(fav, &model.user_kaoss_programs)
            };
            scene.text_centered(cell, &label, 0xffffff, 1);
        }
    }

    if layout.kaoss_prog.w > 0 {
        let button = layout.kaoss_prog;
        let tag = category.tag();
        scene.button(button, category.picker_color());
        // Tiny family chip so LEAD vs ECHO (and FX PAN vs MIDI PAN) is obvious
        // without opening PROG. The name is centered in the band under the chip
        // so a long name or a wide tag ("MIDI") never runs into it.
        scene.text(button.x + 4, button.y + 2, tag, 0xfbf1c7);
        let tag_h = scene
            .measure_text(tag, scene.font_style.default_text_scale())
            .1;
        // +2 gap: smooth glyph quads reach a pixel past the measured line height.
        let tag_bottom = 2 + tag_h + 2;
        let name_band = Rect {
            x: button.x,
            y: button.y + tag_bottom,
            w: button.w,
            h: button.h - tag_bottom,
        };
        scene.text_centered(name_band, &prog_label, 0xffffff, 2);
        scene.button(layout.kaoss_scale, 0x458588);
        scene.text_centered(layout.kaoss_scale, scale.label, 0xffffff, 2);
        scene.button(layout.kaoss_key, 0x3c3836);
        scene.text_centered(layout.kaoss_key, &format!("KEY {key}"), 0xffffff, 2);
        if layout.kaoss_oct_down.w > 0 {
            scene.button(layout.kaoss_oct_down, 0x504945);
            scene.text_centered(layout.kaoss_oct_down, "-", 0xffffff, 2);
        }
        scene.button(layout.kaoss_oct, 0x3c3836);
        scene.text_centered(layout.kaoss_oct, &oct, 0xffffff, 2);
        if layout.kaoss_oct_up.w > 0 {
            scene.button(layout.kaoss_oct_up, 0x504945);
            scene.text_centered(layout.kaoss_oct_up, "+", 0xffffff, 2);
        }
        scene.button(
            layout.kaoss_hold,
            if model.kaoss_hold { 0xd79921 } else { 0x3c3836 },
        );
        scene.text_centered(layout.kaoss_hold, "HOLD NOTE", 0xffffff, 2);
        if layout.kaoss_fx_hold.w > 0 {
            scene.button(
                layout.kaoss_fx_hold,
                if model.kaoss_fx_hold {
                    0xd79921
                } else {
                    0x3c3836
                },
            );
            scene.text_centered(layout.kaoss_fx_hold, "HOLD FX", 0xffffff, 2);
        }
    }

    if layout.kaoss_gate.w > 0 {
        scene.button(layout.kaoss_gate, 0x3c3836);
        scene.text_centered(layout.kaoss_gate, gate, 0xffffff, 2);
        if layout.kaoss_bpm.w > 0 {
            scene.button(layout.kaoss_bpm, 0x3c3836);
            scene.text_centered(
                layout.kaoss_bpm,
                &format!("BPM {:.0}", model.bpm),
                0xffffff,
                2,
            );
        }
        scene.button(
            layout.kaoss_full,
            if model.kaoss_full { 0x689d6a } else { 0x458588 },
        );
        scene.text_centered(
            layout.kaoss_full,
            if model.kaoss_full { "EXIT" } else { "FULL" },
            0xffffff,
            2,
        );
        scene.button(layout.kaoss_settings_btn, model.kaoss_fx_target.color());
        scene.text_centered(
            layout.kaoss_settings_btn,
            model.kaoss_fx_target.set_label(),
            0xffffff,
            2,
        );
        if layout.kaoss_punch_link.w > 0 {
            let linked = model.kaoss_punch_link;
            scene.button(
                layout.kaoss_punch_link,
                if linked.is_some() { 0xcc241d } else { 0x3c3836 },
            );
            let label = match linked {
                Some(i) => jambox_core::PUNCH_LABELS[i],
                None => "PUNCH",
            };
            scene.text_centered(layout.kaoss_punch_link, label, 0xffffff, 2);
        }
    }

    if layout.kaoss_full.w > 0 && layout.kaoss_gate.w == 0 {
        // FULL PAD mode — exit control only via bottom-edge hold.
    }
}

fn draw_kaoss_bpm_sheet(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let c = layout.content;
    scene.fill_rect(c, 0x111111);
    scene.text(c.x + 16, c.y + 12, "TEMPO", 0xfbf1c7);
    if !model.status_line.is_empty() {
        scene.text(c.x + 120, c.y + 12, &model.status_line, 0xa89984);
    }
    let value = layout.kaoss_bpm_value_btn();
    scene.button(value, 0x1d2021);
    scene.text_centered(value, &format!("{:.0}", model.bpm), 0xfbf1c7, 4);
    for (negative, step, label) in [
        (true, 10, "-10"),
        (false, 10, "+10"),
        (true, 5, "-5"),
        (false, 5, "+5"),
        (true, 1, "-1"),
        (false, 1, "+1"),
    ] {
        let btn = layout.kaoss_bpm_nudge_btn(negative, step);
        scene.button(btn, 0x3c3836);
        scene.text_centered(btn, label, 0xffffff, 2);
    }
    let done = layout.kaoss_bpm_done_btn();
    scene.button(done, 0x458588);
    scene.text_centered(done, "DONE", 0xffffff, 2);
}

fn draw_kaoss_bpm_numpad(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let c = layout.content;
    scene.fill_rect(c, 0x111111);
    scene.text(c.x + 16, c.y + 8, "ENTER BPM", 0xfbf1c7);
    let display = layout.kaoss_bpm_numpad_display();
    scene.button(display, 0x1d2021);
    let shown = if model.kaoss_bpm_digits.is_empty() {
        "—".to_string()
    } else {
        model.kaoss_bpm_digits.clone()
    };
    scene.text_centered(display, &shown, 0xfbf1c7, 4);
    let labels = [
        "1", "2", "3", "4", "5", "6", "7", "8", "9", "DEL", "0", "OK",
    ];
    for (index, label) in labels.iter().enumerate() {
        let key = layout.kaoss_bpm_numpad_key(index);
        let fill = if *label == "OK" { 0x458588 } else { 0x3c3836 };
        scene.button(key, fill);
        scene.text_centered(key, label, 0xffffff, 2);
    }
    let cancel = layout.kaoss_bpm_numpad_key(12);
    scene.button(cancel, 0x504945);
    scene.text_centered(cancel, "CANCEL", 0xffffff, 2);
}

fn kaoss_program_cat_at(model: &NativeModel, index: usize) -> kaoss_ui::KaossProgramCategory {
    match kaoss_ui::program_ref_at(
        model.kaoss_show_all,
        model.kaoss_prog_filter,
        &model.user_kaoss_programs,
        index,
    ) {
        kaoss_ui::ActiveKaossRef::Builtin(i) => kaoss_ui::program(i).category(),
        kaoss_ui::ActiveKaossRef::User(i) => model
            .user_kaoss_programs
            .get(i)
            .map(|u| u.category())
            .unwrap_or(kaoss_ui::KaossProgramCategory::Note),
    }
}

fn kaoss_program_label_at(model: &NativeModel, index: usize) -> String {
    match kaoss_ui::program_ref_at(
        model.kaoss_show_all,
        model.kaoss_prog_filter,
        &model.user_kaoss_programs,
        index,
    ) {
        kaoss_ui::ActiveKaossRef::Builtin(i) => kaoss_ui::program(i).label.to_string(),
        kaoss_ui::ActiveKaossRef::User(i) => model
            .user_kaoss_programs
            .get(i)
            .map(|u| u.display_label())
            .unwrap_or_default(),
    }
}

fn draw_kaoss_prog_row(
    scene: &mut Scene,
    layout: &Layout,
    index: usize,
    scroll: i32,
    caption: &str,
    value: &str,
    fill: u32,
) {
    let row = layout.kaoss_prog_ed_row(index, scroll);
    scene.button(row, fill);
    let label_h = scene.measure_text(caption, 2).1;
    scene.text(row.x + 12, row.y + (row.h - label_h).max(0) / 2, caption, 0xfbf1c7);
    if !value.is_empty() {
        let value_w = scene.measure_text(value, 2).0;
        scene.text(
            row.x + row.w - value_w - 12,
            row.y + (row.h - label_h).max(0) / 2,
            value,
            0xffffff,
        );
    }
}

/// One scrollable page: NAME, NOTE, X/Y source + name, CURATED, SAVE, CANCEL, DELETE.
fn draw_kaoss_prog_editor(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let scroll = model.kaoss_prog_editor_scroll;
    let c = layout.content;
    let d = &model.kaoss_prog_editor_draft;
    let editing = model.kaoss_prog_editor_edit_index.is_some();
    scene.fill_rect(c, 0x111111);
    scene.set_clip(c);
    scene.text(
        c.x + 8,
        c.y + 8 - scroll,
        if editing { "EDIT PROGRAM" } else { "NEW PROGRAM" },
        0xfbf1c7,
    );
    scene.text(c.x + c.w - 80, c.y + 8 - scroll, "SCROLL", 0xa89984);
    let axis_name = |n: &str| if n.is_empty() { "AUTO".to_string() } else { n.to_string() };
    for row in kaoss_ui::KaossEdRow::ALL {
        if matches!(row, kaoss_ui::KaossEdRow::Delete) && !editing {
            continue;
        }
        let (caption, value, fill): (&str, String, u32) = match row {
            kaoss_ui::KaossEdRow::Name => ("NAME", d.name.clone(), 0x3c3836),
            kaoss_ui::KaossEdRow::Note => (
                "NOTE",
                if d.note { "YES".into() } else { "NO".into() },
                if d.note { 0x458588 } else { 0x3c3836 },
            ),
            kaoss_ui::KaossEdRow::XSource => (
                "X SOURCE",
                if d.note {
                    "PITCH".into()
                } else {
                    d.x.short_label()
                },
                if d.note { 0x2a2a28 } else { 0x3c3836 },
            ),
            kaoss_ui::KaossEdRow::XName => ("X NAME", axis_name(&d.x_axis_name), 0x3c3836),
            kaoss_ui::KaossEdRow::XRange => (
                "X RANGE",
                kaoss_ui::axis_range_row_label(d.x_range_idx),
                0x3c3836,
            ),
            kaoss_ui::KaossEdRow::YSource => ("Y SOURCE", d.y.short_label(), 0x3c3836),
            kaoss_ui::KaossEdRow::YName => ("Y NAME", axis_name(&d.y_axis_name), 0x3c3836),
            kaoss_ui::KaossEdRow::YRange => (
                "Y RANGE",
                kaoss_ui::axis_range_row_label(d.y_range_idx),
                0x3c3836,
            ),
            kaoss_ui::KaossEdRow::SliderSource => ("SLIDER", d.slider.short_label(), 0x3c3836),
            kaoss_ui::KaossEdRow::SliderName => (
                "SL NAME",
                axis_name(&d.slider_axis_name),
                0x3c3836,
            ),
            kaoss_ui::KaossEdRow::SliderRange => (
                "SL RANGE",
                kaoss_ui::axis_range_row_label(d.slider_range_idx),
                0x3c3836,
            ),
            kaoss_ui::KaossEdRow::Curated => (
                "CURATED",
                if d.curated { "YES".into() } else { "NO".into() },
                if d.curated { 0xd79921 } else { 0x3c3836 },
            ),
            kaoss_ui::KaossEdRow::Save => ("SAVE", String::new(), 0x689d6a),
            kaoss_ui::KaossEdRow::Cancel => ("CANCEL", String::new(), 0x504945),
            kaoss_ui::KaossEdRow::Delete => ("DELETE", String::new(), 0x9d0006),
        };
        draw_kaoss_prog_row(scene, &layout, row.index(), scroll, caption, &value, fill);
    }
    scene.clear_clip();
}

/// Nested full-page source list for one axis.
fn draw_kaoss_axis_picker(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let scroll = model.kaoss_prog_editor_scroll;
    let c = layout.content;
    let d = &model.kaoss_prog_editor_draft;
    scene.fill_rect(c, 0x111111);
    scene.set_clip(c);
    scene.text(
        c.x + 8,
        c.y + 8 - scroll,
        match model.kaoss_axis_picker_target {
            kaoss_ui::KaossAxisPickerTarget::X => "X SOURCE",
            kaoss_ui::KaossAxisPickerTarget::Y => "Y SOURCE",
            kaoss_ui::KaossAxisPickerTarget::Slider => "SLIDER SOURCE",
        },
        0xfbf1c7,
    );
    scene.text(c.x + c.w - 80, c.y + 8 - scroll, "SCROLL", 0xa89984);
    let picked = match model.kaoss_axis_picker_target {
        kaoss_ui::KaossAxisPickerTarget::X => &d.x,
        kaoss_ui::KaossAxisPickerTarget::Y => &d.y,
        kaoss_ui::KaossAxisPickerTarget::Slider => &d.slider,
    };
    let current = kaoss_ui::axis_catalog_index(picked);
    for i in 0..kaoss_ui::axis_catalog_len() {
        let row = layout.kaoss_prog_ed_row(i, scroll);
        if row.y + row.h < c.y || row.y > c.y + c.h {
            continue;
        }
        let fill = match kaoss_ui::axis_catalog_at(i) {
            _ if i == current => 0x689d6a,
            kaoss_ui::KaossAxisSource::None => 0x504945,
            kaoss_ui::KaossAxisSource::Param { .. } => 0xd65d0e,
            kaoss_ui::KaossAxisSource::ClipperKnob { .. } => 0x458588,
            kaoss_ui::KaossAxisSource::MidiCc { .. } => 0xb16286,
        };
        scene.button(row, fill);
        scene.text_centered(row, &kaoss_ui::axis_catalog_label(i), 0xffffff, 2);
    }
    scene.clear_clip();
}

fn draw_kaoss_prog_name(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    scene.fill_rect(layout.content, 0x111111);
    let title = match model.kaoss_prog_name_target {
        kaoss_ui::KaossNameTarget::Program => "NAME THIS PROGRAM",
        kaoss_ui::KaossNameTarget::XAxis => "NAME THE X AXIS",
        kaoss_ui::KaossNameTarget::YAxis => "NAME THE Y AXIS",
        kaoss_ui::KaossNameTarget::SliderAxis => "NAME THE SLIDER",
    };
    scene.text(24, HUD_H + 8, title, 0xfbf1c7);
    let entry = layout.fm_name_entry();
    scene.fill_rect(entry, 0x1d2021);
    let shown = if model.kaoss_prog_name_buf.is_empty() {
        "_"
    } else {
        model.kaoss_prog_name_buf.as_str()
    };
    scene.text(entry.x + 12, entry.y + 16, shown, 0xfbf1c7);
    for index in 0..crate::layout::fm_name_key_count() {
        let key = layout.fm_name_key(index);
        let label = crate::layout::fm_name_key_label(index);
        let color = if label == "DEL" { 0x9d0006 } else { 0x3c3836 };
        scene.fill_rect(key, color);
        scene.text_centered(key, label, 0xfbf1c7, 2);
    }
    scene.fill_rect(layout.fm_name_ok(), 0x689d6a);
    scene.text_centered(layout.fm_name_ok(), "OK", 0x1d2021, 2);
    scene.fill_rect(layout.fm_name_cancel(), 0x504945);
    scene.text_centered(layout.fm_name_cancel(), "CANCEL", 0xfbf1c7, 2);
}

fn draw_kaoss_settings(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let scroll = model.kaoss_settings_scroll;
    let c = layout.content;
    scene.fill_rect(c, 0x111111);
    scene.set_clip(c);
    scene.text(c.x + 8, c.y + 8 - scroll, "KAOSS settings", 0xfbf1c7);
    scene.text(c.x + c.w - 80, c.y + 8 - scroll, "SCROLL", 0xa89984);

    let wipe = layout.kaoss_settings_row(Layout::KAOSS_SET_WIPE_Y, scroll, 48);
    scene.button(wipe, 0x9d0006);
    scene.text_centered(wipe, "WIPE FX", 0xffffff, 2);

    for (i, dest) in crate::session::KaossFxTarget::ALL.iter().enumerate() {
        let cell = layout.kaoss_settings_third_row(Layout::KAOSS_SET_FX_Y, scroll, i, 48);
        let on = *dest == model.kaoss_fx_target;
        scene.button(cell, if on { dest.color() } else { 0x3c3836 });
        scene.text_centered(cell, dest.label(), 0xffffff, 2);
    }

    let show_all = layout.kaoss_settings_row(Layout::KAOSS_SET_SHOW_ALL_Y, scroll, 48);
    scene.button(
        show_all,
        if model.kaoss_show_all {
            0xd79921
        } else {
            0x3c3836
        },
    );
    scene.text_centered(
        show_all,
        if model.kaoss_show_all {
            "ALL SCALES"
        } else {
            "CURATED"
        },
        0xffffff,
        2,
    );

    let axes = layout.kaoss_settings_half_row(Layout::KAOSS_SET_AXES_Y, scroll, true, 48);
    scene.button(
        axes,
        if model.kaoss_show_axis_labels {
            0x458588
        } else {
            0x3c3836
        },
    );
    scene.text_centered(
        axes,
        if model.kaoss_show_axis_labels {
            "AXES: ON"
        } else {
            "AXES: OFF"
        },
        0xffffff,
        2,
    );

    let grid = layout.kaoss_settings_half_row(Layout::KAOSS_SET_AXES_Y, scroll, false, 48);
    scene.button(
        grid,
        if model.kaoss_show_grid_lines {
            0x458588
        } else {
            0x3c3836
        },
    );
    scene.text_centered(
        grid,
        if model.kaoss_show_grid_lines {
            "GRID: ON"
        } else {
            "GRID: OFF"
        },
        0xffffff,
        2,
    );

    scene.text(
        c.x + 8,
        c.y + Layout::KAOSS_SET_VIZ_Y - 16 - scroll,
        "PAD VIZ",
        0xa89984,
    );
    let cells = layout.kaoss_settings_half_row(Layout::KAOSS_SET_VIZ_Y, scroll, true, 48);
    scene.button(
        cells,
        if model.kaoss_viz_style.is_cells() {
            0x458588
        } else {
            0x3c3836
        },
    );
    scene.text_centered(cells, "CELLS", 0xffffff, 2);
    let glow = layout.kaoss_settings_half_row(Layout::KAOSS_SET_VIZ_Y, scroll, false, 48);
    scene.button(
        glow,
        if model.kaoss_viz_style.is_glow() {
            0xb16286
        } else {
            0x3c3836
        },
    );
    scene.text_centered(glow, "GLOW", 0xffffff, 2);

    let color_btn = layout.kaoss_settings_row(Layout::KAOSS_SET_COLOR_Y, scroll, 48);
    let color_label = kaoss_viz::pad_color_label(model.kaoss_mono_color);
    let swatch = if kaoss_viz::pad_color_is_rainbow(model.kaoss_mono_color) {
        0xb16286
    } else {
        let (mh, ms) = kaoss_viz::pad_color_hs(model.kaoss_mono_color).unwrap_or((0.93, 0.88));
        kaoss_viz::hsv_color(mh, ms.max(0.35), 0.85)
    };
    scene.button(color_btn, swatch);
    scene.text_centered(color_btn, &format!("COLOR · {color_label}"), 0xffffff, 2);

    scene.text(
        c.x + 8,
        c.y + Layout::KAOSS_SET_GRID_Y - 16 - scroll,
        "GRID LINES",
        0xa89984,
    );
    let grid_row = layout.kaoss_settings_row(Layout::KAOSS_SET_GRID_Y, scroll, 48);
    let third = (grid_row.w - 16) / 3;
    let minus = Rect {
        x: grid_row.x,
        y: grid_row.y,
        w: third,
        h: grid_row.h,
    };
    let plus = Rect {
        x: grid_row.x + third * 2 + 16,
        y: grid_row.y,
        w: third,
        h: grid_row.h,
    };
    let label = Rect {
        x: grid_row.x + third + 8,
        y: grid_row.y,
        w: third,
        h: grid_row.h,
    };
    scene.button(minus, 0x3c3836);
    scene.text_centered(minus, "-", 0xffffff, 2);
    scene.fill_rect(label, 0x1d2021);
    scene.text_centered(
        label,
        &format!("{} px", model.kaoss_grid_width),
        0xfbf1c7,
        2,
    );
    scene.button(plus, 0x3c3836);
    scene.text_centered(plus, "+", 0xffffff, 2);

    scene.text(
        c.x + 8,
        c.y + Layout::KAOSS_SET_OUT_Y - 16 - scroll,
        "OUT",
        0xa89984,
    );
    for (i, mode) in [
        crate::session::OutMode::Local,
        crate::session::OutMode::Usb,
        crate::session::OutMode::Both,
    ]
    .iter()
    .enumerate()
    {
        let cell_w = (c.w - 16) / 3;
        let r = Rect {
            x: c.x + 8 + i as i32 * cell_w + 2,
            y: c.y + Layout::KAOSS_SET_OUT_Y - scroll + 2,
            w: cell_w - 4,
            h: 44,
        };
        let on = *mode == model.kaoss_out;
        scene.button(r, if on { mode.color() } else { 0x3c3836 });
        scene.text_centered(r, mode.short_label(), 0xffffff, 2);
    }

    scene.text(
        c.x + 8,
        c.y + Layout::KAOSS_SET_CHANNEL_Y - 16 - scroll,
        "MIDI channel",
        0xa89984,
    );
    for ch in 0..16 {
        let cell = layout.kaoss_settings_channel(ch, Layout::KAOSS_SET_CHANNEL_Y, scroll);
        let on = ch as u8 == model.kaoss_channel;
        scene.button(cell, if on { 0x458588 } else { 0x3c3836 });
        scene.text_centered(cell, &format!("{}", ch + 1), 0xffffff, 2);
    }
    scene.clear_clip();
}

fn draw_kaoss_color_picker(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let c = layout.content;
    scene.fill_rect(c, 0x111111);
    scene.text(c.x + 8, c.y + 12, "PAD COLOR", 0xfbf1c7);
    scene.text(c.x + 8, c.y + 32, "applies to CELLS and GLOW", 0xa89984);
    for i in 0..kaoss_viz::pad_color_count() {
        let cell = layout.kaoss_color_pick_cell(i);
        let on = i == model.kaoss_mono_color;
        let fill = if kaoss_viz::pad_color_is_rainbow(i) {
            if on {
                0xb16286
            } else {
                0x504945
            }
        } else {
            let (h, s) = kaoss_viz::pad_color_hs(i).unwrap_or((0.93, 0.88));
            let v = if on { 0.92 } else { 0.55 };
            kaoss_viz::hsv_color(h, s.max(0.35), v)
        };
        scene.button(cell, fill);
        let label = kaoss_viz::pad_color_label(i);
        scene.text_centered(cell, label, 0xffffff, 2);
    }
    let done = layout.kaoss_color_done();
    scene.button(done, 0x458588);
    scene.text_centered(done, "DONE", 0xffffff, 2);
}

fn draw_kaoss_glow(scene: &mut Scene, pad: crate::layout::Rect, model: &NativeModel) {
    let t = model.kaoss_viz_time();
    let pulse = kaoss_viz::viz_pulse(t, model.bpm, model.kaoss_gate_flash());
    let hold = model.kaoss_hold && model.kaoss_touching;
    let amp_max = model.kaoss_glow_amp();
    let color_idx = model.kaoss_mono_color;
    let wash_hue = kaoss_viz::glow_ring_hue(color_idx, 0.35, t);
    let wash_sat = kaoss_viz::glow_ring_sat(color_idx) * 0.6;

    // Mostly dark membrane with a faint under-wash (idle or held).
    let wash_v = (0.025 + 0.04 * pulse + if hold { 0.02 } else { 0.0 }) * (0.55 + 0.45 * amp_max);
    scene.fill_rect(pad, kaoss_viz::hsv_color(wash_hue, wash_sat * 0.55, wash_v));

    let pad_w = pad.w as f32;
    let pad_h = pad.h as f32;
    let cols = kaoss_viz::GLOW_FIELD_COLS;
    let rows = kaoss_viz::GLOW_FIELD_ROWS;
    let cell_w = pad_w / cols as f32;
    let cell_h = pad_h / rows as f32;
    let touches = &model.kaoss_glow;

    for row in 0..rows {
        // row 0 at bottom of pad (matches CELLS / finger Y = 0 at bottom).
        let ny = (row as f32 + 0.5) / rows as f32;
        let py = pad.y as f32 + pad_h - (row as f32 + 1.0) * cell_h;
        for col in 0..cols {
            let nx = (col as f32 + 0.5) / cols as f32;
            let field = kaoss_viz::glow_field_at(nx, ny, pad_w, pad_h, touches);
            if field < 0.04 {
                continue;
            }
            let hue = kaoss_viz::glow_ring_hue(color_idx, field, t);
            let color = kaoss_viz::glow_sample(hue, 1.0, field, pulse);
            let px = pad.x as f32 + col as f32 * cell_w;
            scene.fill(px, py, cell_w.max(1.0), cell_h.max(1.0), color);
        }
    }
}

fn draw_kaoss_axes(scene: &mut Scene, pad: crate::layout::Rect, model: &NativeModel) {
    let prog = model.kaoss_prog();
    if model.kaoss_show_grid_lines {
        draw_kaoss_grid(scene, pad, model, prog.note);
    }
    if model.kaoss_show_axis_labels {
        let bend = prog.y_param == "pitch_bend";
        let y_label = match prog.y_param {
            "tone" => "Y TONE",
            "morph" => "Y MORPH",
            "vib" | "vibrato_always" => "Y VIB",
            "tone_lfo" => "Y RATE",
            "level" => "Y LEVEL",
            "release" => "Y DECAY",
            "attack" => "Y ATTACK",
            "delay_mix" => "Y DLY MIX",
            "reverb_mix" => "Y REVERB",
            "octave" => "Y OCTAVE",
            "drive" => "Y DRIVE",
            "delay_fb" => "Y FB",
            "reverb_size" => "Y SIZE",
            "delay_time" => "Y DLY T",
            "pitch_bend" => "Y BEND",
            "flanger_mix" => "Y FLANGE",
            "expr" => "Y EXPR",
            "bright" => "Y BRIGHT",
            "pressure" => "Y PRESS",
            "glide" => "Y GLIDE",
            "mod" => "Y MOD",
            "punch_slice" => "Y SLICE",
            "punch_crush" => "Y CRUSH",
            "punch_rpt" => "Y RPT",
            "punch_tape" => "Y TAPE",
            "punch_drop" => "Y DROP",
            "isolator" => "Y ISOL",
            "sweep" => {
                if prog.x_param == Some("sweep") {
                    ""
                } else {
                    "Y L/R"
                }
            }
            "width" => "Y WIDTH",
            _ => "Y",
        };
        let x_label = if prog.note {
            "X PITCH"
        } else {
            match prog.x_param {
                Some("tone") => "X TONE",
                Some("delay_time") => "X DLY T",
                Some("drive") => "X DRIVE",
                Some("attack") => "X ATTACK",
                Some("delay_mix") => "X ECHO",
                Some("reverb_size") => "X SIZE",
                Some("flanger_rate") | Some("vibrato_rate") => "X RATE",
                Some("reso") => "X RESO",
                Some("pan") => "X PAN",
                Some("sweep") => "X L/R",
                Some("isolator") => "X ISOL",
                Some("punch_slice") => "X SLICE",
                Some("punch_crush") => "X CRUSH",
                Some("punch_rpt") => "X RPT",
                Some("punch_tape") => "X TAPE",
                Some("punch_drop") => "X DROP",
                _ => "X",
            }
        };
        let (x_label, y_label): (String, String) = match model.active_user_kaoss() {
            Some(user) => (user.x_chrome(), user.y_chrome()),
            None => (x_label.to_string(), y_label.to_string()),
        };
        if !y_label.is_empty() {
            scene.text_scaled(pad.x + 6, pad.y + pad.h / 2 - 20, &y_label, 0xd3869b, 2);
        }
        // Bottom edge of the pad (Tk parity). Footer chrome starts below the pad gap.
        let x_label_y = if bend {
            pad.y + pad.h / 2 - 10
        } else {
            pad.y + pad.h - 22
        };
        scene.text_scaled(pad.x + pad.w / 2 - 40, x_label_y, &x_label, 0xd3869b, 2);
    }
}

/// Scale / Y play-grid overlay (Tk `_kaoss_draw_grid` parity).
fn draw_kaoss_grid(
    scene: &mut Scene,
    pad: crate::layout::Rect,
    model: &NativeModel,
    note_program: bool,
) {
    let regular = model.kaoss_grid_width.clamp(1, 6) as f32;
    let octave_w = regular + 1.0;

    // Horizontal guides at 25 / 50 / 75% of pad Y (brighter midline).
    for &(frac, color) in &[(0.25_f32, 0x3a1528_u32), (0.50, 0x5b203c), (0.75, 0x3a1528)] {
        let stroke = if (frac - 0.5).abs() < 0.001 {
            octave_w
        } else {
            regular
        };
        let y = pad.y as f32 + pad.h as f32 * (1.0 - frac);
        scene.fill(pad.x as f32, y - stroke * 0.5, pad.w as f32, stroke, color);
    }

    if note_program {
        let scale = jambox_core::kaoss_scale(model.kaoss_scale_index as usize);
        let notes = jambox_core::scale_notes(
            scale.degrees,
            model.kaoss_key,
            kaoss_ui::clamp_root_midi(model.kaoss_root_midi),
            model.kaoss_octaves,
        );
        let n = notes
            .iter()
            .rposition(|&n| n != 0)
            .map(|i| i + 1)
            .unwrap_or(1)
            .max(1);
        let key = model.kaoss_key % 12;
        // Equal-width note cell edges (N notes → N+1 lines), roots brighter.
        for i in 0..=n {
            let frac = i as f32 / n as f32;
            let x = pad.x as f32 + pad.w as f32 * frac;
            let octave = i < n && (notes[i] % 12) == key;
            let (color, stroke) = if octave {
                (0xfb4934_u32, octave_w)
            } else {
                (0x4a2040_u32, regular)
            };
            scene.fill(x - stroke * 0.5, pad.y as f32, stroke, pad.h as f32, color);
        }
    } else {
        // FX programs: same 25/50/75% vertical guides as the Y axis.
        for &frac in &[0.25_f32, 0.50, 0.75] {
            let stroke = if (frac - 0.5).abs() < 0.001 {
                octave_w
            } else {
                regular
            };
            let x = pad.x as f32 + pad.w as f32 * frac;
            scene.fill(
                x - stroke * 0.5,
                pad.y as f32,
                stroke,
                pad.h as f32,
                0x3a1528,
            );
        }
    }
}

/// Fixed note HUD (chord-mode style) — never sits under the finger.
/// `pad` should be [`Layout::kaoss_overlay_rect`] so a linked Punch strip
/// (56px) does not cover the readout.
fn draw_kaoss_note_readout(scene: &mut Scene, pad: crate::layout::Rect, model: &NativeModel) {
    let Some(fx) = model.kaoss_sounding_x() else {
        return;
    };
    let label = kaoss_ui::midi_note_label(model.kaoss_note_at(fx));
    // Top-right of the overlay pad: clear of Y-axis labels (left) and strip.
    let w = 104;
    let h = 40;
    let r = Rect {
        x: pad.x + pad.w - w - 8,
        y: pad.y + 8,
        w,
        h,
    };
    scene.fill_rect(r, 0x1d2021);
    scene.text_centered(r, &label, 0xfbf1c7, 3);
}

fn draw_pad_name(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let index = model.pads_selected.min(15);
    scene.fill_rect(layout.content, 0x111111);
    scene.text(
        24,
        HUD_H + 8,
        &format!("NAME {}", phrases::pad_label(index)),
        0xfbf1c7,
    );
    let entry = layout.fm_name_entry();
    scene.fill_rect(entry, 0x1d2021);
    let shown = if model.pad_name_buf.is_empty() {
        "_"
    } else {
        model.pad_name_buf.as_str()
    };
    scene.text(entry.x + 12, entry.y + 16, shown, 0xfbf1c7);
    for key_index in 0..crate::layout::fm_name_key_count() {
        let key = layout.fm_name_key(key_index);
        let label = crate::layout::fm_name_key_label(key_index);
        let color = if label == "DEL" { 0x9d0006 } else { 0x3c3836 };
        scene.fill_rect(key, color);
        scene.text_centered(key, label, 0xfbf1c7, 2);
    }
    scene.fill_rect(layout.fm_name_ok(), 0x689d6a);
    scene.text_centered(layout.fm_name_ok(), "OK", 0x1d2021, 2);
    scene.fill_rect(layout.fm_name_cancel(), 0x504945);
    scene.text_centered(layout.fm_name_cancel(), "CANCEL", 0xfbf1c7, 2);
}

fn draw_pads(scene: &mut Scene, model: &NativeModel) {
    if model.pad_name_open {
        draw_pad_name(scene, model);
        return;
    }

    let layout = model.layout;
    scene.fill_rect(layout.pads_qnt, model.clip_quantize.color());
    scene.text_centered(layout.pads_qnt, model.clip_quantize.label(), 0xffffff, 1);
    scene.fill_rect(
        layout.pads_play,
        if !model.pads_edit { 0x689d6a } else { 0x3c3836 },
    );
    scene.text_centered(layout.pads_play, "PLAY", 0xffffff, 2);
    scene.fill_rect(
        layout.pads_edit,
        if model.pads_edit { 0xd79921 } else { 0x3c3836 },
    );
    scene.text_centered(layout.pads_edit, "EDIT", 0xffffff, 2);

    if model.pads_edit {
        scene.fill_rect(
            layout.pads_clear,
            if model.pads_clear_armed {
                0xcc241d
            } else {
                0x9d0006
            },
        );
        scene.text_centered(
            layout.pads_clear,
            if model.pads_clear_armed {
                "CLR?"
            } else {
                "CLEAR"
            },
            0xffffff,
            2,
        );
        let trig = if model.phrases[model.pads_selected.min(15)].loop_mode {
            "LOOP"
        } else {
            "ONE"
        };
        scene.fill_rect(layout.pads_trig, 0x458588);
        scene.text_centered(layout.pads_trig, trig, 0xffffff, 2);
        scene.fill_rect(
            layout.pads_mode,
            if model.pads_mode_armed {
                0xd79921
            } else {
                0x504945
            },
        );
        scene.text_centered(layout.pads_mode, "MODE", 0xffffff, 2);
        let pad = &model.phrases[model.pads_selected.min(15)];
        let voice_bg = if pad.voice_locked { 0xb16286 } else { 0x689d6a };
        let voice_label = if pad.voice_locked { "LOCK" } else { "FLW" };
        scene.fill_rect(layout.pads_voice, voice_bg);
        scene.text_centered(layout.pads_voice, voice_label, 0xffffff, 2);
        let synth_bg = if pad.local_synth { 0xd65d0e } else { 0x504945 };
        let synth_label = if pad.local_synth { "SYN" } else { "MIDI" };
        scene.fill_rect(layout.pads_synth, synth_bg);
        scene.text_centered(layout.pads_synth, synth_label, 0xffffff, 2);
        let ch_label = if pad.out_channel < 0 {
            "CH*".to_string()
        } else {
            format!("CH{}", pad.out_channel + 1)
        };
        scene.fill_rect(layout.pads_channel, 0x504945);
        scene.text_centered(layout.pads_channel, &ch_label, 0xffffff, 2);
        scene.fill_rect(layout.pads_name, 0x458588);
        scene.text_centered(layout.pads_name, "NAME", 0xffffff, 2);
        let rec_on = model.pads_recording.is_some();
        scene.fill_rect(layout.pads_rec, if rec_on { 0xcc241d } else { 0x9d0006 });
        scene.text_centered(
            layout.pads_rec,
            if rec_on { "STOP" } else { "REC" },
            0xffffff,
            2,
        );
        scene.fill_rect(layout.pads_vol_down, 0x3c3836);
        scene.text_centered(layout.pads_vol_down, "V-", 0xffffff, 2);
        scene.fill_rect(layout.pads_vol_up, 0x3c3836);
        scene.text_centered(layout.pads_vol_up, "V+", 0xffffff, 2);
    }

    if model.seq_to_pad_armed {
        scene.text(140, HUD_H + 18, "PAD armed — tap a slot", 0xfabd2f);
    }

    if layout.pads_out.w > 0 {
        scene.fill_rect(layout.pads_out, model.pads_out.color());
        scene.text_centered(layout.pads_out, model.pads_out.short_label(), 0xffffff, 2);
    }

    scene.fill_rect(layout.stop_all, 0x3c3836);
    scene.text_centered(layout.stop_all, "STOP", 0xffffff, 2);

    for index in 0..16 {
        let cell = layout.phrase_cell(index);
        let pad = &model.phrases[index];
        let selected = model.pads_edit && index == model.pads_selected;
        let color = if model.phrase_playing[index] {
            0x689d6a
        } else if selected {
            0xd79921
        } else if pad.empty {
            0x3c3836
        } else if pad.loop_mode {
            0x458588
        } else {
            0x076678
        };
        scene.fill_rect(cell, color);
        let label = phrases::pad_label(index);
        scene.text_centered(
            Rect {
                x: cell.x,
                y: cell.y + 8,
                w: cell.w,
                h: 20,
            },
            &label,
            0xfbf1c7,
            2,
        );
        if !pad.empty {
            let sub = if !pad.name.is_empty() {
                pad.name.as_str()
            } else if pad.loop_mode {
                "LOOP"
            } else {
                "ONE"
            };
            scene.text_centered(
                Rect {
                    x: cell.x,
                    y: cell.y + 30,
                    w: cell.w,
                    h: 18,
                },
                sub,
                0xd5c4a1,
                1,
            );
        }
    }
}

fn draw_home(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let scroll = model.home_scroll;
    scene.set_clip(layout.content);
    scene.text_scaled(
        layout.content.x + 12,
        layout.home_title_y(scroll),
        if model.home_edit { "Edit Home" } else { "Home" },
        0xfbf1c7,
        3,
    );
    let edit = layout.home_edit_btn(scroll);
    scene.button(edit, if model.home_edit { 0xd79921 } else { 0x504945 });
    scene.text_centered(
        edit,
        if model.home_edit { "DONE" } else { "EDIT" },
        0xfbf1c7,
        2,
    );
    let grid = layout.home_grid_for(model.home_tile_order.len());
    for (i, mode) in model.home_tile_order.iter().enumerate() {
        let Some((title, color)) = crate::layout::home_tile_meta(*mode) else {
            continue;
        };
        let cell = grid.cell_rect(i, scroll);
        if !cell.intersects(layout.content) {
            continue;
        }
        scene.button(cell, color);
        scene.text_centered(cell, title, 0xfbf1c7, 2);
        if model.home_edit {
            // Small corner cue: slot rank.
            let rank = format!("{}", i + 1);
            scene.text_scaled(cell.x + 6, cell.y + 4, &rank, 0x1d2021, 1);
        }
    }
    scene.clear_clip();
}

fn draw_chords(scene: &mut Scene, model: &NativeModel) {
    use crate::chords::{self, Overlay, QualityRow, KEY_NAMES, PALETTE_SLOTS, ROOT_NAMES};

    let layout = model.layout;
    if let Some(overlay) = model.chords_overlay {
        let title = match overlay {
            Overlay::Key => "KEY",
            Overlay::Changes => "PROGRESSIONS",
        };
        scene.text_scaled(
            layout.content.x + 12,
            layout.content.y + 14,
            title,
            0xfbf1c7,
            3,
        );
        scene.button(layout.chords_overlay_close(), 0x9d0006);
        scene.text_centered(layout.chords_overlay_close(), "CLOSE", 0xfbf1c7, 2);
        match overlay {
            Overlay::Key => {
                for pc in 0..12u8 {
                    let cell = layout.chords_overlay_cell(pc as usize, 12);
                    let on = model.chords_key == pc;
                    scene.button(cell, if on { 0xcc241d } else { 0x3c3836 });
                    scene.text_centered(cell, KEY_NAMES[pc as usize], 0xfbf1c7, 2);
                }
            }
            Overlay::Changes => {
                let n = chords::PROGRESSIONS.len();
                for (i, prog) in chords::PROGRESSIONS.iter().enumerate() {
                    let cell = layout.chords_overlay_cell(i, n);
                    scene.button(cell, 0x504945);
                    scene.text(cell.x + 8, cell.y + 10, prog.name, 0xfbf1c7);
                    scene.text(cell.x + 8, cell.y + 32, prog.label, 0xa89984);
                }
            }
        }
        return;
    }

    let tools = [
        model.chords_out.short_label(),
        if model.chords_hold { "HOLD" } else { "MOM" },
        KEY_NAMES[model.chords_key as usize],
        "PROGS",
        if model.chords_arm { "ARM*" } else { "ARM" },
    ];
    let tool_colors = [
        model.chords_out.color(),
        if model.chords_hold {
            0xb16286
        } else {
            0x3c3836
        },
        0x458588,
        0xd79921,
        if model.chords_arm { 0xcc241d } else { 0x3c3836 },
    ];
    for i in 0..5 {
        let cell = layout.chords_tool(i);
        scene.button(cell, tool_colors[i]);
        scene.text_centered(cell, tools[i], 0xfbf1c7, 2);
    }

    scene.fill_rect(layout.chords_root_strip, 0x111111);
    for col in 0..12 {
        let label = layout.chords_root_label(col);
        scene.text_centered(label, ROOT_NAMES[col], 0xa89984, 1);
    }
    let held = model.chords_held_buttons();
    for row in 0..3 {
        let qrow = QualityRow::from_index(row).unwrap();
        for col in 0..12 {
            let cell = layout.chords_button(col, row);
            let lit = if !held.is_empty() {
                held.iter().any(|&(c, r)| c == col && r == qrow)
            } else {
                model
                    .chords_current
                    .map(|spec| {
                        chords::lit_buttons_for_chord(spec)
                            .iter()
                            .any(|&(c, r)| c == col && r == qrow)
                    })
                    .unwrap_or(false)
            };
            let color = match (qrow, lit) {
                (QualityRow::Maj, true) => 0xcc241d,
                (QualityRow::Maj, false) => 0x9d0006,
                (QualityRow::Min, true) => 0x458588,
                (QualityRow::Min, false) => 0x076678,
                (QualityRow::Seven, true) => 0xd79921,
                (QualityRow::Seven, false) => 0xb57614,
            };
            scene.button(cell, color);
            scene.text_centered(cell, qrow.label(), 0xfbf1c7, 1);
        }
    }

    scene.fill_rect(layout.chords_strum, 0x1d2021);
    scene.button(layout.chords_oct_down(), 0x504945);
    scene.text_centered(layout.chords_oct_down(), "OCT-", 0xffffff, 1);
    scene.button(layout.chords_oct_up(), 0x504945);
    scene.text_centered(layout.chords_oct_up(), "OCT+", 0xffffff, 1);
    let oct_label = {
        let midi = chords::block_base_for_octave(model.chords_octave);
        let octave = (midi as i32 / 12) - 1;
        format!("C{octave}")
    };
    scene.text_centered(layout.chords_oct_label(), &oct_label, 0xfbf1c7, 2);
    let play = layout.chords_strum_play();
    if let Some(spec) = model.chords_current {
        scene.text(play.x + 8, play.y + 2, &spec.name(), 0xfe8019);
    }
    let spec_root = model.chords_current.map(|spec| spec.root);
    let strum_notes = model
        .chords_current
        .map(|spec| spec.strum_strings_at(chords::strum_base_for_octave(model.chords_octave)));
    let n = strum_notes
        .as_ref()
        .map(|plate| plate.len())
        .unwrap_or(8)
        .max(1);
    let left = play.x + chords::STRUM_BAND_LEFT_INSET;
    let right = play.x + play.w - chords::STRUM_BAND_RIGHT_INSET;
    let span = (right - left).max(1);
    for i in 0..n {
        let x = if n == 1 {
            left
        } else {
            left + (i as i32 * span) / (n as i32 - 1)
        };
        scene.fill_rect(
            Rect {
                x,
                y: play.y + 16,
                w: 3,
                h: play.h - 32,
            },
            {
                let is_root = strum_notes
                    .as_ref()
                    .zip(spec_root)
                    .map(|(plate, root)| plate.as_slice()[i] % 12 == root)
                    .unwrap_or(i % 3 == 0);
                if is_root {
                    0xebdbb2
                } else {
                    0x504945
                }
            },
        );
        if let Some(ref plate) = strum_notes {
            let label = crate::kaoss_ui::midi_note_label(plate.as_slice()[i]);
            scene.text_scaled(x - 4, play.y + play.h - 14, &label, 0xa89984, 1);
        }
    }

    scene.text(
        layout.chords_palette.x + 4,
        layout.chords_palette.y + 2,
        "PALETTE",
        0xa89984,
    );
    for slot in 0..PALETTE_SLOTS {
        let cell = layout.chords_palette_slot(slot);
        match model.chords_palette[slot] {
            Some(spec) => {
                let on = model.chords_current == Some(spec);
                scene.button(cell, if on { 0xcc241d } else { 0x689d6a });
                scene.text_centered(cell, &spec.name(), 0xfbf1c7, 1);
            }
            None => {
                scene.button(cell, 0x3c3836);
                scene.text_centered(cell, "+", 0x665c54, 2);
            }
        }
    }
}

fn draw_arp(scene: &mut Scene, model: &NativeModel) {
    use jambox_core::ArpOrder;

    let layout = model.layout;
    let latched = model.status.arp_latched;
    let banner = layout.arp_banner();
    scene.fill_rect(banner, if latched { 0x689d6a } else { 0x3c3836 });
    let root = kaoss_ui::midi_note_label(if model.status.arp_root == 0 {
        60
    } else {
        model.status.arp_root
    });
    let banner_text = if latched {
        format!("LATCHED  {root}  PLAY TO MOVE")
    } else {
        format!("HOLD A CHORD  {root}")
    };
    scene.text_centered(banner, &banner_text, 0xfbf1c7, 2);

    for (i, order) in ArpOrder::ALL.iter().enumerate() {
        let cell = layout.arp_order(i);
        let on = model.arp.order == *order;
        scene.button(cell, if on { 0xd65d0e } else { 0x3c3836 });
        scene.text_centered(cell, order.label(), 0xfbf1c7, 1);
    }

    let oct_label = model.arp.octaves_label();
    let gate_label = model.arp.gate_label();
    // OVER (default): leave-with-latch does not reseed from keys/chords.
    // FEED: leave-with-latch keeps capture armed so outside notes still feed.
    let feed_label = if model.arp.feed_outside {
        "FEED"
    } else {
        "OVER"
    };
    let tools = [
        if model.arp.latch { "LATCH" } else { "HOLD" },
        feed_label,
        model.arp.division.label(),
        "OCT-",
        oct_label.as_str(),
        "OCT+",
        gate_label.as_str(),
        model.arp.out.short_label(),
    ];
    let tool_colors = [
        if model.arp.latch { 0xb16286 } else { 0x3c3836 },
        if model.arp.feed_outside {
            0xd65d0e
        } else {
            0x3c3836
        },
        0x458588,
        0x3c3836,
        0x504945,
        0x3c3836,
        0x458588,
        model.arp.out.color(),
    ];
    for i in 0..8 {
        let cell = layout.arp_tool(i);
        scene.button(cell, tool_colors[i]);
        scene.text_centered(cell, tools[i], 0xfbf1c7, 1);
    }

    let live_step = model.status.arp_step as usize;
    for i in 0..16 {
        let cell = layout.arp_step(i, 16);
        let live = (i as u8) < model.arp.len;
        let add_slot = i == model.arp.len as usize;
        let selected = live && i == model.arp.selected;
        let playing = model.status.arp_enabled && i == live_step;
        let bg = if playing {
            0xfe8019
        } else if selected {
            0xd65d0e
        } else if live {
            0x504945
        } else if add_slot {
            0x3c3836
        } else {
            0x1d2021
        };
        scene.button(cell, bg);
        if live {
            scene.text_centered(
                cell,
                &crate::arp::ArpUi::interval_label(model.arp.steps[i]),
                0xfbf1c7,
                2,
            );
        } else if add_slot {
            scene.text_centered(cell, "+", 0xa89984, 2);
        }
    }

    let edits: &[&str] = if layout.show_on_screen_keys {
        &["-", "+", "ADD", "DEL", "KEY-", "KEY+"]
    } else {
        &["-", "+", "ADD", "DEL"]
    };
    for (i, label) in edits.iter().enumerate() {
        let cell = layout.arp_edit(i);
        scene.button(cell, 0x3c3836);
        scene.text_centered(cell, label, 0xfbf1c7, 2);
    }

    if layout.show_on_screen_keys {
        const WHITE_NOTES: [u8; 7] = [60, 62, 64, 65, 67, 69, 71];
        for (i, note) in WHITE_NOTES.iter().enumerate() {
            let cell = layout.arp_keyboard_white_rect(i);
            let held = model.status.arp_root == model.transpose_synth_key(*note);
            scene.fill_rect(cell, if held { 0xd65d0e } else { 0xebdbb2 });
            let black_h = (cell.h * 58) / 100;
            scene.text_centered(
                Rect {
                    x: cell.x,
                    y: cell.y + black_h,
                    w: cell.w,
                    h: (cell.h - black_h).max(12),
                },
                kaoss_ui::midi_note_label(model.transpose_synth_key(*note)).as_str(),
                0x1d2021,
                1,
            );
        }
        for i in 0..5 {
            scene.fill_rect(layout.arp_keyboard_black_rect(i), 0x1d2021);
        }
    }
}

fn draw_scroll_wave_grid(
    scene: &mut Scene,
    layout: &Layout,
    model: &NativeModel,
    scroll_y: i32,
    morph_a: u16,
    morph_b: u16,
    current_voice: Option<u16>,
) {
    let n = model.wave_names.len();
    let grid = layout.synth_voice_grid(n);
    scene.fill_rect(grid.viewport, 0x141418);
    for index in grid.visible_range(scroll_y) {
        let cell = grid.cell_rect(index, scroll_y);
        if cell.y + cell.h < grid.viewport.y || cell.y > grid.viewport.y + grid.viewport.h {
            continue;
        }
        let color = if Some(index as u16) == current_voice {
            0x689d6a
        } else if index as u16 == morph_a {
            0xb16286
        } else if index as u16 == morph_b {
            0x458588
        } else {
            0x3c3836
        };
        scene.fill_rect(cell, color);
        let label = waves::short_label(&model.wave_names[index]);
        scene.text(cell.x + 10, cell.y + cell.h / 2 - 3, &label, 0xffffff);
    }
}

fn draw_synth_vib(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    scene.fill_rect(layout.content, 0x111111);
    scene.text(24, HUD_H + 8, "VIBRATO", 0xfbf1c7);
    scene.text(
        200,
        HUD_H + 10,
        "depth · rate · wheel / always-on",
        0xa89984,
    );

    let always = layout.synth_vib_always();
    let on = model.vibrato_always > 0.01;
    scene.button(always, if on { 0xb16286 } else { 0x3c3836 });
    scene.text_centered(
        always,
        if on { "ON - ALWAYS" } else { "WHEEL - MOD" },
        0xffffff,
        2,
    );

    let depth_down = layout.synth_vib_depth_down();
    let depth_label = layout.synth_vib_depth_label();
    let depth_up = layout.synth_vib_depth_up();
    scene.button(depth_down, 0x504945);
    scene.text_centered(depth_down, "DEPTH -", 0xffffff, 2);
    scene.fill_rect(depth_label, 0x1d2021);
    scene.text_centered(
        depth_label,
        &format!("{:.2} st", model.vibrato_depth),
        0xfbf1c7,
        2,
    );
    scene.button(depth_up, 0x504945);
    scene.text_centered(depth_up, "DEPTH +", 0xffffff, 2);

    let rate_down = layout.synth_vib_rate_down();
    let rate_label = layout.synth_vib_rate_label();
    let rate_up = layout.synth_vib_rate_up();
    scene.button(rate_down, 0x504945);
    scene.text_centered(rate_down, "RATE -", 0xffffff, 2);
    scene.fill_rect(rate_label, 0x1d2021);
    scene.text_centered(
        rate_label,
        &format!("{:.1} Hz", model.vibrato_rate),
        0xfbf1c7,
        2,
    );
    scene.button(rate_up, 0x504945);
    scene.text_centered(rate_up, "RATE +", 0xffffff, 2);

    scene.fill_rect(layout.synth_pick_done, 0x458588);
    scene.text_centered(layout.synth_pick_done, "DONE", 0xffffff, 2);
}

/// Full-row horizontal slider: fill grows left→right (or bipolar from centre).
/// Horizontal fill with a label drawn above the track (EFFECTS insert + edit sheets).
fn draw_horizontal_labeled_slider(
    scene: &mut Scene,
    track: Rect,
    label: &str,
    value: f32,
    fill_color: u32,
) {
    scene.fill_rect(track, 0x20202c);
    scene.text_scaled(track.x, track.y - 16, label, 0xc0c0d0, 2);
    let v_pad = if track.h < 12 { 1 } else { 4 };
    let fill_h = (track.h - v_pad * 2).max(2);
    let fill_w = (track.w as f32 * value.clamp(0.0, 1.0)) as i32;
    scene.fill_rect(
        Rect {
            x: track.x,
            y: track.y + v_pad,
            w: fill_w.max(2),
            h: fill_h,
        },
        fill_color,
    );
}

fn draw_row_slider(
    scene: &mut Scene,
    row: Rect,
    label: &str,
    value: f32,
    fill_color: u32,
    bipolar_mid: Option<f32>,
) {
    fill_row_slider(scene, row, value, fill_color, bipolar_mid);
    scene.text_centered(row, label, 0xe8e8f0, 2);
}

/// Row slider with the name on the left and a live readout on the right.
fn draw_value_row_slider(
    scene: &mut Scene,
    row: Rect,
    label: &str,
    readout: &str,
    value: f32,
    fill_color: u32,
    bipolar_mid: Option<f32>,
) {
    fill_row_slider(scene, row, value, fill_color, bipolar_mid);
    let pad = 10;
    let half = (row.w - pad * 3) / 2;
    let label_rect = Rect {
        x: row.x + pad,
        y: row.y,
        w: half.max(1),
        h: row.h,
    };
    let readout_rect = Rect {
        x: row.x + row.w - pad - half,
        y: row.y,
        w: half.max(1),
        h: row.h,
    };
    scene.text_cell(label_rect, label, 0xe8e8f0, 2, TextAlign::Left);
    scene.text_cell(readout_rect, readout, 0xfbf1c7, 2, TextAlign::Right);
}

fn fill_row_slider(
    scene: &mut Scene,
    row: Rect,
    value: f32,
    fill_color: u32,
    bipolar_mid: Option<f32>,
) {
    scene.fill_rect(row, 0x20202c);
    let inset = 2i32.max((row.h / 10).min(4));
    let inner = Rect {
        x: row.x + inset,
        y: row.y + inset,
        w: row.w - inset * 2,
        h: row.h - inset * 2,
    };
    if let Some(mid) = bipolar_mid {
        let centre = inner.x + (inner.w as f32 * mid.clamp(0.0, 1.0)) as i32;
        scene.fill_rect(
            Rect {
                x: centre - 1,
                y: inner.y,
                w: 2,
                h: inner.h,
            },
            0x707080,
        );
        let travel = ((value - mid).abs() * inner.w as f32) as i32;
        let fill = if value >= mid {
            Rect {
                x: centre,
                y: inner.y,
                w: travel.max(2),
                h: inner.h,
            }
        } else {
            Rect {
                x: centre - travel,
                y: inner.y,
                w: travel.max(2),
                h: inner.h,
            }
        };
        scene.fill_rect(fill, fill_color);
    } else {
        let fill_w = (inner.w as f32 * value.clamp(0.0, 1.0)) as i32;
        scene.fill_rect(
            Rect {
                x: inner.x,
                y: inner.y,
                w: fill_w.max(2),
                h: inner.h,
            },
            fill_color,
        );
    }
}

/// Full-column vertical slider (FM / ENV / kit).
fn draw_column_slider(
    scene: &mut Scene,
    col: Rect,
    label: &str,
    value: f32,
    fill_color: u32,
    label_scale: i32,
) {
    scene.fill_rect(col, 0x20202c);
    let label_h = 20.min((col.h / 3).max(16));
    let label_band = Rect {
        x: col.x,
        y: col.y + 2,
        w: col.w,
        h: label_h,
    };
    let inset = 3i32.max((col.w / 10).min(6));
    let inner = Rect {
        x: col.x + inset,
        y: col.y + inset,
        w: col.w - inset * 2,
        h: col.h - inset * 2,
    };
    let fill_h = (inner.h as f32 * value.clamp(0.0, 1.0)) as i32;
    scene.fill_rect(
        Rect {
            x: inner.x,
            y: inner.y + inner.h - fill_h,
            w: inner.w,
            h: fill_h.max(2),
        },
        fill_color,
    );
    scene.text_centered(label_band, label, 0xe8e8f0, label_scale);
}

fn draw_synth(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;

    if model.synth_vib_open {
        draw_synth_vib(scene, model);
        return;
    }

    if model.synth_pick_a.is_some() {
        let pick_a = model.synth_pick_a.unwrap_or(true);
        scene.text(
            24,
            HUD_H + 4,
            if pick_a {
                "MORPH PAIR · tap A · drag to scroll"
            } else {
                "MORPH PAIR · tap B · drag to scroll"
            },
            0xfbf1c7,
        );
        draw_scroll_wave_grid(
            scene,
            &layout,
            model,
            model.synth_pick_scroll,
            model.morph_a,
            model.morph_b,
            None,
        );
        scene.fill_rect(layout.synth_pick_save_as, 0x689d6a);
        scene.text_centered(layout.synth_pick_save_as, "SAVE AS", 0xffffff, 2);
        scene.fill_rect(layout.synth_pick_done, 0x458588);
        scene.text_centered(layout.synth_pick_done, "DONE", 0xffffff, 2);
        return;
    }

    const LABELS: [&str; Layout::SYNTH_SLIDER_COUNT] =
        ["MORPH", "TONE", "LEVEL", "DRIFT", "WIDTH"];

    let a = waves::short_label(model.wave_label(model.morph_a));
    let b = waves::short_label(model.wave_label(model.morph_b));
    scene.fill_rect(layout.synth_wave_a, 0xb16286);
    scene.text(
        layout.synth_wave_a.x + 12,
        layout.synth_wave_a.y + 16,
        &format!("A · {a}"),
        0xffffff,
    );
    scene.fill_rect(layout.synth_wave_b, 0x458588);
    scene.text(
        layout.synth_wave_b.x + 12,
        layout.synth_wave_b.y + 16,
        &format!("B · {b}"),
        0xffffff,
    );
    scene.fill_rect(layout.synth_swap, 0x504945);
    scene.text(
        layout.synth_swap.x + 16,
        layout.synth_swap.y + 16,
        "SWAP",
        0xffffff,
    );
    let vib_on = model.vibrato_always > 0.01;
    scene.fill_rect(layout.synth_vib, if vib_on { 0xb16286 } else { 0x458588 });
    scene.text_centered(layout.synth_vib, "VIB", 0xffffff, 2);
    scene.fill_rect(layout.synth_save_as, 0x689d6a);
    scene.text_centered(layout.synth_save_as, "SAVE", 0xffffff, 2);
    scene.fill_rect(layout.synth_oct_down, 0x504945);
    scene.text_centered(layout.synth_oct_down, "OCT-", 0xffffff, 2);
    scene.fill_rect(layout.synth_oct_up, 0x504945);
    scene.text_centered(layout.synth_oct_up, "OCT+", 0xffffff, 2);
    let oct_label = {
        let midi = (60i16 + model.synth_octave as i16 * 12).clamp(24, 108) as u8;
        let octave = (midi as i32 / 12) - 1;
        format!("C{octave}")
    };
    draw_synth_scope(scene, model);
    scene.text_scaled(
        layout.synth_scope_rect().x + 6,
        layout.synth_scope_rect().y + 4,
        &format!(
            "{} {} {:.1}st {:.0}Hz {}",
            if model.scope_live { "LIVE" } else { "WAVE" },
            oct_label,
            model.vibrato_depth,
            model.vibrato_rate,
            if vib_on { "ON" } else { "WHL" }
        ),
        0xa89984,
        1,
    );

    for index in 0..Layout::SYNTH_SLIDER_COUNT {
        let row = layout.synth_slider(index);
        let value = model.synth_slider_value(index);
        let color = match index {
            0 => 0xb16286,
            3 => 0x83a598,
            4 => 0x458588,
            _ => 0x689d6a,
        };
        let bipolar = if index == 3 { Some(0.5) } else { None };
        draw_row_slider(scene, row, LABELS[index], value, color, bipolar);
    }

    draw_on_screen_keyboard(scene, &layout, model);
}

fn draw_on_screen_keyboard(scene: &mut Scene, layout: &Layout, model: &NativeModel) {
    if model.hardware_keybed_connected() {
        return;
    }
    for index in 0..Layout::SYNTH_WHITE_COUNT {
        let key = layout.synth_keyboard_white_rect(index);
        scene.fill_rect(key, 0xf2f2ea);
        scene.fill_rect(
            Rect {
                x: key.x,
                y: key.y + key.h - 2,
                w: key.w,
                h: 2,
            },
            0xc0c0b8,
        );
    }
    const BLACK_LABELS: [&str; 5] = ["C#", "D#", "F#", "G#", "A#"];
    for index in 0..5 {
        let key = layout.synth_keyboard_black_rect(index);
        scene.fill_rect(key, 0x1a1a22);
        scene.text_scaled(key.x + 4, key.y + 4, BLACK_LABELS[index], 0xd0d0d8, 1);
    }
}

fn draw_synth_scope(scene: &mut Scene, model: &NativeModel) {
    let rect = model.layout.synth_scope_rect();
    if model.scope_live {
        paint_scope_grid(scene, rect);
        draw_live_stereo_scope(scene, rect, model, 0xb8bb26);
        return;
    }
    let table = model
        .wave_bank
        .as_ref()
        .map(|bank| bank.morph_table().as_slice())
        .unwrap_or(&[]);
    draw_cycle_scope(scene, rect, table, 0xb8bb26);
}

fn paint_scope_grid(scene: &mut Scene, rect: Rect) {
    scene.fill_rect(rect, 0x1a1a12);
    for i in 1..4 {
        let y = rect.y + (rect.h * i) / 4;
        scene.fill(rect.x as f32, y as f32, rect.w as f32, 1.0, 0x2a2a18);
    }
}

/// Master mix, one vertical span per column. `min`/`max` already include every
/// sample in that column, so this is a fill, not a subsampled polyline.
fn draw_live_scope(scene: &mut Scene, rect: Rect, model: &NativeModel, color: u32) {
    draw_span_scope(scene, rect, &model.scope_min, &model.scope_max, color);
}

const SCOPE_LEFT: u32 = 0x458588;
const SCOPE_RIGHT: u32 = 0xfe8019;

/// LIVE synth/FM square: actual left and right mix as two traces. Falls back
/// to the triggered min/max fill when those buffers are still empty.
fn draw_live_stereo_scope(scene: &mut Scene, rect: Rect, model: &NativeModel, fallback: u32) {
    if draw_dual_wave_traces(scene, rect, &model.wave_left, &model.wave_right) {
        scene.text_scaled(rect.x + 6, rect.y + rect.h - 14, "L/R", 0x83a598, 1);
        return;
    }
    draw_span_scope(scene, rect, &model.scope_min, &model.scope_max, fallback);
}

fn draw_dual_wave_traces(scene: &mut Scene, rect: Rect, left: &[i16], right: &[i16]) -> bool {
    if !wave_energy(left) && !wave_energy(right) {
        return false;
    }
    scene.stroke(&scope_polyline(rect, left), SCOPE_LEFT, 2.0);
    scene.stroke(&scope_polyline(rect, right), SCOPE_RIGHT, 2.0);
    true
}

fn wave_energy(samples: &[i16]) -> bool {
    samples.iter().any(|s| s.unsigned_abs() > 32)
}

fn scope_polyline(rect: Rect, samples: &[i16]) -> Vec<(f32, f32)> {
    if samples.is_empty() {
        return Vec::new();
    }
    let pad = 2.0;
    let inner_w = (rect.w as f32 - pad * 2.0).max(1.0);
    let mid = rect.y as f32 + rect.h as f32 * 0.5;
    let amp = (rect.h as f32 * 0.42).max(4.0);
    let last = samples.len().saturating_sub(1).max(1) as f32;
    samples
        .iter()
        .enumerate()
        .map(|(i, sample)| {
            let x = rect.x as f32 + pad + i as f32 * inner_w / last;
            let y = mid - (*sample as f32 / 32767.0) * amp;
            (x, y)
        })
        .collect()
}

/// One calculated cycle, binned the same way as the live trace.
fn draw_cycle_scope(scene: &mut Scene, rect: Rect, samples: &[f32], color: u32) {
    paint_scope_grid(scene, rect);
    if samples.is_empty() || samples.iter().all(|s| *s == 0.0) {
        scene.text(rect.x + 24, rect.y + rect.h / 2 - 4, "NO WAVE", 0x504945);
        return;
    }
    let mut min = [0i16; SCOPE_COLUMNS];
    let mut max = [0i16; SCOPE_COLUMNS];
    let n = samples.len();
    for col in 0..SCOPE_COLUMNS {
        let a = col * n / SCOPE_COLUMNS;
        let b = ((col + 1) * n / SCOPE_COLUMNS).max(a + 1).min(n);
        let mut lo = f32::MAX;
        let mut hi = f32::MIN;
        // Include the first sample of the next column (wrapping at the end) so
        // a jump that lands exactly on a column boundary still gets a vertical
        // span. Without it square/saw lose their mid-cycle edge (2048/192
        // puts sample 1024 at the start of column 96) and the wrap edge.
        for k in a..=b {
            let sample = samples[k % n];
            lo = lo.min(sample);
            hi = hi.max(sample);
        }
        min[col] = (lo.clamp(-1.0, 1.0) * 32767.0) as i16;
        max[col] = (hi.clamp(-1.0, 1.0) * 32767.0) as i16;
    }
    draw_span_scope(scene, rect, &min, &max, color);
}

fn draw_span_scope(scene: &mut Scene, rect: Rect, min: &[i16], max: &[i16], color: u32) {
    let pad = 2i32;
    let inner_w = (rect.w - pad * 2).max(1) as f32;
    let mid = rect.y as f32 + rect.h as f32 * 0.5;
    let amp = (rect.h as f32 * 0.46).max(1.0);
    scene.fill(rect.x as f32 + pad as f32, mid, inner_w, 1.0, 0x2a2a18);
    let cols = SCOPE_COLUMNS.min(min.len()).min(max.len());
    let col_w = (inner_w / cols as f32).max(1.0);
    for i in 0..cols {
        let lo = min[i] as f32 / 32767.0;
        let hi = max[i] as f32 / 32767.0;
        let y_hi = mid - hi * amp;
        let y_lo = mid - lo * amp;
        let h = (y_lo - y_hi).max(1.0);
        let x = rect.x as f32 + pad as f32 + i as f32 * (inner_w / cols as f32);
        scene.fill(x, y_hi, col_w, h, color);
    }
}

fn stroke_scope_seg(scene: &mut Scene, x0: f32, y0: f32, x1: f32, y1: f32, color: u32) {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let steps = dx.abs().max(dy.abs()).max(1.0) as i32;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let x = x0 + dx * t;
        let y = y0 + dy * t;
        scene.fill(x, y, 2.0, 2.0, color);
    }
}

fn draw_fm_patches(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    scene.fill_rect(layout.content, 0x111111);
    scene.text(24, HUD_H + 8, "PATCHES", 0xfbf1c7);
    scene.text(160, HUD_H + 12, "tap to load · DEL removes saved", 0xa89984);
    let n = jambox_core::FM_RECIPE_COUNT + model.fm_patches.len();
    let grid = layout.fm_patch_grid(n);
    for index in grid.visible_range(model.fm_patch_scroll) {
        let cell = grid.cell_rect(index, model.fm_patch_scroll);
        if cell.y + cell.h < grid.viewport.y || cell.y > grid.viewport.y + grid.viewport.h {
            continue;
        }
        let (label, on) = if index < jambox_core::FM_RECIPE_COUNT {
            (
                jambox_core::fm_recipe(index).label,
                !model.fm_user_live && index == model.fm_recipe,
            )
        } else {
            let user = index - jambox_core::FM_RECIPE_COUNT;
            let name = model
                .fm_patches
                .get(user)
                .map(|p| p.name.as_str())
                .unwrap_or("");
            (
                name,
                model.fm_user_live && model.fm_user_index == Some(user),
            )
        };
        scene.fill_rect(cell, if on { 0x8ec07c } else { 0x3c3836 });
        scene.text_centered(cell, label, if on { 0x1d2021 } else { 0xfbf1c7 }, 2);
    }
    scene.fill_rect(layout.fm_patch_done(), 0x458588);
    scene.text_centered(layout.fm_patch_done(), "DONE", 0xffffff, 2);
    let can_delete = model.fm_user_live && model.fm_user_index.is_some();
    scene.fill_rect(
        layout.fm_patch_delete(),
        if can_delete { 0x9d0006 } else { 0x3c3836 },
    );
    scene.text_centered(layout.fm_patch_delete(), "DEL", 0xffffff, 2);
}

fn draw_fm_name(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    scene.fill_rect(layout.content, 0x111111);
    scene.text(24, HUD_H + 8, "NAME THIS PATCH", 0xfbf1c7);
    let entry = layout.fm_name_entry();
    scene.fill_rect(entry, 0x1d2021);
    let shown = if model.fm_name_buf.is_empty() {
        "_"
    } else {
        model.fm_name_buf.as_str()
    };
    scene.text(entry.x + 12, entry.y + 16, shown, 0xfbf1c7);
    for index in 0..crate::layout::fm_name_key_count() {
        let key = layout.fm_name_key(index);
        let label = crate::layout::fm_name_key_label(index);
        let color = if label == "DEL" { 0x9d0006 } else { 0x3c3836 };
        scene.fill_rect(key, color);
        scene.text_centered(key, label, 0xfbf1c7, 2);
    }
    scene.fill_rect(layout.fm_name_ok(), 0x689d6a);
    scene.text_centered(layout.fm_name_ok(), "OK", 0x1d2021, 2);
    scene.fill_rect(layout.fm_name_cancel(), 0x504945);
    scene.text_centered(layout.fm_name_cancel(), "CANCEL", 0xfbf1c7, 2);
}

fn draw_space(scene: &mut Scene, model: &NativeModel) {
    use jambox_core::{
        SPACE_SLIDER_LABELS, SPACE_UI_AZIM, SPACE_UI_DIST, SPACE_UI_DOPPLER, SPACE_UI_ELEV,
        SPACE_UI_LEVEL, SPACE_UI_RANGE, SPACE_UI_ROOM, SPACE_UI_SPREAD,
    };
    let layout = model.layout;
    scene.fill_rect(layout.synth_oct_down, 0x504945);
    scene.text_centered(layout.synth_oct_down, "OCT-", 0xffffff, 2);
    scene.fill_rect(layout.synth_oct_up, 0x504945);
    scene.text_centered(layout.synth_oct_up, "OCT+", 0xffffff, 2);

    draw_space_pad(scene, model);

    for index in 0..Layout::SPACE_SLIDER_COUNT {
        let (color, mid) = match index {
            SPACE_UI_AZIM | SPACE_UI_ELEV => (0x458588, Some(0.5)),
            SPACE_UI_DIST | SPACE_UI_RANGE => (0xb57614, None),
            SPACE_UI_ROOM | SPACE_UI_SPREAD | SPACE_UI_DOPPLER => (0x8f3f71, None),
            SPACE_UI_LEVEL => (0x689d6a, None),
            _ => (0x504945, None),
        };
        draw_value_row_slider(
            scene,
            layout.space_slider(index),
            SPACE_SLIDER_LABELS[index],
            &model.space_slider_text(index),
            model.space_slider_value(index),
            color,
            mid,
        );
    }
    draw_on_screen_keyboard(scene, &layout, model);
}

/// Top-down view: the listener's head in the middle (nose up = front), range
/// rings out to the RANGE edge, and the source dot (bigger = higher).
fn draw_space_pad(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let pad = layout.space_pad_rect();
    let (cx, cy, radius) = layout.space_pad_circle();
    let (fx, fy, fr) = (cx as f32, cy as f32, radius as f32);
    let bg = 0x1a1a22;
    let disc = 0x22222e;
    scene.fill_rect(pad, bg);
    scene.stroke_disc(fx, fy, fr, 2.0, 0x665c54, disc);
    let head_r = fr * jambox_core::SPACE_PAD_HEAD_RADIUS;
    // Outermost first: each ring repaints its inside with the disc colour.
    for ring in [0.75f32, 0.5, 0.25] {
        let r = head_r + (fr - head_r) * ring;
        scene.stroke_disc(fx, fy, r, 1.0, 0x3c3836, disc);
    }
    scene.fill_rect(
        Rect {
            x: cx - radius + 2,
            y: cy,
            w: 2 * radius - 4,
            h: 1,
        },
        0x3c3836,
    );
    scene.fill_rect(
        Rect {
            x: cx,
            y: cy - radius + 2,
            w: 1,
            h: 2 * radius - 4,
        },
        0x3c3836,
    );

    let caption = Layout::SPACE_CAPTION_H;
    scene.text_centered(
        Rect {
            x: pad.x,
            y: cy - radius - caption,
            w: pad.w,
            h: caption,
        },
        "FRONT",
        0xa89984,
        2,
    );
    scene.text_centered(
        Rect {
            x: pad.x,
            y: cy + radius,
            w: pad.w,
            h: caption,
        },
        "BACK",
        0xa89984,
        2,
    );
    let side_w = 22;
    for (x, label) in [(cx - radius + 6, "L"), (cx + radius - 6 - side_w, "R")] {
        scene.text_centered(
            Rect {
                x,
                y: cy - 12,
                w: side_w,
                h: 24,
            },
            label,
            0x7c6f64,
            2,
        );
    }

    let space = model.space;
    let to_screen = |azim: f32, dist: f32| {
        let (x, y) = jambox_core::space_polar_to_pad(azim, dist);
        (fx + x * fr, fy - y * fr)
    };
    let (sx, sy) = to_screen(space.azim, space.dist);
    scene.stroke(&[(fx, fy), (sx, sy)], 0x504945, 2.0);

    scene.fill_disc(fx - head_r, fy, 4.0, 0x7c6f64);
    scene.fill_disc(fx + head_r, fy, 4.0, 0x7c6f64);
    scene.fill_disc(fx, fy - head_r, 4.0, 0x7c6f64);
    scene.fill_disc(fx, fy, head_r, 0x665c54);

    if space.spread > 0.01 {
        let half = space.width_deg() / 2.0 / 360.0;
        for side in [-1.0f32, 1.0] {
            let azim = (space.azim + side * half).rem_euclid(1.0);
            let (x, y) = to_screen(azim, space.dist);
            scene.fill_disc(x, y, 6.0, 0x7c4a20);
        }
    }
    let lift = (space.elevation_deg() / 90.0).clamp(-1.0, 1.0);
    let dot_r = 10.0 * (1.0 + 0.6 * lift);
    let dot = if lift < -0.05 { 0xaf3a03 } else { 0xfe8019 };
    scene.fill_disc(sx, sy, dot_r + 2.0, 0x1d2021);
    scene.fill_disc(sx, sy, dot_r, dot);
}

fn draw_br(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    for i in 0..jambox_core::BR_PRESET_COUNT {
        let btn = layout.br_preset_button(i);
        let preset = jambox_core::BR_PRESETS[i];
        let on = model.br_preset == i;
        scene.fill_rect(btn, if on { 0x458588 } else { 0x504945 });
        scene.text_centered(btn, preset.label, 0xffffff, 2);
    }
    for i in 0..Layout::BR_PAGE_COUNT {
        let btn = layout.br_page_button(i);
        let on = model.br_page == i;
        scene.fill_rect(btn, if on { 0xb16286 } else { 0x3c3836 });
        scene.text_centered(btn, jambox_core::BR_PAGE_LABELS[i], 0xfbf1c7, 2);
    }
    scene.fill_rect(layout.synth_oct_down, 0x504945);
    scene.text_centered(layout.synth_oct_down, "OCT-", 0xffffff, 2);
    scene.fill_rect(layout.synth_oct_up, 0x504945);
    scene.text_centered(layout.synth_oct_up, "OCT+", 0xffffff, 2);

    draw_br_scope(scene, model);

    let page = model.br_page % Layout::BR_PAGE_COUNT;
    let labels = jambox_core::BR_SLIDER_LABELS[page];
    for index in 0..Layout::BR_SLIDER_COUNT {
        let label = labels.get(index).copied().unwrap_or("");
        if label.is_empty() {
            continue;
        }
        let row = layout.br_slider(index);
        let value = model.br_slider_value(index);
        let needs_unison = jambox_core::br_slider_needs_unison(page, index)
            && !jambox_core::br_unison_gate_open(model.br_params[2]);
        let label = if needs_unison {
            match index {
                0 => "DETUNE↑U",
                3 => "SPRD↑U",
                _ => label,
            }
        } else {
            label
        };
        let mut color = match page {
            0 => 0x458588,
            1 => 0xd79921,
            _ => 0x9d0006,
        };
        if needs_unison {
            color = 0x4a5870;
        }
        let bipolar = if page == 1 && (index == 0 || index == 6 || index == 7) {
            Some(if index == 0 {
                jambox_core::BR_FILTER_CENTER_UNIT
            } else {
                jambox_core::BR_PITCH_CENTER_UNIT
            })
        } else {
            None
        };
        if page == 1 && index == 0 {
            draw_value_row_slider(
                scene,
                row,
                label,
                &jambox_core::br_filter_display(value),
                value,
                color,
                bipolar,
            );
        } else if page == 1 && (index == 6 || index == 7) {
            draw_value_row_slider(
                scene,
                row,
                label,
                &jambox_core::br_pitch_display(value),
                value,
                color,
                bipolar,
            );
        } else {
            draw_row_slider(scene, row, label, value, color, bipolar);
        }
    }
    draw_on_screen_keyboard(scene, &layout, model);
}

fn draw_eng(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let id = jambox_core::ClipperEngineId::from_index(model.eng_engine);
    let meta = jambox_core::clipper_engine_meta(id);
    let labels = id.param_labels();

    scene.fill_rect(layout.br_preset_button(0), 0x504945);
    scene.text_cell(
        layout.br_preset_button(0),
        "PREV",
        0xffffff,
        2,
        TextAlign::Center,
    );
    scene.fill_rect(layout.br_preset_button(1), 0x504945);
    scene.text_cell(
        layout.br_preset_button(1),
        "NEXT",
        0xffffff,
        2,
        TextAlign::Center,
    );
    let title = format!(
        "{} #{}{}",
        meta.name,
        meta.clipper_index,
        if meta.ported { "" } else { " (soon)" }
    );
    let title_anchor = layout.br_preset_button(2);
    let title_rect = Rect {
        x: title_anchor.x,
        y: layout.content.y + 8,
        w: (layout.synth_sliders.x + layout.synth_sliders.w - title_anchor.x).max(1),
        h: 40,
    };
    scene.text_cell(title_rect, &title, 0xfbf1c7, 2, TextAlign::Left);

    scene.fill_rect(layout.synth_oct_down, 0x504945);
    scene.text_centered(layout.synth_oct_down, "OCT-", 0xffffff, 2);
    scene.fill_rect(layout.synth_oct_up, 0x504945);
    scene.text_centered(layout.synth_oct_up, "OCT+", 0xffffff, 2);
    // Same MONO chrome as FM; only meaningful for ACID (default on).
    if id == jambox_core::ClipperEngineId::Acid {
        scene.fill_rect(
            layout.eng_mono(),
            if model.acid_mono { 0x83a598 } else { 0x504945 },
        );
        scene.text_centered(
            layout.eng_mono(),
            "MONO",
            if model.acid_mono { 0x1d2021 } else { 0xfbf1c7 },
            2,
        );
    }

    for index in 0..Layout::ENG_SLIDER_COUNT {
        let label = labels[index];
        if label.is_empty() {
            continue;
        }
        let row = layout.br_slider(index);
        let value = model.eng_slider_value(index);
        let color = if meta.ported { 0x6d2a8a } else { 0x4a5870 };
        draw_row_slider(scene, row, label, value, color, None);
    }
    draw_on_screen_keyboard(scene, &layout, model);
}

fn draw_fm(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    if model.fm_name_open {
        draw_fm_name(scene, model);
        return;
    }
    if model.fm_patches_open {
        draw_fm_patches(scene, model);
        return;
    }

    scene.fill_rect(layout.fm_patch_button(), 0x458588);
    scene.text_centered(
        layout.fm_patch_button(),
        &format!("PATCH  {}", model.fm_patch_name),
        0xffffff,
        2,
    );
    scene.fill_rect(layout.fm_undo(), 0x504945);
    scene.text_centered(layout.fm_undo(), "UNDO", 0xfbf1c7, 2);
    scene.fill_rect(layout.fm_save(), 0x689d6a);
    scene.text_centered(layout.fm_save(), "SAVE", 0x1d2021, 2);
    scene.fill_rect(layout.fm_clear(), 0x9d0006);
    scene.text_centered(layout.fm_clear(), "CLEAR", 0xfbf1c7, 2);
    scene.fill_rect(layout.fm_oct_down(), 0x504945);
    scene.text_centered(layout.fm_oct_down(), "OCT-", 0xfbf1c7, 2);
    scene.fill_rect(layout.fm_oct_up(), 0x504945);
    scene.text_centered(layout.fm_oct_up(), "OCT+", 0xfbf1c7, 2);
    scene.fill_rect(layout.fm_mono(), if model.fm_mono { 0x83a598 } else { 0x504945 });
    scene.text_centered(
        layout.fm_mono(),
        "MONO",
        if model.fm_mono { 0x1d2021 } else { 0xfbf1c7 },
        2,
    );

    draw_fm_graph(scene, model);
    draw_fm_scope(scene, model);

    const LABELS: [&str; Layout::FM_SLIDER_COUNT] = ["RATIO", "OUT", "FOLD", "ENV", "WIDE", "GLIDE"];
    for index in 0..Layout::FM_SLIDER_COUNT {
        let col = layout.fm_slider(index);
        let value = match index {
            4 => model.fm_width,
            5 => model.fm_glide,
            _ => model.fm_params[index],
        };
        let color = match index {
            2 => 0xfe8019,
            4 => 0x83a598,
            5 => 0xd3869b,
            _ => 0x8ec07c,
        };
        draw_column_slider(scene, col, LABELS[index], value, color, 1);
    }
    scene.text_centered(
        layout.fm_ratio_readout(),
        jambox_core::clang_label(model.fm_params[0]),
        0xa89984,
        2,
    );

    draw_on_screen_keyboard(scene, &layout, model);
}

fn draw_fm_graph(scene: &mut Scene, model: &NativeModel) {
    let rect = model.layout.fm_graph();
    scene.fill_rect(rect, 0x1a1a12);

    let r = Layout::FM_OP_RADIUS as f32;
    let extent = model.layout.fm_op_extent();
    for src in 0..jambox_core::FM_OP_COUNT {
        for dst in 0..jambox_core::FM_OP_COUNT {
            let amount = model.fm_matrix[src][dst];
            if amount < 0.04 {
                continue;
            }
            let color = jambox_core::OP_COLORS[src];
            if src == dst {
                let (cx, cy) = model.layout.fm_op_center(src);
                scene.stroke_disc(
                    cx as f32,
                    cy as f32,
                    (r + 6.0 + amount * 10.0).min(extent),
                    3.0,
                    color,
                    0x1a1a12,
                );
            } else {
                let (x0, y0) = model.layout.fm_op_center(src);
                let (x1, y1) = model.layout.fm_op_center(dst);
                stroke_fm_link(
                    scene, x0 as f32, y0 as f32, x1 as f32, y1 as f32, r, amount, color,
                );
            }
        }
    }

    if let Some((from, px, py)) = model.fm_drag() {
        let (x0, y0) = model.layout.fm_op_center(from);
        stroke_scope_seg(
            scene,
            x0 as f32,
            y0 as f32,
            px as f32,
            py as f32,
            jambox_core::OP_COLORS[from],
        );
        scene.fill_disc(px as f32, py as f32, 5.0, jambox_core::OP_COLORS[from]);
    }

    for index in 0..jambox_core::FM_OP_COUNT {
        let (cx, cy) = model.layout.fm_op_center(index);
        let op = model.fm_ops[index];
        let heard = op.audio > 0.05;
        let selected = index == model.fm_selected;
        let radius = (r + if selected { 4.0 } else { 0.0 } + op.fold * 4.0).min(extent - 5.0);
        let color = jambox_core::OP_COLORS[index];
        if selected {
            scene.fill_disc(cx as f32, cy as f32, radius + 5.0, 0xfbf1c7);
        }
        scene.fill_disc(cx as f32, cy as f32, radius, color);
        if heard {
            scene.fill_disc(cx as f32, cy as f32, radius * 0.42, 0x1d2021);
        }
        let label = Rect {
            x: cx - 10,
            y: cy - 8,
            w: 20,
            h: 16,
        };
        scene.text_centered(
            label,
            jambox_core::OP_NAMES[index],
            if heard { 0xfbf1c7 } else { 0x1d2021 },
            1,
        );
    }
}

fn stroke_fm_link(
    scene: &mut Scene,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    radius: f32,
    amount: f32,
    color: u32,
) {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let len = dx.hypot(dy).max(1.0);
    let ux = dx / len;
    let uy = dy / len;
    let sx = x0 + ux * (radius + 2.0);
    let sy = y0 + uy * (radius + 2.0);
    let ex = x1 - ux * (radius + 4.0);
    let ey = y1 - uy * (radius + 4.0);
    let mx = (sx + ex) * 0.5 - uy * 28.0;
    let my = (sy + ey) * 0.5 + ux * 28.0;
    let steps = ((len * 0.7) as i32).clamp(12, 48);
    let mut prev_x = sx;
    let mut prev_y = sy;
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let u = 1.0 - t;
        let x = u * u * sx + 2.0 * u * t * mx + t * t * ex;
        let y = u * u * sy + 2.0 * u * t * my + t * t * ey;
        let w = 2.0 + amount * 3.0;
        scene.fill(x - w * 0.5, y - w * 0.5, w, w, color);
        stroke_scope_seg(scene, prev_x, prev_y, x, y, color);
        prev_x = x;
        prev_y = y;
    }
    scene.fill(ex - 3.0, ey - 3.0, 7.0, 7.0, color);
}

fn draw_br_scope(scene: &mut Scene, model: &NativeModel) {
    let rect = model.layout.br_scope_rect();
    if model.scope_live {
        paint_scope_grid(scene, rect);
        draw_live_stereo_scope(scene, rect, model, 0xfe8019);
    } else {
        paint_scope_grid(scene, rect);
        draw_span_scope(
            scene,
            rect,
            &model.scope_min,
            &model.scope_max,
            0xfe8019,
        );
    }
    scene.text_scaled(
        rect.x + 6,
        rect.y + 4,
        if model.scope_live { "LIVE" } else { "WAVE" },
        0xa89984,
        1,
    );
    let pre = model.status.br_pre_limit_peak;
    let out = model.status.br_out_peak;
    let clip = pre > 0.99 || out > 0.99;
    if clip {
        let flash = (model.frame / 12) % 2 == 0;
        if flash {
            let label = if pre > 0.99 && out <= 0.99 {
                "CLIP+"
            } else {
                "CLIP"
            };
            scene.text_scaled(rect.x + rect.w - 52, rect.y + 4, label, 0x9d0006, 1);
        }
    }
}

fn draw_fm_scope(scene: &mut Scene, model: &NativeModel) {
    let rect = model.layout.fm_scope();
    if model.scope_live {
        paint_scope_grid(scene, rect);
        draw_live_stereo_scope(scene, rect, model, 0x8ec07c);
    } else {
        let mut cycle = [0.0f32; 256];
        jambox_core::FmSynth::preview_cycle(model.fm_patch(), &mut cycle);
        draw_cycle_scope(scene, rect, &cycle, 0x8ec07c);
    }
    scene.text_scaled(
        rect.x + 6,
        rect.y + 4,
        if model.scope_live { "LIVE" } else { "WAVE" },
        0xa89984,
        1,
    );
}

fn draw_drums(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    if model.kit_edit_open {
        draw_kit_edit(scene, model);
        return;
    }
    if model.kit_repeat_open {
        draw_kit_repeat(scene, model);
        return;
    }

    scene.text(24, HUD_H + 8, "DRUM KIT", 0xfbf1c7);

    let sel_cell = phrases::PHRASE_GRID_CELLS[model.kit_selected];
    let sel_note = model.controller_profile.note_for_phrase_cell(sel_cell);
    let model_name = drum_model_for_note(sel_note).name().replace('_', " ");
    let macros = model.edit_drum_macros();
    let target = if model.kit_all_drums {
        "ALL DRUMS".to_string()
    } else {
        format!("{} {}", phrases::pad_label(sel_cell), model_name)
    };
    let status = format!(
        "{}  T{:.0} S{:.0} P{:.0} D{:.0} L{:.0}",
        target,
        macros[0] * 100.0,
        macros[1] * 100.0,
        macros[2] * 100.0,
        macros[3] * 100.0,
        macros[4] * 100.0,
    );
    scene.text_centered(
        Rect {
            x: 160,
            y: HUD_H + 6,
            w: 480,
            h: 24,
        },
        &status,
        0xfabd2f,
        2,
    );

    for screen_index in 0..16 {
        let cell = layout.kit_pad_cell(screen_index);
        let phrase_cell = phrases::PHRASE_GRID_CELLS[screen_index];
        let note = model.controller_profile.note_for_phrase_cell(phrase_cell);
        let voice = drum_model_for_note(note).name().replace('_', " ");
        let repeat = model.drum_repeat_for_note(note);
        let selected = !model.kit_all_drums && screen_index == model.kit_selected;
        let bg = if selected {
            0xd79921
        } else if repeat.is_on() {
            0x365a5c
        } else {
            0x3c3836
        };
        scene.fill_rect(cell, bg);
        scene.text_centered(
            Rect {
                x: cell.x,
                y: cell.y + 4,
                w: cell.w,
                h: 18,
            },
            &phrases::pad_label(phrase_cell),
            0xfbf1c7,
            2,
        );
        scene.text_centered(
            Rect {
                x: cell.x + 2,
                y: cell.y + cell.h / 2 - 2,
                w: cell.w - 4,
                h: 18,
            },
            &voice,
            0xa89984,
            1,
        );
        if let Some(label) = repeat.pad_label() {
            scene.text_centered(
                Rect {
                    x: cell.x + 2,
                    y: cell.y + cell.h - 20,
                    w: cell.w - 4,
                    h: 16,
                },
                label,
                if selected { 0xfbf1c7 } else { 0x83c07c },
                1,
            );
        }
    }

    let repeat_bg = if model.edit_drum_repeat().is_on() && !model.edit_drum_repeat_mixed() {
        0x458588
    } else if model.edit_drum_repeat_mixed() {
        0xb16286
    } else {
        0x504945
    };
    scene.fill_rect(layout.kit_note_repeat, repeat_bg);
    scene.text_centered(
        layout.kit_note_repeat,
        &model.note_repeat_button_label(),
        0xfbf1c7,
        2,
    );
    scene.fill_rect(
        layout.kit_repeat_lock,
        if model.drum_repeat_lock {
            0xd79921
        } else {
            0x3c3836
        },
    );
    scene.text_centered(
        layout.kit_repeat_lock,
        if model.drum_repeat_lock {
            "LOCK"
        } else {
            "HOLD"
        },
        if model.drum_repeat_lock {
            0x1d2021
        } else {
            0xfbf1c7
        },
        2,
    );

    scene.fill_rect(layout.kit_wave, 0x689d6a);
    scene.text_centered(layout.kit_wave, "WAVE", 0xfbf1c7, 2);

    let all_bg = if model.kit_all_drums {
        0xb16286
    } else {
        0x504945
    };
    scene.fill_rect(layout.kit_all, all_bg);
    scene.text_centered(layout.kit_all, "ALL DRUMS", 0xfbf1c7, 2);
}

fn draw_kit_edit(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let macros = model.edit_drum_macros();
    let title = if model.kit_all_drums {
        "ALL DRUMS".to_string()
    } else {
        let cell = phrases::PHRASE_GRID_CELLS[model.kit_selected];
        format!(
            "{} {}",
            phrases::pad_label(cell),
            model.selected_drum_model().name().replace('_', " ")
        )
    };
    scene.text(24, HUD_H + 8, "DRUM WAVE", 0xfbf1c7);
    scene.text_centered(
        Rect {
            x: 160,
            y: HUD_H + 6,
            w: 480,
            h: 24,
        },
        &title,
        0xfabd2f,
        2,
    );

    draw_scope_wave(scene, layout.kit_edit_scope(), &model.kit_wave);

    const LABELS: [&str; 5] = ["TONE", "SNAP", "PITCH", "DECAY", "LEVEL"];
    for index in 0..5 {
        draw_column_slider(
            scene,
            layout.kit_edit_slider(index),
            LABELS[index],
            macros[index],
            0x689d6a,
            2,
        );
    }

    scene.fill_rect(layout.kit_edit_play(), 0x458588);
    scene.text_centered(layout.kit_edit_play(), "PLAY", 0xffffff, 2);
    scene.text(
        layout.kit_edit_play().x + 256,
        layout.kit_edit_play().y + 18,
        "BACK returns to pads",
        0xa89984,
    );
}

fn draw_kit_repeat(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let title = if model.kit_all_drums {
        "ALL DRUMS".to_string()
    } else {
        let cell = phrases::PHRASE_GRID_CELLS[model.kit_selected];
        format!(
            "{} {}",
            phrases::pad_label(cell),
            model.selected_drum_model().name().replace('_', " ")
        )
    };
    scene.text(24, HUD_H + 8, "NOTE REPEAT", 0xfbf1c7);
    scene.text_centered(
        Rect {
            x: 200,
            y: HUD_H + 6,
            w: 440,
            h: 24,
        },
        &title,
        0xfabd2f,
        2,
    );

    let current = model.edit_drum_repeat();
    let mixed = model.edit_drum_repeat_mixed();
    for (index, choice) in RepeatDivisionChoice::ALL.iter().enumerate() {
        let cell = layout.kit_repeat_choice_cell(index);
        let active = !mixed && *choice == current;
        scene.fill_rect(cell, if active { 0x458588 } else { 0x3c3836 });
        scene.text_centered(cell, choice.label(), 0xffffff, 2);
    }

    scene.fill_rect(
        layout.kit_repeat_lock_row(),
        if model.drum_repeat_lock {
            0xd79921
        } else {
            0x3c3836
        },
    );
    scene.text_centered(
        layout.kit_repeat_lock_row(),
        if model.drum_repeat_lock {
            "LOCK ON — tap a pad to start/stop on the grid"
        } else {
            "HOLD — keep a pad down to repeat · LOCK latches it"
        },
        if model.drum_repeat_lock {
            0x1d2021
        } else {
            0xfbf1c7
        },
        2,
    );
}

fn draw_scope_wave(scene: &mut Scene, rect: Rect, samples: &[f32]) {
    scene.fill_rect(rect, 0x1a1a12);
    for i in 1..4 {
        let y = rect.y + (rect.h * i) / 4;
        scene.fill(rect.x as f32, y as f32, rect.w as f32, 1.0, 0x2a2a18);
    }
    if samples.iter().all(|s| *s == 0.0) {
        scene.text(rect.x + 24, rect.y + rect.h / 2 - 4, "NO WAVE", 0x504945);
        return;
    }
    let n = samples.len().max(2);
    let mid_y = rect.y as f32 + rect.h as f32 * 0.5;
    let amp = (rect.h as f32 * 0.42).max(4.0);
    let mut prev_x = rect.x as f32 + 2.0;
    let mut prev_y = mid_y;
    for (i, s) in samples.iter().enumerate() {
        let x = rect.x as f32 + 2.0 + (i as f32) * ((rect.w - 4) as f32) / (n - 1) as f32;
        let y = mid_y - *s * amp;
        if i > 0 {
            stroke_scope_seg(scene, prev_x, prev_y, x, y, 0xb8bb26);
        }
        prev_x = x;
        prev_y = y;
    }
}

fn draw_seq(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let seq = &model.seq;

    scene.text(16, HUD_H + 10, "Sequencer", 0xfbf1c7);
    let status = if seq.status.chars().count() > 38 {
        format!("{}…", seq.status.chars().take(38).collect::<String>())
    } else {
        seq.status.clone()
    };
    scene.text_scaled(16, HUD_H + 28, &status, 0xfabd2f, 1);
    let layer = clip_text(&seq.layer_line, 490, 1);
    scene.text_scaled(16, HUD_H + 42, &layer, 0x83a598, 1);

    let (rec_label, rec_bg) = seq.rec_label();
    let (play_label, play_bg) = seq.play_label();
    scene.fill_rect(layout.seq_rec, rec_bg);
    scene.text_centered(layout.seq_rec, rec_label, 0xffffff, 2);
    scene.fill_rect(layout.seq_play, play_bg);
    scene.text_centered(layout.seq_play, play_label, 0xffffff, 2);

    let pending = seq.has_pending();
    let keep_bg = if pending { 0x458588 } else { 0x3c3836 };
    let drop_bg = if pending { 0x665c54 } else { 0x3c3836 };
    let undo_bg = if seq.layer_count() > 1 {
        0x665c54
    } else {
        0x3c3836
    };
    scene.fill_rect(layout.seq_keep, keep_bg);
    scene.text_centered(layout.seq_keep, "KEEP", 0xffffff, 2);
    scene.fill_rect(layout.seq_drop, drop_bg);
    scene.text_centered(layout.seq_drop, "DROP", 0xffffff, 2);
    scene.fill_rect(layout.seq_undo, undo_bg);
    scene.text_centered(layout.seq_undo, "UNDO", 0xffffff, 2);

    let grid_offer = seq.backbone_grid_allowed();

    scene.fill_rect(layout.seq_len_double, 0x504945);
    scene.text_centered(layout.seq_len_double, "LEN x2", 0xffffff, 2);
    scene.fill_rect(layout.seq_len_halve, 0x504945);
    scene.text_centered(layout.seq_len_halve, "LEN /2", 0xffffff, 2);
    let extend_bg = if seq.extend_mode { 0x689d6a } else { 0x3c3836 };
    let extend_label = if seq.extend_mode { "EXTEND" } else { "WRAP" };
    scene.fill_rect(layout.seq_extend, extend_bg);
    scene.text_centered(layout.seq_extend, extend_label, 0xffffff, 2);
    let cue_bg = if seq.cue_beep { 0x689d6a } else { 0x3c3836 };
    scene.fill_rect(layout.seq_cue, cue_bg);
    scene.text_centered(layout.seq_cue, "BEEP", 0xffffff, 2);

    scene.fill_rect(layout.seq_stop, 0x504945);
    scene.text_centered(layout.seq_stop, "STOP", 0xffffff, 2);
    scene.fill_rect(layout.seq_clear, 0x3c3836);
    scene.text_centered(layout.seq_clear, "CLEAR", 0xffffff, 2);
    scene.fill_rect(
        layout.seq_to_pad,
        if model.seq_to_pad_armed {
            0xd79921
        } else {
            0x458588
        },
    );
    scene.text_centered(layout.seq_to_pad, ">PAD", 0xffffff, 2);
    scene.fill_rect(layout.seq_all_off, 0x665c54);
    scene.text_centered(layout.seq_all_off, "ALL OFF", 0xffffff, 2);
    scene.fill_rect(layout.seq_bpm_down, 0x282828);
    scene.text_centered(layout.seq_bpm_down, "- BPM", 0xffffff, 2);
    scene.fill_rect(layout.seq_bpm_up, 0x282828);
    scene.text_centered(layout.seq_bpm_up, "+ BPM", 0xffffff, 2);
    scene.fill_rect(layout.seq_qnt, model.clip_quantize.color());
    scene.text_centered(layout.seq_qnt, model.clip_quantize.label(), 0xffffff, 2);

    if grid_offer {
        scene.fill_rect(layout.seq_grid_mode, 0x458588);
        scene.text_centered(layout.seq_grid_mode, "GRID", 0xffffff, 2);
    }

    for (i, source) in crate::seq::SeqRecordSource::ALL.iter().enumerate() {
        let cell = layout.seq_rec_source_seg(i);
        let on = model.seq.record_source == *source;
        let bg = if on { source.color() } else { 0x3c3836 };
        scene.fill_rect(cell, bg);
        scene.text_centered(cell, source.label(), 0xffffff, 2);
    }

    if model.seq_to_pad_armed {
        scene.text_scaled(520, HUD_H + 42, "tap a PAD slot", 0xfabd2f, 1);
    } else if grid_offer {
        scene.text_scaled(340, HUD_H + 42, "GRID edits backbone drums", 0x83a598, 1);
    } else {
        scene.text_scaled(520, HUD_H + 42, ">PAD assigns loop", 0x83a598, 1);
    }

    scene.text(
        12,
        HUD_H + layout.content.h - 18,
        "REC locks loop · overdub · DRUMS|VOICE|BOTH filters capture",
        0x83a598,
    );
}

fn seq_drum_abbrev(model: DrumModel) -> &'static str {
    match model {
        DrumModel::Kick => "KK",
        DrumModel::Snare => "SN",
        DrumModel::Clap => "CL",
        DrumModel::HatClosed => "HC",
        DrumModel::HatOpen => "HO",
        DrumModel::TomLo => "T1",
        DrumModel::TomMid => "T2",
        DrumModel::Rim => "RM",
        DrumModel::KickTight => "KT",
        DrumModel::Rimshot => "RS",
        DrumModel::Shaker => "SH",
        DrumModel::HatPedal => "HP",
        DrumModel::TomHi => "T3",
        DrumModel::Cowbell => "CB",
        DrumModel::Clave => "CV",
        DrumModel::Ride => "RD",
    }
}

fn draw_seq_backbone_grid_page(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let page = layout.seq_backbone_grid_page();
    scene.fill_rect(page, 0x101010);

    scene.text(page.x + 10, page.y + 14, "BACKBONE GRID", 0xfabd2f);

    let exit = layout.seq_backbone_grid_exit();
    scene.fill_rect(exit, 0x689d6a);
    scene.text_centered(exit, "DONE → SEQ", 0xffffff, 2);

    let seq = &model.seq;
    let (play_label, play_bg) = seq.play_label();
    let transport = layout.seq_backbone_grid_transport();
    scene.fill_rect(transport, play_bg);
    scene.text_centered(transport, play_label, 0xffffff, 2);

    scene.text_scaled(
        page.x + 10,
        page.y + page.h - 14,
        "16 drums × 16 steps · PLAY/STOP · DONE or ← BACK returns to SEQ",
        0x665c54,
        1,
    );

    let grid = layout.seq_backbone_grid();
    let profile = &model.controller_profile;

    for step in 0..BACKBONE_GRID_STEPS {
        let cell = layout.seq_backbone_grid_cell(step, 0);
        if step % 4 == 0 {
            scene.text_scaled(
                cell.x + 1,
                grid.y + 1,
                &format!("{}", step + 1),
                0x665c54,
                1,
            );
        }
    }

    for row in 0..model.seq.backbone_grid_row_models().len() {
        let note = crate::seq::backbone_grid_midi_for_row(row, profile);
        let voice = drum_model_for_note(note);
        let row_top = layout.seq_backbone_grid_cell(0, row);
        let pad = phrases::pad_label(row);
        let label = format!("{} {}", pad, seq_drum_abbrev(voice));
        scene.text_scaled(
            grid.x + 2,
            row_top.y + (row_top.h / 2) - 4,
            &label,
            0x83a598,
            1,
        );
        for step in 0..BACKBONE_GRID_STEPS {
            let cell = layout.seq_backbone_grid_cell(step, row);
            let on = model
                .seq
                .backbone_grid_cell_on(step, row, profile);
            let beat = step % 4 == 0;
            let bg = if on {
                0x98971a
            } else if beat {
                0x2a2a28
            } else {
                0x1d2021
            };
            let draw = crate::layout::Rect {
                x: cell.x,
                y: cell.y,
                w: cell.w.saturating_sub(1).max(1),
                h: cell.h.saturating_sub(1).max(1),
            };
            scene.fill_rect(draw, bg);
            if on && draw.w > 3 && draw.h > 3 {
                scene.fill(
                    draw.x as f32 + 1.0,
                    draw.y as f32 + 1.0,
                    (draw.w - 2) as f32,
                    (draw.h - 2) as f32,
                    0xb8bb26,
                );
            }
        }
    }
}

fn draw_presets(scene: &mut Scene, model: &NativeModel) {
    for index in 0..8 {
        let cell = model.layout.preset_cell(index);
        let selected = index == model.preset_selected;
        let color = if selected {
            0x5a3060
        } else if model.preset_occupied[index] {
            0x458588
        } else {
            0x3c3836
        };
        scene.fill_rect(cell, color);
        scene.text(
            cell.x + 16,
            cell.y + cell.h / 2 - 4,
            &format!("SLOT {}", index + 1),
            0xfbf1c7,
        );
    }
    scene.fill_rect(model.layout.preset_save, 0x689d6a);
    scene.text(
        model.layout.preset_save.x + 48,
        model.layout.preset_save.y + 24,
        "SAVE",
        0xffffff,
    );
    scene.fill_rect(model.layout.preset_load, 0x458588);
    scene.text(
        model.layout.preset_load.x + 48,
        model.layout.preset_load.y + 24,
        "LOAD",
        0xffffff,
    );
    scene.fill_rect(model.layout.preset_delete, 0x9d0006);
    scene.text(
        model.layout.preset_delete.x + 36,
        model.layout.preset_delete.y + 24,
        "DELETE",
        0xffffff,
    );
    scene.fill_rect(model.layout.preset_factory, 0x504945);
    scene.text(
        model.layout.preset_factory.x + 28,
        model.layout.preset_factory.y + 24,
        "FACTORY RESET",
        0xffffff,
    );
}

fn library_btn_label(index: usize, lib: &crate::library::LibraryState) -> &'static str {
    match index {
        0 if lib.previewing() => "STOP",
        0 => "PREVIEW",
        1 if lib.copy_cancelling() => "CANCELLING",
        1 if lib.copy_running() => "CANCEL",
        1 => "COPY ALL",
        2 => "SORT",
        3 if lib.ejecting() => "EJECTING",
        3 if lib.eject_armed() => "CANCEL+EJECT",
        3 => "EJECT",
        4 => lib.source_short(),
        5 => "COPY",
        6 => "LOAD RAM",
        7 => {
            if lib.source == crate::library::LibrarySource::Usb {
                "DEL—"
            } else if lib.delete_armed {
                "DEL?"
            } else {
                "DEL"
            }
        }
        _ => "",
    }
}

/// Greyed out: tapping does nothing useful right now.
fn library_btn_disabled(index: usize, lib: &crate::library::LibraryState) -> bool {
    match index {
        1 => lib.copy_cancelling(),
        3 => lib.ejecting() || !pidi_tracks::usb_is_mounted(&lib.usb),
        5 => lib.copy_running() || lib.source != crate::library::LibrarySource::Usb,
        _ => false,
    }
}

fn library_btn_color(index: usize, flash: u8, lib: &crate::library::LibraryState) -> u32 {
    if library_btn_disabled(index, lib) {
        return 0x32302f;
    }
    let base: u32 = match index {
        0 if lib.previewing() => 0xaf3a03,
        0 => 0x3a5040,
        1 if lib.copy_running() => 0xd65d0e,
        1 => 0x689d6a,
        2 => 0x458588,
        3 if lib.eject_armed() => 0xb57614,
        3 => 0x3d4f6a,
        4 => 0x3d4f6a,
        5 => 0x689d6a,
        6 => 0x458588,
        7 => {
            if lib.delete_armed && lib.source == crate::library::LibrarySource::Local {
                0xcc241d
            } else {
                0x9d0006
            }
        }
        _ => 0x282838,
    };
    if flash > 0 {
        base.saturating_add(0x202020)
    } else {
        base
    }
}

fn library_status_color(status: crate::library::RowStatus) -> u32 {
    use crate::library::RowStatus;
    match status {
        RowStatus::InLib => 0x8ec07c,
        RowStatus::Copying(_) => 0xfabd2f,
        RowStatus::Queued => 0xa89984,
        RowStatus::Failed | RowStatus::NoSpace => 0xfb4934,
        RowStatus::None => 0xa89984,
    }
}

/// What one page puts in the shared browser.
struct BrowserView<'a> {
    layout: crate::browser::BrowserLayout,
    /// `None`: the page draws the title area itself (LIBRARY copy banner).
    title: Option<(String, u32)>,
    bar_button: Option<String>,
    columns: &'a [crate::browser::Column],
    len: usize,
    selected: usize,
    empty: &'a str,
}

/// Shared list browser: title bar with `x/y`, column header, a full page of
/// rows and chunky UP / DOWN buttons. `cells` gives each column's text and
/// colour for an item; `fill` its row colour.
fn draw_browser(
    scene: &mut Scene,
    view: &BrowserView,
    cells: impl Fn(usize) -> Vec<(String, u32)>,
    fill: impl Fn(usize, bool) -> u32,
) {
    use crate::browser::{self, Align};
    let b = view.layout;
    scene.fill_rect(b.rect, 0x1c1c28);
    scene.fill_rect(b.top_bar(), 0x24242e);
    if let Some((title, color)) = &view.title {
        text_in(scene, b.title(view.bar_button.is_some()), title, *color, 2);
    }
    if let Some(label) = &view.bar_button {
        let r = b.bar_button();
        scene.fill_rect(r, 0x3d4f6a);
        scene.text_centered(r, label, 0xffffff, 2);
    }
    let rows = b.rows();
    text_right(
        scene,
        b.page_label(),
        &browser::page_label(view.selected, rows, view.len),
        0xd5c4a1,
        2,
    );
    let draw_cell = |scene: &mut Scene, rect: Rect, col: &browser::Column, s: &str, color: u32| {
        match col.align {
            Align::Left => text_in(scene, rect, s, color, 2),
            Align::Right => text_right(scene, rect, s, color, 2),
        }
    };
    let header = b.header();
    for (rect, col) in b.columns(header, view.columns).into_iter().zip(view.columns) {
        draw_cell(scene, rect, col, col.title, 0x928374);
    }
    let start = browser::page_start(view.selected, rows);
    for row in 0..rows {
        let idx = start + row;
        let cell = b.row(row);
        if idx >= view.len {
            scene.fill_rect(cell, 0x14141c);
            if row == 0 && view.len == 0 {
                text_in(scene, cell, view.empty, 0x928374, 2);
            }
            continue;
        }
        let selected = idx == view.selected;
        scene.fill_rect(cell, fill(idx, selected));
        let texts = cells(idx);
        for ((rect, col), (text, color)) in b
            .columns(cell, view.columns)
            .into_iter()
            .zip(view.columns)
            .zip(texts)
        {
            if !text.is_empty() {
                draw_cell(scene, rect, col, &text, color);
            }
        }
    }
    let can_up = view.selected > 0 && view.len > 0;
    let can_down = view.selected + 1 < view.len;
    for (rect, label, live) in [(b.up(), "UP", can_up), (b.down(), "DOWN", can_down)] {
        scene.fill_rect(rect, if live { 0x3d4f6a } else { 0x24242e });
        scene.text_centered(rect, label, if live { 0xffffff } else { 0x665c54 }, 2);
    }
}

fn browser_fill(selected: bool) -> u32 {
    if selected {
        0x458588
    } else {
        0x282838
    }
}

fn draw_library(scene: &mut Scene, model: &NativeModel) {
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
    draw_browser(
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
        draw_library_transfer(scene, model, &view);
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

/// Copy / eject progress in the browser's title bar.
fn draw_library_transfer(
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

fn lighten(color: u32, amount: u32) -> u32 {
    let ch = |shift: u32| (((color >> shift) & 0xff) + amount).min(0xff) << shift;
    ch(16) | ch(8) | ch(0)
}

/// Left-aligned single line, vertically centred, clipped to `rect`.
fn text_in(scene: &mut Scene, rect: Rect, s: &str, color: u32, scale: i32) {
    scene.text_cell(rect, s, color, scale, TextAlign::Left);
}

fn text_right(scene: &mut Scene, rect: Rect, s: &str, color: u32, scale: i32) {
    scene.text_cell(rect, s, color, scale, TextAlign::Right);
}

fn draw_dj(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let status = &model.status.dj;
    if let Some(deck) = model.dj.picker {
        draw_dj_picker(scene, model, deck as usize);
    } else {
        for deck in 0..2 {
            draw_dj_deck(scene, model, deck);
        }
        for index in 0..Layout::DJ_SLIDER_COUNT {
            let value = model.dj.shown_slider(status, index);
            let label = crate::dj::slider_label(index, value);
            let (color, bipolar) = match jambox_core::DJ_KNOB_PARAMS[index] {
                jambox_core::DjParam::Crossfader => (0x98971a, Some(0.5)),
                jambox_core::DjParam::Master => (0x98971a, None),
                jambox_core::DjParam::Level(d) => (crate::dj::deck_color(d as usize), None),
                jambox_core::DjParam::Filter(d) | jambox_core::DjParam::Tempo(d) => {
                    (crate::dj::deck_color(d as usize), Some(0.5))
                }
            };
            draw_row_slider(
                scene,
                layout.dj_slider(index),
                &label,
                value.clamp(0.0, 1.0),
                color,
                bipolar,
            );
        }
    }
    for index in 0..8 {
        let Some((deck, button)) = jambox_core::dj_grid_cell(index) else {
            continue;
        };
        let deck = deck as usize;
        let st = &status.decks[deck];
        let cell = layout.dj_pad_cell(index);
        let base = match button {
            jambox_core::DjButton::Play if st.playing => 0x689d6a,
            jambox_core::DjButton::Play => 0x3a5040,
            jambox_core::DjButton::Cue | jambox_core::DjButton::Sync if st.loop_active => 0x7c6f64,
            jambox_core::DjButton::Cue => 0x504945,
            jambox_core::DjButton::Sync if st.synced => 0x076678,
            jambox_core::DjButton::Sync => 0x3c3836,
            jambox_core::DjButton::Loop if st.loop_capturing => 0xd79921,
            jambox_core::DjButton::Loop if st.loop_active => 0xb57614,
            jambox_core::DjButton::Loop => 0x3c3836,
        };
        let browse = model
            .dj
            .picker
            .and_then(|_| crate::dj::BrowseAction::for_cell(index));
        let (base, strip, label) = match (browse, model.dj.picker) {
            (Some(action), Some(target)) => {
                let target = target as usize;
                let base = match action {
                    crate::dj::BrowseAction::Load => crate::dj::deck_color(target),
                    crate::dj::BrowseAction::Preview if model.library.previewing() => 0xd79921,
                    crate::dj::BrowseAction::Cancel => 0x7c3a32,
                    crate::dj::BrowseAction::Preview | crate::dj::BrowseAction::Sort => 0x504945,
                    _ => 0x3d4f6a,
                };
                let label = action.label(target, model.library.previewing());
                (base, crate::dj::deck_color(target), label)
            }
            _ => (
                base,
                crate::dj::deck_color(deck),
                crate::dj::pad_label(st, deck, button),
            ),
        };
        let lit = model.dj.pad_flash[index] > 0 || model.dj.pad_held[index];
        scene.fill_rect(cell, if lit { lighten(base, 0x30) } else { base });
        scene.fill_rect(
            Rect {
                h: 4,
                ..cell
            },
            strip,
        );
        scene.text_centered(cell, &label, 0xffffff, 2);
    }
}

const DJ_SCRUB_NEEDLE: u32 = 0x8ec07c;

fn draw_dj_deck(scene: &mut Scene, model: &NativeModel, deck: usize) {
    let layout = model.layout;
    let st = &model.status.dj.decks[deck];
    let info = model.dj.deck_info(deck);
    let color = crate::dj::deck_color(deck);
    scene.fill_rect(layout.dj_deck_strip(deck), 0x1c1c28);

    let load = layout.dj_load_btn(deck);
    let load_fill = if model.dj.load_pending(deck) {
        lighten(color, 0x30)
    } else {
        color
    };
    scene.fill_rect(load, load_fill);
    let letter = crate::dj::deck_letter(deck).to_string();
    scene.text_centered(
        Rect {
            h: 48,
            ..load
        },
        &letter,
        0xffffff,
        4,
    );
    scene.text_centered(
        Rect {
            y: load.y + 50,
            h: load.h - 52,
            ..load
        },
        "LOAD",
        0xffffff,
        2,
    );

    let (title, title_color) = match info {
        Some(i) if i.loading => (format!("LOADING {}", i.title), 0xfabd2f),
        Some(i) if !i.error.is_empty() => (format!("ERROR {}", i.error), 0xfb4934),
        Some(i) if st.loaded && !i.title.is_empty() => (i.title.clone(), 0xfbf1c7),
        _ if st.loaded => ("(untitled)".to_string(), 0xfbf1c7),
        _ => ("EMPTY: TAP LOAD".to_string(), 0x928374),
    };
    text_in(scene, layout.dj_title_rect(deck), &title, title_color, 2);
    let loading = info.is_some_and(|i| i.loading);
    let bpm = if loading || (st.loaded && st.bpm <= 0.0) {
        // Still analysing, or analysis found no pulse: never a made-up number.
        "-- BPM".to_string()
    } else if !st.loaded {
        String::new()
    } else if st.track_bpm > 0.0 {
        // Playing tempo, then the track's own: "120.0 (107.0)".
        format!("{:.1} ({:.1})", st.bpm, st.track_bpm)
    } else {
        format!("{:.1} BPM", st.bpm)
    };
    let live_color = if st.synced { 0x83a598 } else { 0xebdbb2 };
    if !bpm.is_empty() {
        text_right(scene, layout.dj_bpm_rect(deck), &bpm, live_color, 2);
    }
    if st.loaded {
        let pct = crate::dj::tempo_slider_index(deck)
            .map(|index| model.dj.shown_slider(&model.status.dj, index))
            .map(|unit| (jambox_core::tempo_ratio_unclamped(unit as f64) - 1.0) * 100.0)
            .unwrap_or(0.0);
        let color = if pct.abs() < 0.05 && !st.synced {
            0x928374
        } else {
            live_color
        };
        text_right(scene, layout.dj_tempo_rect(deck), &format!("{pct:+.1}%"), color, 2);
    }

    let wave = layout.dj_overview_rect(deck);
    scene.fill_rect(wave, 0x14141c);
    let dur = st.duration_sec.max(info.map(|i| i.duration_sec).unwrap_or(0.0));
    let x_of = |sec: f32| -> i32 {
        if dur <= 0.0 {
            wave.x
        } else {
            wave.x + ((sec / dur).clamp(0.0, 1.0) * (wave.w - 1) as f32) as i32
        }
    };
    if st.loop_active && st.loop_end_sec > st.loop_start_sec {
        let x0 = x_of(st.loop_start_sec);
        let x1 = x_of(st.loop_end_sec).max(x0 + 2);
        scene.fill_rect(
            Rect {
                x: x0,
                y: wave.y,
                w: x1 - x0,
                h: wave.h,
            },
            0x3c3020,
        );
    }
    let shown_sec = model.dj.shown_position(&model.status.dj, deck) * dur;
    let scrub_sec = model.dj.scrub_target(deck).map(|pos| pos * dur);
    let play_x = x_of(shown_sec);
    if let Some(overview) = info.map(|i| &i.overview).filter(|o| !o.is_empty()) {
        let mid = wave.y + wave.h / 2;
        let mut x = 0;
        while x < wave.w {
            let bin = (x as usize * overview.len()) / wave.w.max(1) as usize;
            let v = overview[bin.min(overview.len() - 1)] as i32;
            let h = (v * (wave.h - 2) / 255).max(1);
            let past = wave.x + x < play_x;
            scene.fill_rect(
                Rect {
                    x: wave.x + x,
                    y: mid - h / 2,
                    w: 2,
                    h,
                },
                if past { color } else { 0x665c54 },
            );
            x += 2;
        }
    }
    if st.loaded {
        let cue_x = x_of(st.cue_sec);
        scene.fill_rect(
            Rect {
                x: cue_x,
                y: wave.y,
                w: 2,
                h: wave.h,
            },
            0xfabd2f,
        );
        scene.fill_rect(
            Rect {
                x: play_x.min(wave.x + wave.w - 2),
                y: wave.y,
                w: 2,
                h: wave.h,
            },
            0xffffff,
        );
        if let Some(sec) = scrub_sec {
            scene.fill_rect(
                Rect {
                    x: x_of(sec).saturating_sub(1).clamp(wave.x, wave.x + wave.w - 4),
                    y: wave.y,
                    w: 4,
                    h: wave.h,
                },
                DJ_SCRUB_NEEDLE,
            );
        }
    }

    let beat_now = if st.loaded && st.bpm > 0.0 {
        Some((st.beat.floor() as i64).rem_euclid(4) as usize)
    } else {
        None
    };
    for beat in 0..4 {
        let fill = match beat_now {
            Some(b) if b == beat && beat == 0 => lighten(color, 0x40),
            Some(b) if b == beat => color,
            _ => 0x303040,
        };
        scene.fill_rect(layout.dj_beat_cell(deck, beat), fill);
    }
    if st.loaded {
        if let Some(sec) = scrub_sec {
            let time = format!(
                "SEEK {}/{}",
                crate::dj::clock(sec),
                crate::dj::clock(dur)
            );
            text_in(scene, layout.dj_time_rect(deck), &time, DJ_SCRUB_NEEDLE, 2);
        } else {
            let mut time = format!(
                "{}/{}",
                crate::dj::clock(shown_sec),
                crate::dj::clock(dur)
            );
            if st.cue_sec > 0.0 {
                time.push_str(&format!("  CUE {}", crate::dj::clock(st.cue_sec)));
            }
            text_in(scene, layout.dj_time_rect(deck), &time, 0xebdbb2, 2);
        }
    }

    let chip = layout.dj_loop_chip(deck);
    let length = if st.loop_active {
        crate::dj::loop_length_label(st)
    } else {
        jambox_core::loop_label(model.dj.loop_base(&model.status.dj, deck)).to_string()
    };
    let chip_fill = if st.loop_capturing {
        0xd79921
    } else if st.loop_active {
        0xb57614
    } else {
        0x303040
    };
    scene.fill_rect(chip, chip_fill);
    let chip_label = format!("LOOP {length}");
    scene.text_centered(chip, &chip_label, 0xffffff, 2);
}

/// Which deck already has this track, for the picker's DECK column.
const DJ_DECK_COL: crate::browser::Column = crate::browser::Column::new(
    "DECK",
    crate::browser::ColWidth::Fixed(64),
    crate::browser::Align::Right,
);

fn draw_dj_picker(scene: &mut Scene, model: &NativeModel, deck: usize) {
    use crate::browser::{ARTIST, LENGTH, TITLE};
    let lib = &model.library;
    let other = crate::dj::deck_letter(1 - deck.min(1));
    let view = BrowserView {
        layout: model.layout.dj_browser(),
        title: Some((
            format!(
                "LOAD DECK {}  {} TRACKS",
                crate::dj::deck_letter(deck),
                lib.entries.len()
            ),
            crate::dj::deck_color(deck) | 0x404040,
        )),
        bar_button: Some(format!("TO DECK {other}")),
        columns: &[ARTIST, TITLE, LENGTH, DJ_DECK_COL],
        len: lib.entries.len(),
        selected: lib.selected,
        empty: "No tracks yet: copy some in LIBRARY",
    };
    let loaded: [String; 2] = [0, 1].map(|d| {
        model
            .dj
            .deck_info(d)
            .map(|i| i.path.clone())
            .unwrap_or_default()
    });
    let on_deck = |idx: usize| {
        let path = lib.entries[idx].path.to_string_lossy();
        let on: Vec<char> = (0..2)
            .filter(|&d| !loaded[d].is_empty() && loaded[d] == path)
            .map(crate::dj::deck_letter)
            .collect();
        match on.as_slice() {
            [] => String::new(),
            [d] => format!("ON {d}"),
            _ => "A+B".into(),
        }
    };
    draw_browser(
        scene,
        &view,
        |idx| {
            let (artist, title, length) = lib.row_columns(idx);
            vec![
                (artist, 0xd5c4a1),
                (title, 0xfbf1c7),
                (length, 0xd5c4a1),
                (on_deck(idx), 0x8ec07c),
            ]
        },
        |_, selected| browser_fill(selected),
    );
}

const SONG_NAME: crate::browser::Column = crate::browser::Column::new(
    "NAME",
    crate::browser::ColWidth::Flex,
    crate::browser::Align::Left,
);
const SONG_BPM: crate::browser::Column = crate::browser::Column::new(
    "BPM",
    crate::browser::ColWidth::Fixed(64),
    crate::browser::Align::Right,
);

fn draw_songs(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let view = BrowserView {
        layout: layout.song_browser(),
        title: Some((format!("SONGS  {} FILES", model.song_files.len()), 0xfbf1c7)),
        bar_button: None,
        columns: &[SONG_NAME, SONG_BPM],
        len: model.song_files.len(),
        selected: model.song_selected,
        empty: "No songs yet: SAVE SEQ or add .mid files",
    };
    draw_browser(
        scene,
        &view,
        |idx| {
            let name = model.song_files[idx]
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("?")
                .to_string();
            let bpm = model
                .song_bpms
                .get(idx)
                .copied()
                .flatten()
                .map(|b| format!("{b:.0}"))
                .unwrap_or_default();
            vec![(name, 0xfbf1c7), (bpm, 0xd5c4a1)]
        },
        |_, selected| browser_fill(selected),
    );
    scene.fill_rect(
        layout.song_play,
        if model.song_playing {
            0x689d6a
        } else {
            0x3a5040
        },
    );
    scene.text_centered(layout.song_play, "PLAY", 0xffffff, 2);
    scene.fill_rect(layout.song_stop, 0x3c3836);
    scene.text_centered(layout.song_stop, "STOP", 0xffffff, 2);
    scene.fill_rect(
        layout.song_loop,
        if model.song_loop { 0x458588 } else { 0x282838 },
    );
    scene.text_centered(layout.song_loop, "LOOP", 0xffffff, 2);
    scene.fill_rect(layout.song_delete, 0x9d0006);
    scene.text_centered(layout.song_delete, "DEL", 0xffffff, 2);
    scene.fill_rect(layout.song_bpm_down, 0x282838);
    scene.text_centered(layout.song_bpm_down, "BPM-", 0xffffff, 2);
    scene.fill_rect(layout.song_bpm_up, 0x282838);
    scene.text_centered(layout.song_bpm_up, "BPM+", 0xffffff, 2);
    scene.fill_rect(
        layout.song_viz,
        if model.song_viz_open {
            0x689d6a
        } else {
            0x3d4f6a
        },
    );
    scene.text_centered(layout.song_viz, "VIZ", 0xffffff, 2);
    scene.fill_rect(layout.song_save_seq, 0x458588);
    scene.text_centered(layout.song_save_seq, "SAVE SEQ", 0xffffff, 2);
    scene.fill_rect(layout.song_out, model.song_out.color());
    scene.text_centered(layout.song_out, model.song_out.short_label(), 0xffffff, 2);
}

fn draw_song_viz(scene: &mut Scene, model: &NativeModel) {
    scene.clear = 0x07080f;
    scene.fill(0.0, 0.0, SCREEN_W as f32, SCREEN_H as f32, 0x07080f);

    let title = Layout::song_viz_title();
    let name = if model.song_viz_name().is_empty() {
        "midi"
    } else {
        model.song_viz_name()
    };
    let name = clip_text(name, title.w - 8, 1);
    scene.text(title.x + 4, title.y + 16, &name, 0xfbf1c7);

    scene.fill_rect(
        Layout::song_viz_play(),
        if model.song_playing {
            0x689d6a
        } else {
            0x3a5040
        },
    );
    scene.text_centered(Layout::song_viz_play(), "PLAY", 0xffffff, 2);
    scene.fill_rect(Layout::song_viz_stop(), 0x3c3836);
    scene.text_centered(Layout::song_viz_stop(), "STOP", 0xffffff, 2);
    scene.fill_rect(Layout::song_viz_close(), 0x9d0006);
    scene.text_centered(Layout::song_viz_close(), "CLOSE", 0xffffff, 2);

    let notes = model.song_viz_notes();
    let length = model.song_viz_length().max(1);
    let playhead = model.song_playhead_tick();
    draw_song_overview(scene, notes, length, playhead, model.song_loop);
    draw_song_fall(
        scene,
        notes,
        length,
        playhead,
        model.song_playing,
        model.song_loop,
    );
}

fn draw_song_overview(
    scene: &mut Scene,
    notes: &[song_viz::VizNote],
    length: u32,
    playhead: u32,
    looping: bool,
) {
    let bar = Layout::song_viz_overview();
    scene.fill_rect(bar, 0x12141f);
    if notes.is_empty() {
        return;
    }
    let pitched: Vec<&song_viz::VizNote> = song_viz::pitched_notes(notes).collect();
    let drums: Vec<&song_viz::VizNote> = notes.iter().filter(|n| n.is_drum()).collect();
    let w = bar.w.max(1) as f32;
    let split = if drums.is_empty() {
        bar.h as f32
    } else {
        (bar.h as f32 * 0.62).max(8.0)
    };
    if !pitched.is_empty() {
        let (lo, hi) = song_viz::pitched_range(notes);
        let span = (hi - lo).max(1) as f32;
        for note in pitched {
            let x0 = bar.x as f32 + (note.start as f32 / length as f32) * w;
            let x1 = bar.x as f32 + (note.end.min(length) as f32 / length as f32) * w;
            let y = bar.y as f32
                + (1.0 - (note.note.saturating_sub(lo) as f32 + 0.5) / span) * (split - 1.0);
            scene.fill(
                x0,
                y,
                (x1 - x0).max(1.0),
                1.5,
                song_viz::note_color(note, false),
            );
        }
    }
    if !drums.is_empty() {
        let pitches = song_viz::drum_pitches(notes);
        let n = pitches.len().max(1) as f32;
        let band_y = bar.y as f32 + split;
        let band_h = (bar.h as f32 - split).max(3.0);
        for note in drums {
            let Some(idx) = pitches.iter().position(|&p| p == note.note) else {
                continue;
            };
            let x0 = bar.x as f32 + (note.start as f32 / length as f32) * w;
            let x1 = bar.x as f32 + (note.end.min(length) as f32 / length as f32) * w;
            let y = band_y + (idx as f32 + 0.2) / n * band_h;
            scene.fill(x0, y, (x1 - x0).max(1.0), 1.5, 0xd79921);
        }
    }
    draw_song_overview_window(scene, bar, playhead, length, looping);
}

fn draw_song_overview_window(
    scene: &mut Scene,
    bar: crate::layout::Rect,
    playhead: u32,
    length: u32,
    looping: bool,
) {
    const FRAME: u32 = 0xfbf1c7;
    for (start, end) in song_viz::overview_window(playhead, length, looping) {
        if end <= start {
            continue;
        }
        let (x0, x1) = song_viz::overview_span_x(start, end, length, bar);
        let y = bar.y as f32;
        let h = bar.h as f32;
        let w = (x1 - x0).max(3.0);
        scene.fill(x0, y, w, 2.0, FRAME);
        scene.fill(x0, y + h - 2.0, w, 2.0, FRAME);
        scene.fill(x0, y, 2.0, h, FRAME);
        scene.fill(x1 - 2.0, y, 2.0, h, FRAME);
    }
}

fn draw_song_fall(
    scene: &mut Scene,
    notes: &[song_viz::VizNote],
    length: u32,
    playhead: u32,
    playing: bool,
    looping: bool,
) {
    let drums = song_viz::drum_pitches(notes);
    let n_drums = drums.len();
    let fall = Layout::song_viz_fall(n_drums);
    let piano = Layout::song_viz_piano(n_drums);
    let drum_lane = Layout::song_viz_drums(n_drums);
    let drum_pads = Layout::song_viz_drum_pads(n_drums);
    let (lo, hi) = song_viz::pitched_range(notes);
    let hit_y = piano.y as f32;
    let ppt = song_viz::fall_pixels_per_tick(fall);
    let ahead = song_viz::fall_ahead_ticks();
    let win_hi = playhead.saturating_add(ahead);

    scene.fill_rect(fall, 0x0c0e18);
    if n_drums > 0 {
        scene.fill_rect(drum_lane, 0x101218);
    }
    if notes.is_empty() {
        scene.text_centered(fall, "no notes in this file", 0x7c6f64, 2);
        return;
    }

    // Piano: white keys first, then black.
    for n in lo..=hi {
        if song_viz::key_is_black(n) {
            continue;
        }
        let key = song_viz::white_key_rect(n, lo, hi, piano);
        let sounding = notes.iter().find(|note| {
            playing && !note.is_drum() && note.note == n && note.sounding_at(playhead)
        });
        scene.fill_rect(
            key,
            sounding
                .map(|note| song_viz::note_color(note, true))
                .unwrap_or(0xe8e0d0),
        );
        scene.fill(
            key.x as f32,
            (key.y + key.h - 2) as f32,
            key.w as f32,
            2.0,
            0xc0b8a8,
        );
        // Lane guide into the fall field.
        scene.fill(
            key.x as f32 + key.w as f32 - 1.0,
            fall.y as f32,
            1.0,
            fall.h as f32,
            0x161820,
        );
    }
    for n in lo..=hi {
        let Some(key) = song_viz::black_key_rect(n, lo, hi, piano) else {
            continue;
        };
        let sounding = notes.iter().find(|note| {
            playing && !note.is_drum() && note.note == n && note.sounding_at(playhead)
        });
        scene.fill_rect(
            key,
            sounding
                .map(|note| song_viz::note_color(note, true))
                .unwrap_or(0x1d2021),
        );
    }

    for (i, pitch) in drums.iter().enumerate() {
        let col = song_viz::drum_column(i, n_drums, drum_lane);
        let pad = song_viz::drum_column(i, n_drums, drum_pads);
        let lit = playing
            && notes
                .iter()
                .any(|n| n.is_drum() && n.note == *pitch && n.sounding_at(playhead));
        scene.fill(
            col.x as f32 + col.w as f32 - 1.0,
            col.y as f32,
            1.0,
            col.h as f32,
            0x1a1c24,
        );
        scene.fill_rect(pad, if lit { 0xfe8019 } else { 0x282838 });
        scene.text_centered(pad, song_viz::drum_label(*pitch), 0xfbf1c7, 2);
    }

    let draw_note = |scene: &mut Scene, note: &song_viz::VizNote, start: i64, end: i64| {
        if end <= playhead as i64 || start >= win_hi as i64 {
            if !(playing && note.sounding_at(playhead) && start <= playhead as i64) {
                return;
            }
        }
        let y_attack = song_viz::tick_y(start, playhead as i64, hit_y, ppt);
        let y_release = song_viz::tick_y(end, playhead as i64, hit_y, ppt);
        let top = y_release.min(y_attack).max(fall.y as f32);
        let bot = y_release.max(y_attack).min(hit_y);
        let nh = bot - top;
        if nh < 1.5 {
            return;
        }
        let color = song_viz::note_color(note, false);
        if note.is_drum() {
            let Some(idx) = drums.iter().position(|&p| p == note.note) else {
                return;
            };
            let col = song_viz::drum_column(idx, n_drums, drum_lane);
            let x = col.x as f32 + 2.0;
            let nw = (col.w as f32 - 4.0).max(4.0);
            scene.fill(x, top, nw, nh, color);
            return;
        }
        if note.note < lo || note.note > hi {
            return;
        }
        let (x, nw) = if song_viz::key_is_black(note.note) {
            let Some(key) = song_viz::black_key_rect(note.note, lo, hi, piano) else {
                return;
            };
            (key.x as f32, key.w as f32)
        } else {
            let key = song_viz::white_key_rect(note.note, lo, hi, piano);
            (key.x as f32 + 1.0, (key.w as f32 - 2.0).max(3.0))
        };
        scene.fill(x, top, nw, nh, color);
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
        }
    }

    if !playing {
        scene.text(fall.x + 12, fall.y + 12, "press PLAY", 0x7c6f64);
    }
}

/// Horizontal DAW roll — kept for SEQ / clip editing. Songs playback uses falling notes.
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

/// Horizontal DAW roll — time on X, pitch on Y, keyboard gutter on the left.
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

fn midi_connected_names(connected: &str) -> Vec<&str> {
    connected
        .split(" | ")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

fn map_port_is_live(connected: &str, name: &str) -> bool {
    midi_connected_names(connected).iter().any(|n| *n == name)
}

fn map_port_button_label(filter: &str, connected: &str, kind: &str) -> String {
    if filter.trim().is_empty() {
        let n = midi_connected_names(connected).len();
        if kind == "IN" {
            return if n > 1 {
                format!("IN: ALL ({n})")
            } else if n == 1 {
                "IN: ALL".into()
            } else {
                "IN: ALL".into()
            };
        }
        if connected.is_empty() {
            return format!("{kind}: AUTO");
        }
    }
    if !connected.is_empty() {
        if let Some(first) = midi_connected_names(connected).first() {
            return format!("{kind}: {}", midi_core::short_port_label(first));
        }
    }
    if filter.trim().is_empty() {
        format!("{kind}: AUTO")
    } else {
        format!("{kind}: {}", midi_core::short_port_label(filter))
    }
}

fn draw_map_port_rows(
    scene: &mut Scene,
    names: &[String],
    filter: &str,
    connected: &str,
    row: impl Fn(usize) -> crate::layout::Rect,
) {
    let filter_lc = filter.trim().to_ascii_lowercase();
    for (index, name) in names
        .iter()
        .take(crate::layout::Layout::MAP_PORT_ROWS)
        .enumerate()
    {
        let rect = row(index);
        let name_lc = name.to_ascii_lowercase();
        let selected = if filter_lc.is_empty() {
            !midi_core::is_virtual_port_name(name)
        } else {
            name_lc.contains(&filter_lc)
        };
        let live = map_port_is_live(connected, name);
        let color = if live {
            0x689d6a
        } else if selected {
            0x458588
        } else if midi_core::is_virtual_port_name(name) {
            0x3c3836
        } else {
            0x504945
        };
        scene.fill_rect(rect, color);
        scene.text_cell(
            Rect {
                x: rect.x + 4,
                y: rect.y + 4,
                w: rect.w - 8,
                h: rect.h - 8,
            },
            midi_core::short_port_label(name),
            0xffffff,
            2,
            TextAlign::Left,
        );
    }
}

fn draw_map(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    if let Some(input) = model.map_out_edit {
        scene.fill_rect(layout.map_channel_done(), 0x689d6a);
        scene.text_centered(layout.map_channel_done(), "DONE", 0xffffff, 2);
        scene.fill_rect(layout.map_channel_clear(), 0x9d0006);
        scene.text_centered(layout.map_channel_clear(), "CLEAR", 0xffffff, 2);
        scene.text(
            336,
            crate::layout::HUD_H + 16,
            &format!("CH {} → tap outputs", input + 1),
            0xfbf1c7,
        );
        let selected = midi_core::fanout_dest_mask(model.channel_map_bits[input as usize], input);
        for index in 0..16u8 {
            let rect = layout.map_channel_cell(index as usize);
            let on = selected & (1 << index) != 0;
            scene.button(rect, if on { 0x458588 } else { 0x3c3836 });
            scene.text_centered(rect, &format!("{}", index + 1), 0xfbf1c7, 3);
        }
        return;
    }

    scene.text(
        layout.content.x + 16,
        layout.content.y + 10,
        "MAP",
        0xfbf1c7,
    );
    scene.text(
        layout.content.x + 80,
        layout.content.y + 12,
        "tap in  ·  pick outs",
        0x83a598,
    );
    for index in 0..16u8 {
        let rect = layout.map_channel_cell(index as usize);
        let bits = model.channel_map_bits[index as usize];
        let targets = midi_core::format_fanout_targets(bits, index);
        let mapped = targets.is_some();
        scene.button(rect, if mapped { 0x458588 } else { 0x3c3836 });
        if let Some(targets) = targets {
            let top = crate::layout::Rect {
                x: rect.x,
                y: rect.y + 6,
                w: rect.w,
                h: rect.h / 2,
            };
            let bot = crate::layout::Rect {
                x: rect.x + 4,
                y: rect.y + rect.h / 2 - 2,
                w: rect.w - 8,
                h: rect.h / 2 - 6,
            };
            scene.text_centered(top, &format!("{}", index + 1), 0xfbf1c7, 3);
            scene.text_centered(bot, &targets, 0xfabd2f, 2);
        } else {
            scene.text_centered(rect, &format!("{}", index + 1), 0xfbf1c7, 3);
        }
    }
}

fn draw_ports(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let c = layout.content;
    scene.text(c.x + 16, c.y + 8, "PORTS / MIDI", 0xfbf1c7);
    scene.text_cell(
        Rect {
            x: c.x + 16,
            y: c.y + 32,
            w: c.w - 32,
            h: 16,
        },
        "Plug any class-compliant USB MIDI device. IN ALL = every keyboard.",
        0x83a598,
        2,
        TextAlign::Left,
    );
    let activity = if model.last_midi_activity.is_empty() {
        if model.midi_in_connected.is_empty() {
            "play a key — waiting for USB MIDI in".to_string()
        } else {
            format!(
                "listening on {}",
                midi_core::short_port_label(&model.midi_in_connected)
            )
        }
    } else {
        model.last_midi_activity.clone()
    };
    scene.text_cell(
        Rect {
            x: c.x + 16,
            y: c.y + 52,
            w: c.w - 32,
            h: 16,
        },
        &activity,
        0xfabd2f,
        2,
        TextAlign::Left,
    );

    scene.fill_rect(
        layout.map_in,
        if model.midi_in_connected.is_empty() {
            0x504945
        } else {
            0x689d6a
        },
    );
    scene.text_centered(
        layout.map_in,
        &map_port_button_label(&model.midi_in_filter, &model.midi_in_connected, "IN"),
        0xffffff,
        2,
    );
    scene.fill_rect(
        layout.map_out,
        if model.midi_out_connected.is_empty() {
            0x504945
        } else {
            0x458588
        },
    );
    scene.text_centered(
        layout.map_out,
        &map_port_button_label(&model.midi_out_filter, &model.midi_out_connected, "OUT"),
        0xffffff,
        2,
    );
    scene.fill_rect(layout.map_test, 0xd79921);
    scene.text_centered(layout.map_test, "TEST OUT", 0x1d2021, 2);

    scene.text(c.x + 16, crate::layout::HUD_H + 170, "INPUTS", 0xa0a0b8);
    scene.text(c.x + 408, crate::layout::HUD_H + 170, "OUTPUTS", 0xa0a0b8);
    draw_map_port_rows(
        scene,
        &model.midi_inputs,
        &model.midi_in_filter,
        &model.midi_in_connected,
        |i| layout.map_in_row(i),
    );
    draw_map_port_rows(
        scene,
        &model.midi_outputs,
        &model.midi_out_filter,
        &model.midi_out_connected,
        |i| layout.map_out_row(i),
    );

    scene.fill_rect(layout.map_thru_on, 0x689d6a);
    scene.text_centered(
        layout.map_thru_on,
        if model.host_busy() == Some(crate::host::HostTask::MapThruOn) {
            "WAIT"
        } else {
            "THRU ON"
        },
        0xffffff,
        2,
    );
    scene.fill_rect(layout.map_thru_off, 0x9d0006);
    scene.text_centered(
        layout.map_thru_off,
        if model.host_busy() == Some(crate::host::HostTask::MapThruOff) {
            "WAIT"
        } else {
            "THRU OFF"
        },
        0xffffff,
        2,
    );
    scene.fill_rect(layout.map_refresh, 0x458588);
    scene.text_centered(
        layout.map_refresh,
        if model.host_busy() == Some(crate::host::HostTask::MapList) {
            "WAIT"
        } else {
            "REFRESH"
        },
        0xffffff,
        2,
    );
}

fn draw_wave(scene: &mut Scene, model: &NativeModel) {
    let content = if model.wave_fullscreen {
        crate::layout::Rect {
            x: 0,
            y: 0,
            w: crate::layout::SCREEN_W,
            h: crate::layout::SCREEN_H,
        }
    } else {
        model.layout.content
    };
    scene.fill_rect(content, 0x0c0c10);
    if model.wave_setup {
        draw_wave_setup(scene, model);
        return;
    }
    let traces = [
        (model.wave_signals[0], model.wave_left.as_slice()),
        (model.wave_signals[1], model.wave_right.as_slice()),
        (model.wave_signals[2], model.wave_sub.as_slice()),
    ];
    for (signal, samples) in traces {
        let pts = crate::wave_viz::trace(signal, samples, content);
        scene.stroke(&pts, signal.color(), signal.thickness);
    }
    if model.wave_fullscreen {
        return;
    }
    let chrome = crate::wave_viz::chrome(content);
    scene.button(chrome.setup, 0x076678);
    scene.text_centered(chrome.setup, "SETUP", 0xfbf1c7, 2);
}

fn draw_wave_setup(scene: &mut Scene, model: &NativeModel) {
    let content = model.layout.content;
    let chrome = crate::wave_viz::chrome(content);
    const NAMES: [&str; 3] = ["LEFT", "RIGHT", "SUB"];
    for (i, col) in chrome.cols.iter().enumerate() {
        let signal = model.wave_signals[i];
        scene.text(col.orient.x, content.y + 8, NAMES[i], 0xfbf1c7);
        scene.button(col.orient, 0x3c3836);
        scene.text_centered(col.orient, signal.orient.label(), 0xfbf1c7, 2);
        let values = [
            (signal.orient.offset_label(), signal.offset),
            ("THICK", crate::wave_viz::thick_unit(signal.thickness)),
            ("AMP", crate::wave_viz::amp_unit(signal.amplitude)),
            ("R", signal.rgb[0] as f32 / 255.0),
            ("G", signal.rgb[1] as f32 / 255.0),
            ("B", signal.rgb[2] as f32 / 255.0),
        ];
        for (row, (label, unit)) in col.rows.iter().zip(values) {
            draw_wave_slider(scene, *row, label, unit, signal.color());
        }
    }
    draw_wave_slider(
        scene,
        chrome.cutoff,
        "SPLIT",
        crate::wave_viz::cutoff_unit(model.wave_sub_hz),
        0xcc241d,
    );
    scene.button(
        chrome.bypass,
        if model.input_bypass { 0x689d6a } else { 0x3c3836 },
    );
    scene.text_centered(
        chrome.bypass,
        if model.input_bypass { "DRY" } else { "BYP" },
        if model.input_bypass { 0x1d2021 } else { 0xfbf1c7 },
        2,
    );
    scene.button(
        chrome.history,
        if model.punch_history { 0x689d6a } else { 0x3c3836 },
    );
    scene.text_centered(
        chrome.history,
        if model.punch_history { "HIST" } else { "HIST OFF" },
        if model.punch_history { 0x1d2021 } else { 0xfbf1c7 },
        2,
    );
    scene.button(chrome.done, 0x689d6a);
    scene.text_centered(chrome.done, "DONE", 0x1d2021, 2);
}

fn draw_wave_slider(
    scene: &mut Scene,
    row: crate::layout::Rect,
    label: &str,
    unit: f32,
    color: u32,
) {
    draw_row_slider(scene, row, label, unit, color, None);
}

fn draw_settings_picker(scene: &mut Scene, model: &NativeModel, kind: crate::model::SettingsPicker) {
    let layout = model.layout;
    let c = layout.content;
    scene.fill_rect(c, 0x111111);
    let title = NativeModel::settings_picker_title(kind);
    let hint = NativeModel::settings_picker_hint(kind);
    scene.text(c.x + 8, c.y + 12, title, 0xfbf1c7);
    scene.text(c.x + 8, c.y + 32, hint, 0xa89984);
    let n = model.settings_picker_count(kind);
    let selected = model.settings_picker_selected(kind);
    let grid = layout.settings_picker_grid(n);
    for index in grid.visible_range(model.settings_picker_scroll) {
        let cell = grid.cell_rect(index, model.settings_picker_scroll);
        if cell.y + cell.h < grid.viewport.y || cell.y > grid.viewport.y + grid.viewport.h {
            continue;
        }
        let on = index == selected;
        scene.button(cell, if on { 0x458588 } else { 0x3c3836 });
        let label = model.settings_picker_label(kind, index);
        scene.text_centered(cell, &label, 0xffffff, 2);
    }
    let done = layout.settings_picker_done();
    scene.button(done, 0x458588);
    scene.text_centered(done, "DONE", 0xffffff, 2);
}

fn draw_settings(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    scene.text_scaled(
        layout.content.x + 12,
        layout.content.y + 8,
        "SETTINGS",
        0xfbf1c7,
        2,
    );
    scene.fill_rect(layout.settings_panic, 0x9d0006);
    scene.text_centered(layout.settings_panic, "PANIC", 0xffffff, 2);
    scene.fill_rect(layout.settings_all_off, 0x504945);
    scene.text_centered(layout.settings_all_off, "NOTES OFF", 0xffffff, 2);
    scene.fill_rect(layout.settings_audio, 0x458588);
    scene.text_centered(
        layout.settings_audio,
        &model.audio_out_button_label(),
        0xffffff,
        2,
    );
    scene.fill_rect(layout.settings_audio_in, 0x689d6a);
    scene.text_centered(
        layout.settings_audio_in,
        &model.audio_in_button_label(),
        0xffffff,
        2,
    );
    scene.fill_rect(
        layout.settings_midi,
        0x83a598,
    );
    scene.text_centered(layout.settings_midi, "MIDI", 0xffffff, 2);
    scene.fill_rect(
        layout.settings_full_vel,
        if model.full_vel { 0x689d6a } else { 0x3c3836 },
    );
    scene.text_centered(
        layout.settings_full_vel,
        if model.full_vel {
            "FULL VEL: ON"
        } else {
            "FULL VEL: OFF"
        },
        0xffffff,
        2,
    );
    scene.fill_rect(
        layout.settings_scale,
        if model.scale_lock != 0 { 0x689d6a } else { 0x3c3836 },
    );
    scene.text_centered(layout.settings_scale, &model.scale_lock_label(), 0xffffff, 2);
    scene.fill_rect(layout.settings_kaoss_y_bend, 0x504945);
    scene.text_centered(layout.settings_kaoss_y_bend, &model.kaoss_y_bend_label(), 0xffffff, 2);
    scene.fill_rect(layout.settings_kaoss_y_vel, 0x504945);
    scene.text_centered(layout.settings_kaoss_y_vel, &model.kaoss_y_vel_label(), 0xffffff, 2);
    scene.fill_rect(layout.settings_log, 0x504945);
    scene.text_centered(layout.settings_log, "LOG", 0xffffff, 2);
    scene.fill_rect(layout.settings_map, 0x83a598);
    scene.text_centered(layout.settings_map, "PORTS", 0xffffff, 2);
    scene.fill_rect(
        layout.settings_probe,
        if model.probe { 0x689d6a } else { 0x504945 },
    );
    scene.text_centered(
        layout.settings_probe,
        if model.probe { "PROBE ON" } else { "PROBE" },
        0xffffff,
        2,
    );
    scene.fill_rect(
        layout.settings_power_warn,
        if model.power_warn { 0xd79921 } else { 0x504945 },
    );
    scene.text_centered(
        layout.settings_power_warn,
        if model.power_warn { "PWR ON" } else { "PWR" },
        if model.power_warn { 0x1d2021 } else { 0xffffff },
        2,
    );
    let wifi_busy = model.host_busy() == Some(crate::host::HostTask::Wifi);
    scene.fill_rect(
        layout.settings_wifi,
        if wifi_busy { 0x504945 } else { 0xd79921 },
    );
    scene.text_centered(
        layout.settings_wifi,
        if wifi_busy { "WAIT" } else { "WIFI" },
        0xffffff,
        2,
    );
    scene.fill_rect(
        layout.settings_wifi_usb,
        if model.wifi_usb_hold {
            0x689d6a
        } else {
            0x3c3836
        },
    );
    scene.text_centered(
        layout.settings_wifi_usb,
        if model.wifi_usb_hold { "NET ON" } else { "NET" },
        0xffffff,
        2,
    );
    scene.fill_rect(
        layout.settings_font,
        model.font_style.resolved().settings_color(),
    );
    scene.text_centered(
        layout.settings_font,
        &format!("FONT {}", model.font_style.label()),
        0xffffff,
        2,
    );
    let upd_busy = model.host_busy() == Some(crate::host::HostTask::UpdateCheck);
    scene.fill_rect(
        layout.settings_update,
        if upd_busy { 0x504945 } else { 0x689d6a },
    );
    scene.text_centered(
        layout.settings_update,
        if upd_busy { "WAIT" } else { "UPDATE" },
        0xffffff,
        2,
    );
    // WIFI / UPDATE / MAP write status_line — show it here (chrome truncates >12 chars).
    if !model.status_line.is_empty() && !model.update_panel_open && !model.wifi_panel_open {
        let y = layout.settings_map.y + layout.settings_map.h + 4;
        scene.text(layout.content.x + 16, y, &model.status_line, 0xfabd2f);
    }
}

fn draw_fx(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let clear = layout.punch_clear();
    let lock = layout.punch_lock();
    let source = layout.punch_source();
    let pads = layout.punch_pads();
    let set = layout.punch_set();
    let punch_live = model.punch_active();
    let buf = jambox_core::PunchSource::from_u8(model.punch_source);
    scene.fill_rect(
        lock,
        if model.punch_grabbing {
            0xfe8019
        } else if model.punch_locked {
            0xb16286
        } else {
            0x3c3836
        },
    );
    scene.text_centered(lock, "GRAB", 0xffffff, 2);
    scene.fill_rect(
        source,
        match buf {
            jambox_core::PunchSource::Keys => 0x689d6a,
            jambox_core::PunchSource::Drums => 0xd79921,
            jambox_core::PunchSource::Mic => 0x458588,
            jambox_core::PunchSource::Seq => 0x689d6a,
        },
    );
    scene.text_centered(source, buf.label(), 0xffffff, 2);
    scene.fill_rect(
        pads,
        if model.punch_pads_fx {
            0x689d6a
        } else {
            0x3c3836
        },
    );
    scene.text_centered(
        pads,
        if model.punch_pads_fx {
            "PAD FX"
        } else {
            "DRUMS"
        },
        0xffffff,
        2,
    );
    scene.fill_rect(
        set,
        if model.fx_settings_open {
            0x458588
        } else {
            0x3c3836
        },
    );
    scene.text_centered(set, "SET", 0xffffff, 2);
    scene.fill_rect(clear, if punch_live { 0xcc241d } else { 0x3c3836 });
    scene.text_centered(clear, "CLEAR", 0xffffff, 2);
    const PUNCH_COLOR: [u32; Layout::PUNCH_PAD_COUNT] = [
        0xfb4934, 0xfe8019, 0xd79921, 0xb8bb26, 0x8ec07c, 0x458588, 0xb16286, 0xcc241d,
    ];
    for index in 0..Layout::PUNCH_PAD_COUNT {
        let cell = layout.punch_pad_cell(index);
        let amount = model.punch_amount[index];
        let armed = model.punch_armed[index];
        scene.fill_rect(cell, if armed { PUNCH_COLOR[index] } else { 0x1a1a22 });
        scene.fill_rect(
            Rect {
                x: cell.x + 3,
                y: cell.y + 3,
                w: cell.w - 6,
                h: cell.h - 6,
            },
            0x1d2021,
        );
        let track = layout.punch_pad_track(index);
        let fill_top = layout.punch_y_for_amount(index, amount).round() as i32;
        scene.fill_rect(
            Rect {
                x: track.x,
                y: fill_top,
                w: track.w,
                h: track.y + track.h - fill_top,
            },
            if armed { PUNCH_COLOR[index] } else { 0x3c3836 },
        );
        if model.punch_grid_mode == jambox_core::PunchGridMode::Beat
            && jambox_core::punch_slot_has_grid(index)
        {
            let line_color = if armed { 0xfbf1c7 } else { 0x7c6f64 };
            let label_color = if armed { 0xfbf1c7 } else { 0xa89984 };
            for tick in jambox_core::PUNCH_GRID_TICKS {
                // Two pixels centered on the exact divider row.
                let y = layout.punch_y_for_amount(index, tick).round() as i32 - 1;
                scene.fill_rect(
                    Rect {
                        x: cell.x + 8,
                        y,
                        w: cell.w - 16,
                        h: 2,
                    },
                    line_color,
                );
            }
            for (band, label) in jambox_core::PUNCH_GRID_LABELS.iter().enumerate() {
                let (low, high) = jambox_core::punch_grid_band(band);
                let mid_y = layout.punch_y_for_amount(index, 0.5 * (low + high));
                let y = (mid_y - 4.0).round() as i32;
                scene.text_scaled(cell.x + 10, y, label, label_color, 1);
            }
        }
        scene.text(
            cell.x + 8,
            cell.y + 6,
            jambox_core::PUNCH_LABELS[index],
            if armed { 0xfbf1c7 } else { 0xa89984 },
        );
    }
}

fn draw_effects(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    scene.fill_rect(
        layout.settings_fx_target,
        match model.fx_target {
            crate::model::FxEditTarget::Bus => 0x458588,
            crate::model::FxEditTarget::Voice => 0xb16286,
            crate::model::FxEditTarget::DrumGroup => 0xd79921,
        },
    );
    scene.text_centered(
        layout.settings_fx_target,
        match model.fx_target {
            crate::model::FxEditTarget::Bus => "BUS",
            crate::model::FxEditTarget::Voice => "VOICE",
            crate::model::FxEditTarget::DrumGroup => "DRUMS",
        },
        0xffffff,
        2,
    );
    let scope_on = model.fx_target == crate::model::FxEditTarget::Voice;
    scene.fill_rect(
        layout.settings_fx_voice_scope,
        if scope_on {
            model.fx_voice_scope.color()
        } else {
            0x3c3836
        },
    );
    scene.text_centered(
        layout.settings_fx_voice_scope,
        if scope_on {
            model.fx_voice_scope.label()
        } else {
            "VOX"
        },
        0xffffff,
        2,
    );
    let inserts = match model.fx_target {
        crate::model::FxEditTarget::Bus => &model.fx_bus,
        crate::model::FxEditTarget::Voice => model.voice_fx_sliders(),
        crate::model::FxEditTarget::DrumGroup => &model.fx_drum,
    };
    let insert_color = match model.fx_target {
        crate::model::FxEditTarget::Bus => 0x458588,
        crate::model::FxEditTarget::Voice => 0xb16286,
        crate::model::FxEditTarget::DrumGroup => 0xd79921,
    };
    for index in 0..Layout::FX_INSERT_COUNT {
        let track = layout.settings_fx_slider(index);
        draw_row_slider(
            scene,
            track,
            NativeModel::FX_INSERT_LABELS[index],
            inserts[index],
            insert_color,
            None,
        );
        let edit = layout.effects_edit_btn(index);
        let open = model.effects_edit == Some(index);
        scene.fill_rect(edit, if open { 0x458588 } else { 0x3c3836 });
        scene.text_centered(edit, "EDIT", 0xffffff, 2);
    }
}

fn draw_effects_edit(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let effect = model.effects_edit.unwrap_or(0);
    let title = NativeModel::FX_INSERT_LABELS
        .get(effect)
        .copied()
        .unwrap_or("FX");
    scene.fill_rect(layout.content, 0x111111);
    scene.text_scaled(panel_x(layout), HUD_H + 16, title, 0xfbf1c7, 2);
    scene.text(
        panel_x(layout) + 160,
        HUD_H + 20,
        &format!("{} · fine tune", model.fx_target.label()),
        0xa89984,
    );
    let params = NativeModel::effect_detail_params(effect);
    let color = match model.fx_target {
        crate::model::FxEditTarget::Bus => 0x458588,
        crate::model::FxEditTarget::Voice => 0xb16286,
        crate::model::FxEditTarget::DrumGroup => 0xd79921,
    };
    for (i, (name, label)) in params.iter().enumerate() {
        let track = layout.effects_detail_slider(i);
        let value = model.effect_detail_value(name);
        draw_row_slider(scene, track, label, value, color, None);
    }
    let close = layout.effects_edit_close();
    scene.fill_rect(close, 0x458588);
    scene.text_centered(close, "DONE", 0xffffff, 2);
}

fn panel_x(layout: Layout) -> i32 {
    layout.content.x + 24
}

fn draw_fx_settings(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let panel = layout.content;
    scene.fill_rect(panel, 0x111111);
    scene.text_scaled(panel.x + 24, panel.y + 16, "FX SET", 0xfbf1c7, 2);
    let prio = layout.punch_prio();
    let rpt = layout.punch_rpt_mode();
    let grid = layout.punch_grid_mode();
    let after = layout.punch_aftertouch();
    let dry = layout.punch_dry();
    let close = layout.punch_settings_close();
    scene.fill_rect(prio, 0x3c3836);
    scene.text_centered(
        prio,
        &format!("PRIO {}", model.punch_buffer_prio.label()),
        0xffffff,
        2,
    );
    scene.fill_rect(
        rpt,
        if model.punch_rpt_mode == jambox_core::PunchRptMode::Hold {
            0x689d6a
        } else {
            0x3c3836
        },
    );
    scene.text_centered(rpt, model.punch_rpt_mode.label(), 0xffffff, 2);
    scene.fill_rect(
        grid,
        if model.punch_grid_mode == jambox_core::PunchGridMode::Beat {
            0x458588
        } else {
            0x3c3836
        },
    );
    scene.text_centered(grid, model.punch_grid_mode.label(), 0xffffff, 2);
    scene.fill_rect(
        after,
        if model.punch_aftertouch {
            0x689d6a
        } else {
            0x3c3836
        },
    );
    scene.text_centered(
        after,
        if model.punch_aftertouch {
            "AFTERTOUCH"
        } else {
            "AT OFF"
        },
        0xffffff,
        2,
    );
    scene.fill_rect(
        dry,
        if model.punch_dry {
            0x689d6a
        } else {
            0x3c3836
        },
    );
    scene.text_centered(
        dry,
        if model.punch_dry { "DRY" } else { "DRY OFF" },
        0xffffff,
        2,
    );
    scene.fill_rect(close, 0x504945);
    scene.text_centered(close, "CLOSE", 0xffffff, 2);
    scene.text_cell(
        Rect {
            x: panel.x + 24,
            y: panel.y + panel.h - 36,
            w: panel.w - 48,
            h: 16,
        },
        "BEAT locks 1/4–1/32. SMOOTH loops the whole capture at the bottom.",
        0xa89984,
        2,
        TextAlign::Left,
    );
}

fn draw_env(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    scene.text_scaled(
        layout.content.x + 16,
        layout.content.y + 10,
        "ENVELOPE · all voices",
        0xfbf1c7,
        2,
    );
    const LABELS: [&str; Layout::ENV_SLIDER_COUNT] = ["ATTACK", "DECAY", "SUSTAIN", "RELEASE"];
    const COLORS: [u32; Layout::ENV_SLIDER_COUNT] = [0x458588, 0xd79921, 0x689d6a, 0xb16286];
    let values = [
        model.synth_params[3],
        model.env_decay,
        model.env_sustain,
        model.synth_params[4],
    ];
    draw_adsr_plot(scene, layout.env_plot(), values);
    for index in 0..Layout::ENV_SLIDER_COUNT {
        draw_column_slider(
            scene,
            layout.env_slider(index),
            LABELS[index],
            values[index],
            COLORS[index],
            2,
        );
    }
}

/// Normalized ADSR corner points in 0..1 plot space (x = time, y = level).
/// Stage widths track the A/D/R knobs; S is a fixed hold so the plateau reads.
fn adsr_curve_norm(attack: f32, decay: f32, sustain: f32, release: f32) -> [(f32, f32); 5] {
    let a = attack.clamp(0.0, 1.0);
    let d = decay.clamp(0.0, 1.0);
    let s = sustain.clamp(0.0, 1.0);
    let r = release.clamp(0.0, 1.0);
    let aw = 0.06 + a * 0.30;
    let dw = 0.06 + d * 0.30;
    let sw = 0.22;
    let rw = 0.06 + r * 0.30;
    let sum = (aw + dw + sw + rw).max(1e-3);
    let (aw, dw, sw, _rw) = (aw / sum, dw / sum, sw / sum, rw / sum);
    let x1 = aw;
    let x2 = x1 + dw;
    let x3 = x2 + sw;
    [
        (0.0, 0.0),
        (x1, 1.0),
        (x2, s),
        (x3, s),
        (1.0, 0.0),
    ]
}

fn draw_adsr_plot(scene: &mut Scene, plot: Rect, values: [f32; 4]) {
    scene.fill_rect(plot, 0x1a1a22);
    // Thin guides — two 1px lines, not a shaded body.
    scene.fill(
        plot.x as f32 + 8.0,
        (plot.y + plot.h - 10) as f32,
        (plot.w - 16) as f32,
        1.0,
        0x3c3836,
    );
    scene.fill(
        plot.x as f32 + 8.0,
        (plot.y + 12) as f32,
        (plot.w - 16) as f32,
        1.0,
        0x3c3836,
    );

    let corners = adsr_curve_norm(values[0], values[1], values[2], values[3]);
    let pad_x = 10.0;
    let pad_y = 14.0;
    let left = plot.x as f32 + pad_x;
    let top = plot.y as f32 + pad_y;
    let width = (plot.w as f32 - pad_x * 2.0).max(1.0);
    let height = (plot.h as f32 - pad_y * 2.0).max(1.0);
    let to_px = |nx: f32, ny: f32| -> (f32, f32) {
        (left + nx * width, top + (1.0 - ny) * height)
    };

    // Outline only: five ADSR corners. No under-curve fill (that used to
    // emit a tall quad per segment every frame and made ENV feel hung on
    // the Pi when load was already high).
    let pts: [(f32, f32); 5] = [
        to_px(corners[0].0, corners[0].1),
        to_px(corners[1].0, corners[1].1),
        to_px(corners[2].0, corners[2].1),
        to_px(corners[3].0, corners[3].1),
        to_px(corners[4].0, corners[4].1),
    ];
    scene.stroke(&pts, 0xd3869b, 3.0);

    const MARK: [u32; 4] = [0x458588, 0xd79921, 0x689d6a, 0xb16286];
    for (i, &(nx, ny)) in corners[1..].iter().enumerate() {
        let (px, py) = to_px(nx, ny);
        scene.fill(px - 3.0, py - 3.0, 6.0, 6.0, MARK[i.min(3)]);
    }
    scene.text_scaled(plot.x + 12, plot.y + 4, "ADSR", 0x928374, 1);
}

fn draw_mix(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    scene.text_scaled(
        layout.content.x + 12,
        layout.content.y + 8,
        "MIX",
        0xfbf1c7,
        2,
    );
    const BUS: [(&str, u32); 6] = [
        ("KEYS", 0x689d6a),
        ("DRUMS", 0xd79921),
        ("DRM", 0xfb4934),
        ("KEY", 0xb16286),
        ("KSS", 0x8ec07c),
        ("MIC", 0x458588),
    ];
    let bus_values = [
        model.synth_params[2],
        model.drum_level,
        (model.seq_drum_level / 2.0).clamp(0.0, 1.0),
        (model.seq_level / 2.0).clamp(0.0, 1.0),
        (model.seq_kaoss_level / 2.0).clamp(0.0, 1.0),
        model.input_level,
    ];
    for index in 0..Layout::MIX_BUS_COUNT {
        let track = layout.mix_bus_slider(index);
        scene.fill_rect(track, 0x20202c);
        scene.text_cell(
            Rect {
                x: track.x,
                y: track.y - 18,
                w: track.w,
                h: 16,
            },
            BUS[index].0,
            0xc0c0d0,
            2,
            TextAlign::Center,
        );
        let fill_h = (track.h as f32 * bus_values[index]) as i32;
        let fill = Rect {
            x: track.x + 4,
            y: track.y + track.h - fill_h,
            w: track.w - 8,
            h: fill_h,
        };
        scene.fill_rect(fill, BUS[index].1);
    }
    scene.text_scaled(
        layout.content.x + 340,
        layout.content.y + 8,
        "PADS",
        0xfbf1c7,
        2,
    );
    for index in 0..16 {
        let cell = layout.mix_pad_cell(index);
        let pad = &model.phrases[index];
        let playing = !pad.empty && model.phrase_playing[index];
        if playing {
            scene.fill_rect(cell, 0x689d6a);
            scene.fill_rect(
                Rect {
                    x: cell.x + 3,
                    y: cell.y + 3,
                    w: cell.w - 6,
                    h: cell.h - 6,
                },
                0x1d2021,
            );
        } else {
            scene.fill_rect(cell, if pad.empty { 0x1a1a22 } else { 0x20202c });
        }
        let label = phrases::pad_label(index);
        let label_color = if pad.empty {
            0x665c54
        } else if playing {
            0xb8bb26
        } else {
            0xc0c0d0
        };
        let label_rect = Rect {
            x: cell.x + 4,
            y: cell.y + 4,
            w: if playing { cell.w - 30 } else { cell.w - 8 },
            h: 16,
        };
        scene.text_cell(label_rect, &label, label_color, 2, TextAlign::Left);
        if playing {
            scene.text_cell(
                Rect {
                    x: cell.x + cell.w - 26,
                    y: cell.y + 4,
                    w: 22,
                    h: 16,
                },
                "ON",
                0xb8bb26,
                2,
                TextAlign::Right,
            );
        }
        if pad.empty {
            continue;
        }
        let fill_t = (pad.gain / 2.0).clamp(0.0, 1.0);
        let fill_h = ((cell.h - 18) as f32 * fill_t) as i32;
        let fill = Rect {
            x: cell.x + 6,
            y: cell.y + cell.h - fill_h - 4,
            w: cell.w - 12,
            h: fill_h,
        };
        scene.fill_rect(fill, if playing { 0x689d6a } else { 0xd79921 });
    }
}

fn draw_log(scene: &mut Scene, model: &NativeModel) {
    let c = model.layout.content;
    scene.text(c.x + 16, c.y + 16, "ENGINE LOG", 0xfbf1c7);
    scene.text(
        c.x + 16,
        c.y + 40,
        &format!(
            "cb {}/{}us  xrun {}  drop {}  rel {}  rpt {}{}",
            model.status.callback_frames,
            model.status.callback_micros,
            model.status.xruns,
            model.status.command_drops,
            model.status.emergency_releases,
            model.status.active_repeats,
            if model.probe { "  PROBE" } else { "" },
        ),
        0xa0a0b8,
    );
    let log_y = c.y + 70;
    if model.throttle.power_fault() {
        scene.text(
            c.x + 16,
            c.y + 58,
            &model.throttle.log_line(),
            if model.throttle.power_fault_now() {
                0xfb4934
            } else {
                0xfabd2f
            },
        );
    }
    for (i, line) in model
        .log_lines
        .iter()
        .rev()
        .skip(model.log_scroll)
        .take(10)
        .enumerate()
    {
        scene.text(c.x + 16, log_y + (i as i32) * 18, line, 0xd5c4a1);
    }
    scene.fill_rect(model.layout.log_clear, 0x504945);
    scene.text(
        model.layout.log_clear.x + 48,
        model.layout.log_clear.y + 16,
        "CLEAR",
        0xffffff,
    );
    scene.fill_rect(model.layout.log_all_off, 0x9d0006);
    scene.text(
        model.layout.log_all_off.x + 40,
        model.layout.log_all_off.y + 16,
        "ALL OFF",
        0xffffff,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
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
