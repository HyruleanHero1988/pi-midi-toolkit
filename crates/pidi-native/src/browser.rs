//! One file browser for LIBRARY, the DJ LOAD picker and SONGS.
//!
//! Geometry, paging and knob stepping live here; each page supplies its own
//! columns, cells and actions. Pages are whole screens of rows and follow the
//! selection: stepping past the last row of a page lands on the first row of
//! the next page, and stepping above the first row lands on the last row of
//! the previous page. Stepping clamps at the first and last item.

use std::time::{Duration, Instant};

use midi_core::{relative_cc_delta, KnobEncoding};

use crate::layout::Rect;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColWidth {
    Fixed(i32),
    /// Takes whatever the fixed columns leave.
    Flex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Column {
    pub title: &'static str,
    pub width: ColWidth,
    pub align: Align,
}

impl Column {
    pub const fn new(title: &'static str, width: ColWidth, align: Align) -> Self {
        Self {
            title,
            width,
            align,
        }
    }
}

pub const ARTIST: Column = Column::new("ARTIST", ColWidth::Fixed(170), Align::Left);
pub const TITLE: Column = Column::new("TITLE", ColWidth::Flex, Align::Left);
pub const LENGTH: Column = Column::new("LENGTH", ColWidth::Fixed(84), Align::Right);
pub const STATUS: Column = Column::new("STATUS", ColWidth::Fixed(104), Align::Right);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowserHit {
    Up,
    Down,
    /// Optional top-bar button (DJ: target deck).
    BarButton,
    Row(usize),
}

/// Where everything sits for a browser drawn into `rect`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BrowserLayout {
    pub rect: Rect,
}

impl BrowserLayout {
    pub const BAR_H: i32 = 32;
    pub const HEADER_H: i32 = 20;
    pub const ROW_STEP: i32 = 34;
    pub const SIDE_W: i32 = 96;
    const GAP: i32 = 4;
    const PAGE_W: i32 = 84;
    const BAR_BUTTON_W: i32 = 140;
    const WARN_W: i32 = 216;

    pub const fn new(rect: Rect) -> Self {
        Self { rect }
    }

    /// Everything left of the UP / DOWN column.
    fn main(&self) -> Rect {
        Rect {
            x: self.rect.x,
            y: self.rect.y,
            w: self.rect.w - Self::SIDE_W - Self::GAP,
            h: self.rect.h,
        }
    }

    pub fn top_bar(&self) -> Rect {
        let m = self.main();
        Rect {
            x: m.x,
            y: m.y,
            w: m.w,
            h: Self::BAR_H,
        }
    }

    /// `x/y` page indicator, right end of the top bar.
    pub fn page_label(&self) -> Rect {
        let bar = self.top_bar();
        Rect {
            x: bar.x + bar.w - Self::PAGE_W - Self::GAP,
            y: bar.y + 2,
            w: Self::PAGE_W,
            h: 20,
        }
    }

    pub fn bar_button(&self) -> Rect {
        let page = self.page_label();
        let bar = self.top_bar();
        Rect {
            x: page.x - Self::GAP - Self::BAR_BUTTON_W,
            y: bar.y + 2,
            w: Self::BAR_BUTTON_W,
            h: bar.h - 4,
        }
    }

    /// Title text; leaves room for the bar button when the page has one.
    pub fn title(&self, with_button: bool) -> Rect {
        let bar = self.top_bar();
        let right = if with_button {
            self.bar_button().x
        } else {
            self.page_label().x
        };
        Rect {
            x: bar.x + Self::GAP,
            y: bar.y + 2,
            w: right - Self::GAP - (bar.x + Self::GAP),
            h: 20,
        }
    }

    /// Copy progress: headline (left part of the title) and warning (right).
    pub fn banner_headline(&self) -> Rect {
        let t = self.title(false);
        Rect {
            w: t.w - Self::WARN_W - Self::GAP,
            ..t
        }
    }

    pub fn banner_warning(&self) -> Rect {
        let t = self.title(false);
        Rect {
            x: t.x + t.w - Self::WARN_W,
            w: Self::WARN_W,
            ..t
        }
    }

    /// Thin bars under the banner text: 0 = this file, 1 = whole job.
    pub fn banner_bar(&self, bar: usize) -> Rect {
        let t = self.title(false);
        let p = self.page_label();
        Rect {
            x: t.x,
            y: t.y + t.h + 1 + bar as i32 * 5,
            w: p.x + p.w - t.x,
            h: 3,
        }
    }

    pub fn header(&self) -> Rect {
        let m = self.main();
        Rect {
            x: m.x + Self::GAP,
            y: m.y + Self::BAR_H + 2,
            w: m.w - 2 * Self::GAP,
            h: Self::HEADER_H,
        }
    }

