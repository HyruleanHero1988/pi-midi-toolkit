//! Scala `.scl` / cents-table tunings for FM (and other pitched voices).
//!
//! A tuning is a list of pitch ratios relative to a tonic, plus the octave
//! period (almost always 2). MIDI notes map onto scale degrees one key at a
//! time: MIDI `tonic_midi` is degree 0; each semitone step walks one degree
//! and wraps with the period — the LOVE-style microtonal keybed.
//!
//! Built-in 12-TET keeps stock FM pitch. User `.scl` files and a few factory
//! microtonal presets live beside that.

use std::path::Path;

/// Max degrees we keep after parse (Scala allows large scales; PiDI caps).
pub const MAX_TUNING_DEGREES: usize = 128;
/// MIDI note used as degree 0 / tonic reference when baking a 128-key table.
pub const DEFAULT_TONIC_MIDI: u8 = 60;
/// Hz at [`DEFAULT_TONIC_MIDI`] for 12-TET middle C (equal temperament from A440).
pub const DEFAULT_TONIC_HZ: f64 = 261.625_565_300_598_6;

/// One loaded / built-in scale.
#[derive(Debug, Clone, PartialEq)]
pub struct ScaleTuning {
    pub name: String,
    /// Description line from `.scl` (may be empty).
    pub description: String,
    /// Frequency ratio of the octave (or other period). Usually 2.0.
    pub period: f64,
    /// Ratios from the tonic for degrees 1..N (tonic itself is always 1.0 and
    /// is not stored). Length is the number of notes per period.
    pub degrees: Vec<f64>,
}

impl ScaleTuning {
    /// Equal temperament with `n` notes per octave (n=12 → stock MIDI).
    pub fn equal_temperament(n: usize, name: impl Into<String>) -> Self {
        let n = n.clamp(1, MAX_TUNING_DEGREES);
        let mut degrees = Vec::with_capacity(n);
        for i in 1..=n {
            degrees.push(2f64.powf(i as f64 / n as f64));
        }
        // Last entry is the period; Scala stores period as the final degree.
        Self {
            name: name.into(),
            description: format!("{n}-tone equal temperament"),
            period: 2.0,
            degrees,
        }
    }

    /// 12-TET — identical to `midi_to_hz` when tonic is MIDI 69 / 440 Hz, and
    /// to middle-C mapping when baking from [`DEFAULT_TONIC_MIDI`].
    pub fn twelve_tet() -> Self {
        Self::equal_temperament(12, "12-TET")
    }

    pub fn nineteen_edo() -> Self {
        Self::equal_temperament(19, "19-EDO")
    }

    /// 5-limit just major scale (period = octave).
    pub fn just_major() -> Self {
        Self {
            name: "Just Major".into(),
            description: "5-limit just intonation major".into(),
            period: 2.0,
            degrees: vec![
                9.0 / 8.0,  // 2
                5.0 / 4.0,  // 3
                4.0 / 3.0,  // 4
                3.0 / 2.0,  // 5
                5.0 / 3.0,  // 6
                15.0 / 8.0, // 7
                2.0,        // octave
            ],
        }
    }

    pub fn degree_count(&self) -> usize {
        self.degrees.len().max(1)
    }

    /// Ratio from tonic for scale degree `deg` (0 = unison), wrapping octaves.
    pub fn ratio_for_degree(&self, deg: i32) -> f64 {
        let n = self.degree_count() as i32;
        let period = self.period.max(1.000_001);
        let mut d = deg;
        let mut octaves = 0i32;
        while d < 0 {
            d += n;
            octaves -= 1;
        }
        while d >= n {
            d -= n;
            octaves += 1;
        }
        let within = if d == 0 {
            1.0
        } else {
            // degrees[i] is ratio of degree (i+1); degree n is period.
            self.degrees[(d as usize) - 1].max(1e-9)
        };
        within * period.powi(octaves)
    }

    /// Frequency for a MIDI note under degree-per-key mapping.
    pub fn hz_for_midi(&self, note: u8, tonic_midi: u8, tonic_hz: f64) -> f64 {
        let deg = note as i32 - tonic_midi as i32;
        (tonic_hz.max(1e-6) * self.ratio_for_degree(deg)).clamp(1.0, 20_000.0)
    }

