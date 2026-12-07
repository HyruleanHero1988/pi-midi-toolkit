//! Single-line text fitting for bounded UI cells (sliders, buttons, browser columns).
//!
//! Callers pass a layout [`Rect`]; this layer shrinks scale and ellipsizes until the
//! measured string fits. [`crate::scene::Scene::text_cell`] is the primary draw API.

use crate::layout::Rect;

/// Horizontal alignment inside a [`Rect`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

/// Longest prefix of `s` (with U+2026 ellipsis) that fits `max_w` at `scale`.
pub fn ellipsize_to_width(measure_w: impl Fn(&str) -> i32, s: &str, max_w: i32) -> String {
    if max_w <= 0 {
        return String::new();
    }
    if measure_w(s) <= max_w {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let mut keep = chars.len();
    while keep > 0 {
        keep -= 1;
        let mut out: String = chars[..keep].iter().collect();
        out.push('…');
        if measure_w(&out) <= max_w {
            return out;
        }
    }
    String::new()
}

/// Pick scale (down to 1) and ellipsized text that fit inside `rect` at `max_scale`.
pub fn fit_single_line(
    measure: impl Fn(&str, i32) -> (i32, i32),
    s: &str,
    rect: Rect,
    max_scale: i32,
) -> (String, i32) {
    let max_w = (rect.w - 4).max(1);
    let max_h = (rect.h - 4).max(1);
    let mut scale = max_scale.max(1);
    let mut line = s.to_string();
    let mut w;
    let mut h;
    loop {
        let m = measure(&line, scale);
        w = m.0;
        h = m.1;
        if (w <= max_w && h <= max_h) || scale <= 1 {
            break;
        }
        scale -= 1;
    }
    if w > max_w {
        line = ellipsize_to_width(|t| measure(t, scale).0, s, max_w);
        let m = measure(&line, scale);
        h = m.1;
        if h > max_h && scale > 1 {
            return fit_single_line(measure, s, rect, scale - 1);
        }
    }
    (line, scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ellipsize_respects_width() {
        let mono = |t: &str| (t.chars().count() as i32) * 8;
        let out = ellipsize_to_width(mono, "ABCDEFGH", 40);
        assert!(mono(&out) <= 40);
        assert!(out.ends_with('…'));
    }
}