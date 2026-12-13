//! Folds a print drop cap, a large first letter set apart, back into the
//! paragraph it opens.

use crate::layout::TextLine;
use crate::metrics::Metrics;

/// A gap wider than this, in ems, between a drop cap and its text means the
/// cap is a whole word (`I suppose`), not the first letter of one.
const DROP_CAP_WORD_SPACE_EM: f32 = 0.3;
/// Lines wrapped around a drop cap start within this many ems of each other.
const WRAP_EDGE_TOLERANCE_EM: f32 = 0.1;

/// Folds a drop cap into the first line of text beside it. The lines
/// wrapped around the cap (they share the first line's left edge) move back
/// to the cap's edge, so the room the cap takes is not mistaken for a
/// paragraph indent; a real indent inside the cap's box is kept.
pub(crate) fn merge_drop_caps(lines: &[TextLine], metrics: Metrics) -> Vec<TextLine> {
    let mut merged: Vec<TextLine> = lines.to_vec();
    let caps: Vec<usize> = (0..merged.len())
        .filter(|&i| is_drop_cap(&merged[i], metrics))
        .collect();
    for &cap_index in caps.iter().rev() {
        let cap = merged[cap_index].clone();
        let beside: Vec<usize> = (0..merged.len())
            .filter(|&i| {
                i != cap_index
                    && !metrics.is_heading_size(merged[i].font_size)
                    && merged[i].left >= cap.left
                    && merged[i].overlaps_vertically(&cap)
            })
            .collect();
        let Some(&first) = beside.first() else {
            continue;
        };
        let spaced = merged[first].left - cap.right > metrics.em(DROP_CAP_WORD_SPACE_EM);
        let prefix = format!("{}{}", cap.text.trim(), if spaced { " " } else { "" });
        merged[first].text.insert_str(0, &prefix);
        let wrap_edge = merged[first].left;
        for &i in &beside {
            if (merged[i].left - wrap_edge).abs() <= metrics.em(WRAP_EDGE_TOLERANCE_EM) {
                merged[i].left = cap.left;
            }
        }
        merged.remove(cap_index);
    }
    merged
}

/// A single large letter, possibly after an opening quote or dash
/// (`‘T`, `«E`, `—A`).
fn is_drop_cap(line: &TextLine, metrics: Metrics) -> bool {
    let mut chars = line
        .text
        .trim()
        .trim_start_matches(|c: char| !c.is_alphanumeric())
        .chars();
    metrics.is_heading_size(line.font_size)
        && chars.next().is_some_and(char::is_alphabetic)
        && chars.next().is_none()
}
