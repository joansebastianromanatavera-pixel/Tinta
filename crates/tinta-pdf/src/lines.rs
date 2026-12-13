//! Groups positioned glyphs, in content order, into the [`TextLine`]s of
//! the layout model. Pure logic: the engine adapter feeds it.

use crate::footnotes::LABEL_SYMBOLS;
use crate::layout::{TextLine, NOTE_CALL};
use crate::metrics::size_key;

/// A glyph whose baseline moves more than this fraction of its size has
/// started a new line.
const BASELINE_JUMP_RATIO: f32 = 0.5;
/// Whitespace wider than this many ems between two glyphs on the same
/// baseline is a column gutter or a tab stop, not a word space: the glyphs
/// belong to different lines.
const MAX_WORD_GAP_EM: f32 = 1.0;
/// Whitespace wider than this many ems between glyphs is a word space the
/// engine did not report.
const MIN_WORD_GAP_EM: f32 = 0.15;
/// A glyph at most this share of the line's size…
const SUPERSCRIPT_SIZE_RATIO: f32 = 0.8;
/// …raised at least this share of it above the baseline is a superscript.
const SUPERSCRIPT_RISE_RATIO: f32 = 0.15;

/// The box of a glyph in PDF space: `y` grows upwards and `bottom` is the
/// baseline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct GlyphBox {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
}

/// Groups glyphs, in content order, into lines.
pub(crate) struct LineCollector {
    page_height: f32,
    lines: Vec<TextLine>,
    current: Option<LineDraft>,
}

struct LineDraft {
    glyphs: Vec<DraftGlyph>,
    /// Baseline of the first glyph, to notice when a new line starts.
    baseline: f32,
    /// Largest glyph so far: a superscript's raised baseline is no jump.
    size: f32,
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
    all_bold: bool,
}

/// A glyph of a line being built. `baseline` grows upwards, as in PDF.
#[derive(Debug, Clone, Copy, PartialEq)]
enum DraftGlyph {
    Space,
    Visible { c: char, size: f32, baseline: f32 },
}

impl LineCollector {
    pub(crate) fn new(page_height: f32) -> Self {
        Self {
            page_height,
            lines: Vec::new(),
            current: None,
        }
    }

    pub(crate) fn push_space(&mut self) {
        if let Some(line) = &mut self.current {
            line.glyphs.push(DraftGlyph::Space);
        }
    }

    pub(crate) fn push_glyph(&mut self, c: char, bounds: GlyphBox, size: f32, bold: bool) {
        let baseline = bounds.bottom;
        match self
            .current
            .as_ref()
            .map(|line| line.place(bounds.left, baseline, size))
        {
            Some(Placement::Elsewhere) => self.end_line(),
            Some(Placement::AfterSpace) => self.push_space(),
            Some(Placement::Adjacent) | None => {}
        }
        let top = self.page_height - bounds.top;
        let bottom = self.page_height - baseline;
        let line = self.current.get_or_insert_with(|| LineDraft {
            glyphs: Vec::new(),
            baseline,
            size,
            left: bounds.left,
            right: bounds.right,
            top,
            bottom,
            all_bold: true,
        });
        line.glyphs.push(DraftGlyph::Visible { c, size, baseline });
        line.size = line.size.max(size);
        line.left = line.left.min(bounds.left);
        line.right = line.right.max(bounds.right);
        line.top = line.top.min(top);
        line.bottom = line.bottom.max(bottom);
        line.all_bold &= bold;
    }

    fn end_line(&mut self) {
        if let Some(draft) = self.current.take() {
            if let Some(line) = draft.into_line() {
                self.lines.push(line);
            }
        }
    }

    pub(crate) fn finish(mut self) -> Vec<TextLine> {
        self.end_line();
        self.lines
    }
}

/// Where a new glyph falls relative to the line being built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Placement {
    /// Right after the last glyph.
    Adjacent,
    /// After a word space the engine did not report.
    AfterSpace,
    /// On another line: another baseline, back to the left or past a gutter.
    Elsewhere,
}

impl LineDraft {
    fn place(&self, left: f32, baseline: f32, size: f32) -> Placement {
        let em = size.max(self.size);
        let gap = left - self.right;
        if (self.baseline - baseline).abs() > em * BASELINE_JUMP_RATIO
            || left < self.left
            || gap > em * MAX_WORD_GAP_EM
        {
            Placement::Elsewhere
        } else if gap > em * MIN_WORD_GAP_EM
            && !matches!(self.glyphs.last(), Some(DraftGlyph::Space))
        {
            Placement::AfterSpace
        } else {
            Placement::Adjacent
        }
    }

    fn into_line(self) -> Option<TextLine> {
        let composed = compose(&self.glyphs)?;
        Some(TextLine {
            font_size: composed.font_size,
            text: composed.text,
            left: self.left,
            right: self.right,
            top: self.top,
            bottom: self.bottom,
            bold: self.all_bold,
            note_calls: composed.note_calls,
        })
    }
}

/// The text of a line, with superscript note calls set apart.
#[derive(Debug)]
struct Composed {
    text: String,
    note_calls: Vec<String>,
    font_size: f32,
}

