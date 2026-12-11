//! Two-column pages, written row by row across both columns as some PDF
//! producers do.

use super::{BODY_SIZE, LEADING, MARGIN, PAGE_HEIGHT, PAGE_WIDTH};
use tinta_pdf::layout::{Page, TextLine};

pub const GUTTER: f32 = 24.0;
pub const COLUMN_WIDTH: f32 = (PAGE_WIDTH - 2.0 * MARGIN - GUTTER) / 2.0;
pub const RIGHT_COLUMN: f32 = MARGIN + COLUMN_WIDTH + GUTTER;
const INDENT: f32 = 12.0;
const FIRST_TOP: f32 = 80.0;

/// A column line: `>` at the start marks a paragraph's indented first
/// line, `<` at the end a short last line.
fn line(spec: &str, column_left: f32, row: usize) -> TextLine {
    let indented = spec.starts_with('>');
    let short = spec.ends_with('<');
    let text = spec.trim_start_matches('>').trim_end_matches('<');
    let left = column_left + if indented { INDENT } else { 0.0 };
    let right = column_left
        + if short {
            COLUMN_WIDTH / 2.0
        } else {
            COLUMN_WIDTH
        };
    #[allow(clippy::cast_precision_loss)]
    let top = FIRST_TOP + row as f32 * LEADING;
    TextLine {
        text: text.into(),
        left,
        right,
        top,
        bottom: top + BODY_SIZE,
        font_size: BODY_SIZE,
        ..TextLine::default()
    }
}

/// A page with two columns, written row by row across both columns as
/// some PDF producers do, plus any extra lines.
pub fn two_columns(left: &[&str], right: &[&str], extra: Vec<TextLine>) -> Page {
    let mut lines = Vec::new();
    for row in 0..left.len().max(right.len()) {
        if let Some(spec) = left.get(row) {
            lines.push(line(spec, MARGIN, row));
        }
        if let Some(spec) = right.get(row) {
            lines.push(line(spec, RIGHT_COLUMN, row));
        }
    }
    lines.extend(extra);
    Page {
        width: PAGE_WIDTH,
        height: PAGE_HEIGHT,
        lines,
        image_count: 0,
    }
}

pub const LEFT: [&str; 5] = [
    ">Era una vez una casa junto",
    "al mar donde vivía una familia",
    "de pescadores muy humildes.<",
    ">Cada mañana salían antes del",
    "alba y volvían cuando el sol",
];
pub const RIGHT: [&str; 5] = [
    "ya se escondía tras el faro.<",
    ">Un día llegó una carta que",
    "nadie esperaba y que lo cambió",
    "todo para siempre en aquella",
    "casa junto al mar.<",
];