    /// Bake MIDI 0..127 → Hz for FM (and tests).
    pub fn bake_note_hz(&self, tonic_midi: u8, tonic_hz: f64) -> [f32; 128] {
        let mut out = [0.0f32; 128];
        for n in 0u8..=127 {
            out[n as usize] = self.hz_for_midi(n, tonic_midi, tonic_hz) as f32;
        }
        out
    }
}

/// Factory microtonal presets shown in the scale picker after KAOSS scales.
pub fn builtin_microtonal_tunings() -> Vec<ScaleTuning> {
    vec![
        ScaleTuning::nineteen_edo(),
        ScaleTuning::just_major(),
        ScaleTuning::equal_temperament(24, "24-EDO"),
        ScaleTuning::equal_temperament(31, "31-EDO"),
    ]
}

/// Parse a Scala `.scl` file body (or a plain cents table: one cents value per line).
pub fn parse_scala(text: &str) -> Result<ScaleTuning, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("empty tuning".into());
    }
    // Prefer real Scala when the first non-comment line is not a pure number table.
    if looks_like_scala(trimmed) {
        parse_scala_scl(trimmed)
    } else {
        parse_cents_table(trimmed)
    }
}

fn looks_like_scala(text: &str) -> bool {
    for line in text.lines() {
        let line = strip_comment(line);
        if line.is_empty() {
            continue;
        }
        // Scala description is free text; cents tables start with a number.
        return !is_pitch_token(line);
    }
    false
}

fn is_pitch_token(s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() {
        return false;
    }
    // ratio a/b or float cents / absolute
    if t.contains('/') {
        return t.split('/').all(|p| p.trim().parse::<f64>().is_ok());
    }
    t.parse::<f64>().is_ok()
}

fn strip_comment(line: &str) -> &str {
    match line.split_once('!') {
        Some((left, _)) => left.trim(),
        None => line.trim(),
    }
}

fn parse_scala_scl(text: &str) -> Result<ScaleTuning, String> {
    let mut lines = text.lines().map(strip_comment).filter(|l| !l.is_empty());
    let description = lines
        .next()
        .ok_or_else(|| "missing Scala description".to_string())?
        .to_string();
    let count_line = lines
        .next()
        .ok_or_else(|| "missing Scala degree count".to_string())?;
    let count: usize = count_line
        .split_whitespace()
        .next()
        .ok_or_else(|| "bad degree count".to_string())?
        .parse()
        .map_err(|_| format!("bad degree count '{count_line}'"))?;
    if count == 0 || count > MAX_TUNING_DEGREES {
        return Err(format!("degree count {count} out of 1..{MAX_TUNING_DEGREES}"));
    }
    let mut degrees = Vec::with_capacity(count);
    for _ in 0..count {
        let raw = lines
            .next()
            .ok_or_else(|| format!("expected {count} pitch lines"))?;
        degrees.push(parse_pitch_token(raw)?);
    }
    let period = *degrees.last().unwrap_or(&2.0);
    if period <= 1.0 {
        return Err(format!("period ratio must be > 1, got {period}"));
    }
    let name = description
        .split('|')
        .next()
        .unwrap_or(&description)
        .trim()
        .chars()
        .take(24)
        .collect::<String>();
    Ok(ScaleTuning {
        name: if name.is_empty() {
            "User scale".into()
        } else {
            name
        },
        description,
        period,
        degrees,
    })
}

fn parse_cents_table(text: &str) -> Result<ScaleTuning, String> {
    let mut cents = Vec::new();
    for line in text.lines() {
        let line = strip_comment(line);
        if line.is_empty() {
            continue;
        }
        let tok = line.split_whitespace().next().unwrap_or(line);
        let c: f64 = tok
            .parse()
            .map_err(|_| format!("bad cents value '{tok}'"))?;
        cents.push(c);
    }
    if cents.is_empty() {
        return Err("empty cents table".into());
    }
    if cents.len() > MAX_TUNING_DEGREES {
        return Err(format!("cents table longer than {MAX_TUNING_DEGREES}"));
    }
    // Ensure the table ends on an octave (1200 cents) when the last value is not.
    if (cents.last().copied().unwrap_or(0.0) - 1200.0).abs() > 0.5 {
        cents.push(1200.0);
    }
    let degrees: Vec<f64> = cents
        .iter()
        .map(|c| 2f64.powf(*c / 1200.0))
        .collect();
    let period = *degrees.last().unwrap_or(&2.0);
    Ok(ScaleTuning {
        name: "Cents table".into(),
        description: format!("{}-note cents table", degrees.len()),
        period,
        degrees,
    })
}