    fn rows_top(&self) -> i32 {
        self.header().y + Self::HEADER_H + 2
    }

    /// As many whole rows as fit under the header.
    pub fn rows(&self) -> usize {
        let m = self.main();
        ((m.y + m.h - self.rows_top()) / Self::ROW_STEP).max(1) as usize
    }

    pub fn row(&self, index: usize) -> Rect {
        let m = self.main();
        Rect {
            x: m.x + Self::GAP,
            y: self.rows_top() + index as i32 * Self::ROW_STEP,
            w: m.w - 2 * Self::GAP,
            h: Self::ROW_STEP - 4,
        }
    }

    fn side(&self, lower: bool) -> Rect {
        let h = (self.rect.h - Self::GAP) / 2;
        Rect {
            x: self.rect.x + self.rect.w - Self::SIDE_W,
            y: self.rect.y + if lower { h + Self::GAP } else { 0 },
            w: Self::SIDE_W,
            h,
        }
    }

    pub fn up(&self) -> Rect {
        self.side(false)
    }

    pub fn down(&self) -> Rect {
        self.side(true)
    }

    /// Column cells of `row` (or of [`Self::header`]), left to right.
    pub fn columns(&self, row: Rect, cols: &[Column]) -> Vec<Rect> {
        const PAD: i32 = 6;
        const GAP: i32 = 8;
        let fixed: i32 = cols
            .iter()
            .map(|c| match c.width {
                ColWidth::Fixed(w) => w,
                ColWidth::Flex => 0,
            })
            .sum();
        let flexes = cols.iter().filter(|c| c.width == ColWidth::Flex).count() as i32;
        let gaps = GAP * (cols.len() as i32 - 1).max(0);
        let spare = (row.w - 2 * PAD - fixed - gaps).max(0);
        let mut x = row.x + PAD;
        cols.iter()
            .map(|c| {
                let w = match c.width {
                    ColWidth::Fixed(w) => w,
                    ColWidth::Flex => spare / flexes.max(1),
                };
                let r = Rect {
                    x,
                    y: row.y,
                    w,
                    h: row.h,
                };
                x += w + GAP;
                r
            })
            .collect()
    }

    pub fn hit(&self, px: i32, py: i32, with_button: bool) -> Option<BrowserHit> {
        if self.up().contains(px, py) {
            return Some(BrowserHit::Up);
        }
        if self.down().contains(px, py) {
            return Some(BrowserHit::Down);
        }
        if with_button && self.bar_button().contains(px, py) {
            return Some(BrowserHit::BarButton);
        }
        (0..self.rows())
            .find(|&r| self.row(r).contains(px, py))
            .map(BrowserHit::Row)
    }
}

pub fn page_count(len: usize, rows: usize) -> usize {
    len.div_ceil(rows.max(1)).max(1)
}

pub fn page_of(selected: usize, rows: usize) -> usize {
    selected / rows.max(1)
}

/// First item shown on the selection's page.
pub fn page_start(selected: usize, rows: usize) -> usize {
    page_of(selected, rows) * rows.max(1)
}

/// `x/y`: page of the selection / pages.
pub fn page_label(selected: usize, rows: usize, len: usize) -> String {
    format!(
        "{}/{}",
        page_of(selected.min(len.saturating_sub(1)), rows) + 1,
        page_count(len, rows)
    )
}

/// One row at a time; crossing a page edge flips the page.
pub fn step(selected: usize, delta: isize, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    (selected as isize + delta).clamp(0, len as isize - 1) as usize
}

/// Whole pages, keeping the row on the page. Past the first or last page it
/// goes to the first or last item.
pub fn page_step(selected: usize, pages: isize, rows: usize, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    let rows = rows.max(1);
    let last_page = page_count(len, rows) as isize - 1;
    let page = page_of(selected, rows) as isize;
    let target = page + pages;
    if target < 0 {
        return 0;
    }
    if target > last_page {
        return len - 1;
    }
    (target as usize * rows + selected % rows).min(len - 1)
}

/// Item under visible `row`, if that row has one.
pub fn index_for_row(selected: usize, row: usize, rows: usize, len: usize) -> Option<usize> {
    let idx = page_start(selected, rows) + row;
    (row < rows && idx < len).then_some(idx)
}

/// K1 as a stepper: one row per detent on relative encoders, one row per two
/// CC values on absolute ones (an absolute knob stops at its end values).
#[derive(Debug, Default, Clone, Copy)]
pub struct KnobStepper {
    last: Option<u8>,
    acc: i32,
}

impl KnobStepper {
    const CC_PER_ROW: i32 = 2;