/// Builds the text of a line. Runs of small, raised digits or reference
/// marks become [`NOTE_CALL`]s, their labels kept in order; everything else
/// is text with single spaces. `None` for a line with no visible glyph.
fn compose(glyphs: &[DraftGlyph]) -> Option<Composed> {
    let font_size = dominant_size(glyphs)?;
    let baseline = main_baseline(glyphs, font_size);
    let mut text = String::new();
    let mut note_calls = Vec::new();
    let mut label = String::new();
    for glyph in glyphs {
        match *glyph {
            DraftGlyph::Visible {
                c,
                size,
                baseline: raised,
            } if is_call_char(c)
                && size <= font_size * SUPERSCRIPT_SIZE_RATIO
                && raised >= baseline + font_size * SUPERSCRIPT_RISE_RATIO =>
            {
                label.push(c);
            }
            DraftGlyph::Visible { c, .. } => {
                close_call(&mut text, &mut note_calls, &mut label);
                text.push(c);
            }
            DraftGlyph::Space => {
                close_call(&mut text, &mut note_calls, &mut label);
                text.push(' ');
            }
        }
    }
    close_call(&mut text, &mut note_calls, &mut label);
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(Composed {
        text,
        note_calls,
        font_size,
    })
}

/// Ends the superscript run in `label`, if any, as a note call that sits
/// right after the word it annotates.
fn close_call(text: &mut String, note_calls: &mut Vec<String>, label: &mut String) {
    if label.is_empty() {
        return;
    }
    text.truncate(text.trim_end().len());
    text.push(NOTE_CALL);
    note_calls.push(std::mem::take(label));
}

fn is_call_char(c: char) -> bool {
    c.is_ascii_digit() || LABEL_SYMBOLS.contains(&c)
}

/// The size of most glyphs, so a superscript note mark does not count.
fn dominant_size(glyphs: &[DraftGlyph]) -> Option<f32> {
    let mut sizes: Vec<f32> = visible(glyphs).map(|(_, size, _)| size).collect();
    sizes.sort_by(f32::total_cmp);
    sizes
        .chunk_by(|a, b| size_key(*a) == size_key(*b))
        .max_by_key(|group| group.len())
        .map(|group| group[0])
}

/// Median baseline of the glyphs set at the line's size.
fn main_baseline(glyphs: &[DraftGlyph], font_size: f32) -> f32 {
    let key = size_key(font_size);
    let mut baselines: Vec<f32> = visible(glyphs)
        .filter(|&(_, size, _)| size_key(size) == key)
        .map(|(_, _, baseline)| baseline)
        .collect();
    baselines.sort_by(f32::total_cmp);
    baselines
        .get(baselines.len() / 2)
        .copied()
        .unwrap_or_default()
}

fn visible(glyphs: &[DraftGlyph]) -> impl Iterator<Item = (char, f32, f32)> + '_ {
    glyphs.iter().filter_map(|glyph| match *glyph {
        DraftGlyph::Visible { c, size, baseline } => Some((c, size, baseline)),
        DraftGlyph::Space => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: f32 = 11.0;
    const BASELINE: f32 = 500.0;
    const SUPER: f32 = 6.5;
    /// How high a superscript sits above the baseline.
    const RISE: f32 = 4.0;

    fn glyphs(text: &str, size: f32, baseline: f32) -> Vec<DraftGlyph> {
        text.chars()
            .map(|c| {
                if c == ' ' {
                    DraftGlyph::Space
                } else {
                    DraftGlyph::Visible { c, size, baseline }
                }
            })
            .collect()
    }

    fn body(text: &str) -> Vec<DraftGlyph> {
        glyphs(text, BODY, BASELINE)
    }

    fn superscript(text: &str) -> Vec<DraftGlyph> {
        glyphs(text, SUPER, BASELINE + RISE)
    }

    #[test]
    fn raised_small_digits_are_a_note_call() {
        let line = [body("palabra"), superscript("12"), body(" sigue")].concat();

        let composed = compose(&line).unwrap();

        assert_eq!(composed.text, "palabra\u{FFFC} sigue");
        assert_eq!(composed.note_calls, ["12"]);
        assert!((composed.font_size - BODY).abs() < f32::EPSILON);
    }

    #[test]
    fn a_space_before_a_call_is_dropped() {
        let line = [body("palabra "), superscript("*"), body(" sigue")].concat();

        assert_eq!(compose(&line).unwrap().text, "palabra\u{FFFC} sigue");
    }

    #[test]
    fn a_call_can_open_the_line() {
        let line = [superscript("3"), body(" Nota.")].concat();

        let composed = compose(&line).unwrap();

        assert_eq!(composed.text, "\u{FFFC} Nota.");
        assert_eq!(composed.note_calls, ["3"]);
    }

    #[test]
    fn small_digits_on_the_baseline_are_text() {
        let line = [body("año "), glyphs("1990", SUPER, BASELINE)].concat();

        let composed = compose(&line).unwrap();

        assert_eq!(composed.text, "año 1990");
        assert_eq!(composed.note_calls, Vec::<String>::new());
    }

    #[test]
    fn raised_letters_are_text_not_calls() {
        let line = [body("1."), superscript("a"), body(" edición")].concat();

        assert_eq!(compose(&line).unwrap().text, "1.a edición");
    }

    #[test]
    fn a_line_of_spaces_is_no_line() {
        assert!(compose(&body("   ")).is_none());
    }
}
