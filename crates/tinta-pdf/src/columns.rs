//! Reading order of a page, with two-column layouts read column by column.
//!
//! A page has two columns when a vertical corridor (the gutter) leaves
//! enough long lines on each side. Lines across the gutter (a title over
//! both columns) and lines above or below the columns (running headers,
//! page numbers) split the page into bands; each band is read left column
//! first. The right column is then moved onto the left one, so indents and
//! short lines are measured the same way as on a one-column page.

use crate::layout::{join_rows, Page, TextLine};
use crate::metrics::size_key;
use std::collections::BTreeMap;

/// Lines this long or longer are column text; shorter ones (a page number,
/// a lone word) do not tell where the columns are.
const MIN_COLUMN_LINE_CHARS: usize = 12;
/// Each column holds at least this many long lines…
const MIN_COLUMN_LINES: usize = 4;
/// …and at least this share of them, so a few margin notes are no column.
const MIN_COLUMN_SHARE: f32 = 0.25;
/// The gutter is at least this many ems wide.
const MIN_GUTTER_EM: f32 = 1.0;
/// The gutter lies in this middle span of the text block width.
const GUTTER_SPAN: (f32, f32) = (0.25, 0.75);

/// Sorts the lines of a page into reading order and joins the pieces of
/// each row; the pieces of a row on either side of a gutter stay apart.
pub(crate) fn reading_order(page: &mut Page) {
    page.sort_lines();
    match Gutter::find(&page.lines) {
        Some(gutter) => page.lines = gutter.read(std::mem::take(&mut page.lines)),
        None => page.join_rows(),
    }
}

/// The corridor between the columns of a page.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Gutter {
    /// Right edge of the left column.
    left: f32,
    /// Left edge of the right column.
    right: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Right,
    /// Across the gutter, or above or below the columns.
    Across,
}

impl Gutter {
    fn find(lines: &[TextLine]) -> Option<Self> {
        let long: Vec<&TextLine> = lines
            .iter()
            .filter(|line| line.char_count() >= MIN_COLUMN_LINE_CHARS)
            .collect();
        let start = long.iter().map(|line| line.left).reduce(f32::min)?;
        let end = long.iter().map(|line| line.right).reduce(f32::max)?;
        let width = end - start;
        let (from, to) = (start + width * GUTTER_SPAN.0, start + width * GUTTER_SPAN.1);
        let em = dominant_size(&long)? * MIN_GUTTER_EM;
        long.iter()
            .map(|line| line.right)
            .filter(|&edge| (from..=to).contains(&edge))
            .filter_map(|edge| Self::at(&long, edge, em))
            .min_by_key(|gutter| gutter.crossings(&long))
    }

    /// The gutter that starts at `edge`, if the columns on either side hold
    /// enough lines and are far enough apart.
    fn at(long: &[&TextLine], edge: f32, em: f32) -> Option<Self> {
        let left = long.iter().filter(|line| line.right <= edge);
        let left_edge = left.clone().map(|line| line.right).reduce(f32::max)?;
        let right = long.iter().filter(|line| line.left > edge);
        let right_edge = right.clone().map(|line| line.left).reduce(f32::min)?;
        let gutter = Self {
            left: left_edge,
            right: right_edge,
        };
        let (left, right) = (left.count(), right.count());
        #[allow(clippy::cast_precision_loss)]
        let enough = |count: usize| {
            count >= MIN_COLUMN_LINES && count as f32 >= (left + right) as f32 * MIN_COLUMN_SHARE
        };
        (right_edge - left_edge >= em && enough(left) && enough(right)).then_some(gutter)
    }

    fn crossings(self, long: &[&TextLine]) -> usize {
        long.iter()
            .filter(|line| self.side(line) == Side::Across)
            .count()
    }

    fn side(self, line: &TextLine) -> Side {
        if line.right <= self.left {
            Side::Left
        } else if line.left >= self.right {
            Side::Right
        } else {
            Side::Across
        }
    }

    /// The lines in reading order: band by band, left column first, the
    /// right column moved onto the left one.
    fn read(self, lines: Vec<TextLine>) -> Vec<TextLine> {
        let (top, bottom) = self.column_span(&lines);
        let shift = self.right_column_shift(&lines);
        let mut reader = Reader::default();
        for mut line in lines {
            let outside = line.bottom <= top || line.top >= bottom;
            match self.side(&line) {
                Side::Left if !outside => reader.column(0, line),
                Side::Right if !outside => {
                    line.left -= shift;
                    line.right -= shift;
                    reader.column(1, line);
                }
                _ => reader.across(line),
            }
        }
        reader.finish()
    }

    /// Top and bottom of the column text, from its long lines.
    fn column_span(self, lines: &[TextLine]) -> (f32, f32) {
        let columns = lines.iter().filter(|line| {
            line.char_count() >= MIN_COLUMN_LINE_CHARS && self.side(line) != Side::Across
        });
        let top = columns.clone().map(|line| line.top).reduce(f32::min);
        let bottom = columns.map(|line| line.bottom).reduce(f32::max);
        (top.unwrap_or(f32::MIN), bottom.unwrap_or(f32::MAX))
    }

    /// How far the right column's margin is from the left column's.
    fn right_column_shift(self, lines: &[TextLine]) -> f32 {
        let margin = |side| {
            let lefts = lines
                .iter()
                .filter(|line| self.side(line) == side)
                .map(|line| line.left);
            most_common(lefts)
        };
        match (margin(Side::Left), margin(Side::Right)) {
            (Some(left), Some(right)) => right - left,
            _ => self.right - self.left,
        }
    }
}

/// Collects lines in reading order: the two columns of the current band,
/// and the run of lines across the page that separates bands. Each group
/// joins its rows when it closes.
#[derive(Default)]
struct Reader {
    ordered: Vec<TextLine>,
    band: [Vec<TextLine>; 2],
    across: Vec<TextLine>,
}

impl Reader {
    fn column(&mut self, index: usize, line: TextLine) {
        self.close_across();
        self.band[index].push(line);
    }

    fn across(&mut self, line: TextLine) {
        self.close_band();
        self.across.push(line);
    }

    fn close_band(&mut self) {
        for column in &mut self.band {
            self.ordered.extend(join_rows(std::mem::take(column)));
        }
    }

    fn close_across(&mut self) {
        self.ordered
            .extend(join_rows(std::mem::take(&mut self.across)));
    }

    fn finish(mut self) -> Vec<TextLine> {
        self.close_band();
        self.close_across();
        self.ordered
    }
}

/// The most frequent value, rounded to whole points; the smallest on a
/// tie, since indented first lines sit right of the margin.
fn most_common(values: impl Iterator<Item = f32>) -> Option<f32> {
    let mut counts: BTreeMap<i64, usize> = BTreeMap::new();
    for value in values {
        #[allow(clippy::cast_possible_truncation)]
        let key = value.round() as i64;
        *counts.entry(key).or_default() += 1;
    }
    let best = counts.values().copied().max()?;
    #[allow(clippy::cast_precision_loss)]
    counts
        .into_iter()
        .find(|&(_, count)| count == best)
        .map(|(key, _)| key as f32)
}

fn dominant_size(lines: &[&TextLine]) -> Option<f32> {
    let mut counts: BTreeMap<u32, (usize, f32)> = BTreeMap::new();
    for line in lines {
        let entry = counts
            .entry(size_key(line.font_size))
            .or_insert((0, line.font_size));
        entry.0 += line.char_count();
    }
    counts
        .into_values()
        .max_by_key(|&(chars, _)| chars)
        .map(|(_, size)| size)
}