    pub fn steps(&mut self, encoding: KnobEncoding, raw: u8) -> isize {
        match encoding {
            KnobEncoding::RelativeSigned => relative_cc_delta(raw).signum() as isize,
            KnobEncoding::Absolute => {
                let raw = raw.min(127);
                let Some(last) = self.last.replace(raw) else {
                    return 0;
                };
                self.acc += raw as i32 - last as i32;
                let steps = self.acc / Self::CC_PER_ROW;
                self.acc -= steps * Self::CC_PER_ROW;
                steps as isize
            }
        }
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// UP / DOWN held: after [`Self::DELAY`] it pages, then repeats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HoldRepeat {
    pub dir: isize,
    next: Instant,
}

impl HoldRepeat {
    pub const DELAY: Duration = Duration::from_millis(500);
    pub const REPEAT: Duration = Duration::from_millis(350);

    pub fn start(dir: isize, now: Instant) -> Self {
        Self {
            dir,
            next: now + Self::DELAY,
        }
    }

    /// Page step due now?
    pub fn due(&mut self, now: Instant) -> bool {
        if now < self.next {
            return false;
        }
        self.next = now + Self::REPEAT;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stepping_past_a_page_edge_flips_the_page() {
        let (rows, len) = (6, 20);
        assert_eq!(page_label(0, rows, len), "1/4");
        // Last row of page 1 → first row of page 2.
        let s = step(5, 1, len);
        assert_eq!((s, page_of(s, rows), s - page_start(s, rows)), (6, 1, 0));
        // First row of page 2 → last row of page 1.
        let s = step(6, -1, len);
        assert_eq!((s, page_of(s, rows), s - page_start(s, rows)), (5, 0, 5));
        // Clamps at both ends of the whole list.
        assert_eq!(step(0, -1, len), 0);
        assert_eq!(step(19, 1, len), 19);
        assert_eq!(page_label(19, rows, len), "4/4");
        assert_eq!(index_for_row(19, 1, rows, len), Some(19));
        assert_eq!(index_for_row(19, 2, rows, len), None, "short last page");
        assert_eq!(step(0, 3, 0), 0);
    }

    #[test]
    fn page_step_keeps_the_row_and_clamps() {
        let (rows, len) = (6, 20);
        assert_eq!(page_step(2, 1, rows, len), 8);
        assert_eq!(page_step(8, -1, rows, len), 2);
        assert_eq!(page_step(16, 1, rows, len), 19, "past the last page: last item");
        assert_eq!(page_step(17, 1, rows, len), 19);
        assert_eq!(page_step(3, -1, rows, len), 0, "before the first page: first item");
        assert_eq!(page_step(13, 1, rows, len), 19, "row clipped on a short last page");
    }

    #[test]
    fn absolute_knob_moves_one_row_per_two_values() {
        let mut k = KnobStepper::default();
        assert_eq!(k.steps(KnobEncoding::Absolute, 64), 0, "first value only anchors");
        assert_eq!(k.steps(KnobEncoding::Absolute, 65), 0);
        assert_eq!(k.steps(KnobEncoding::Absolute, 66), 1);
        assert_eq!(k.steps(KnobEncoding::Absolute, 72), 3);
        assert_eq!(k.steps(KnobEncoding::Absolute, 71), 0);
        assert_eq!(k.steps(KnobEncoding::Absolute, 70), -1);
        let mut r = KnobStepper::default();
        assert_eq!(r.steps(KnobEncoding::RelativeSigned, 1), 1);
        assert_eq!(r.steps(KnobEncoding::RelativeSigned, 127), -1);
    }

    #[test]
    fn hold_pages_after_a_delay_then_repeats() {
        let t = Instant::now();
        let mut h = HoldRepeat::start(1, t);
        assert!(!h.due(t + Duration::from_millis(100)));
        assert!(h.due(t + HoldRepeat::DELAY));
        assert!(!h.due(t + HoldRepeat::DELAY + Duration::from_millis(100)));
        assert!(h.due(t + HoldRepeat::DELAY + HoldRepeat::REPEAT));
    }

    #[test]
    fn columns_fill_the_row_without_overlap() {
        let b = BrowserLayout::new(Rect {
            x: 16,
            y: 84,
            w: 768,
            h: 260,
        });
        let row = b.row(0);
        let cells = b.columns(row, &[ARTIST, TITLE, LENGTH, STATUS]);
        for pair in cells.windows(2) {
            assert!(pair[0].x + pair[0].w < pair[1].x);
        }
        let last = cells.last().unwrap();
        assert!(last.x + last.w <= row.x + row.w);
        assert!(cells[1].w > 200, "title gets the rest: {}", cells[1].w);
        assert_eq!(b.rows(), 6, "fills the list height");
        let bottom = b.row(b.rows() - 1);
        assert!(bottom.y + bottom.h <= b.rect.y + b.rect.h);
    }
}