fn parse_pitch_token(raw: &str) -> Result<f64, String> {
    let tok = raw.split_whitespace().next().unwrap_or(raw).trim();
    if let Some((a, b)) = tok.split_once('/') {
        let num: f64 = a
            .trim()
            .parse()
            .map_err(|_| format!("bad ratio '{tok}'"))?;
        let den: f64 = b
            .trim()
            .parse()
            .map_err(|_| format!("bad ratio '{tok}'"))?;
        if den.abs() < 1e-12 {
            return Err(format!("ratio denominator 0 in '{tok}'"));
        }
        return Ok((num / den).abs().max(1e-9));
    }
    let v: f64 = tok
        .parse()
        .map_err(|_| format!("bad pitch token '{tok}'"))?;
    // Scala: values with a decimal point are cents; integers may be cents too
    // when >= 0. Absolute frequencies (with trailing '.') are rare — treat all
    // non-ratio numbers as cents.
    Ok(2f64.powf(v / 1200.0))
}

/// Load and parse a `.scl` or cents `.txt` from disk.
pub fn load_tuning_file(path: &Path) -> Result<ScaleTuning, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut tuning = parse_scala(&text)?;
    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
        if !stem.is_empty() {
            tuning.name = stem.chars().take(24).collect();
        }
    }
    Ok(tuning)
}

/// Stock 12-TET MIDI → Hz table (A4=440).
pub fn twelve_tet_note_hz() -> [f32; 128] {
    let mut out = [0.0f32; 128];
    for n in 0u8..=127 {
        out[n as usize] = (440.0 * 2f64.powf((n as f64 - 69.0) / 12.0)) as f32;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twelve_tet_matches_midi_a440() {
        let table = twelve_tet_note_hz();
        assert!((table[69] - 440.0).abs() < 1e-3);
        assert!((table[60] - DEFAULT_TONIC_HZ as f32).abs() < 0.02);
    }

    #[test]
    fn parse_classic_scala_chromatic() {
        let scl = "\
! 12-TET
12-tone equal temperament
12
100.0
200.0
300.0
400.0
500.0
600.0
700.0
800.0
900.0
1000.0
1100.0
2/1
";
        let t = parse_scala(scl).unwrap();
        assert_eq!(t.degree_count(), 12);
        assert!((t.period - 2.0).abs() < 1e-9);
        let hz = t.bake_note_hz(69, 440.0);
        assert!((hz[69] - 440.0).abs() < 1e-2);
        // +12 keys = +1 octave in 12-TET degree mapping
        assert!((hz[81] / hz[69] - 2.0).abs() < 1e-3);
    }

    #[test]
    fn nineteen_edo_octave_is_19_keys() {
        let t = ScaleTuning::nineteen_edo();
        assert_eq!(t.degree_count(), 19);
        let a = t.hz_for_midi(60, 60, 261.63);
        let oct = t.hz_for_midi(79, 60, 261.63);
        assert!((oct / a - 2.0).abs() < 1e-3);
    }

    #[test]
    fn just_major_fifth_is_3_2() {
        let t = ScaleTuning::just_major();
        // degree 4 (index: tonic + 4) → 3/2
        let ratio = t.ratio_for_degree(4);
        assert!((ratio - 1.5).abs() < 1e-9);
    }

    #[test]
    fn cents_table_parses() {
        let text = "204\n386\n498\n702\n884\n1088\n1200\n";
        let t = parse_scala(text).unwrap();
        assert_eq!(t.degree_count(), 7);
        assert!((t.period - 2.0).abs() < 1e-6);
    }
}
