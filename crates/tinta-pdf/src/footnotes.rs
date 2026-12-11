//! Takes footnotes out of the text flow.
//!
//! Footnotes are the run of lines, set smaller than the body, at the foot
//! of a page. Each note opens with its label (`1`, `2.`, `*`, `†` or a
//! superscript); lines without one continue the note above. When the run
//! has no label at all it continues the last note of the previous page,
//! and when there is no such note it is not a footnote (a caption, a small
//! epigraph) and stays in the text.

use crate::layout::{Page, TextLine, NOTE_CALL};
use crate::metrics::Metrics;
use tinta_core::{note_call, Note};

/// Lines set below this share of the body size are small enough to be
/// footnotes.
const NOTE_SIZE_RATIO: f32 = 0.92;
/// Longest numeric label: footnotes past 999 on a page do not exist.
const MAX_LABEL_DIGITS: usize = 3;
/// Characters a numeric label may end with (`1.`, `1)`).
const LABEL_TERMINATORS: [char; 2] = ['.', ')'];
/// Reference marks used as labels, possibly repeated (`**`, `††`).
pub(crate) const LABEL_SYMBOLS: [char; 6] = ['*', '†', '‡', '§', '¶', '‖'];
const MAX_SYMBOL_LABEL_LEN: usize = 3;

/// Removes the footnotes of every page and returns them, page by page.
pub(crate) fn extract(pages: &mut [Page], metrics: Metrics) -> Vec<Vec<Note>> {
    let mut notes: Vec<Vec<Note>> = Vec::with_capacity(pages.len());
    for page in pages {
        let found = note_block_start(page, metrics).and_then(|start| {
            let parsed = parse(&page.lines[start..]);
            let previous = notes.last_mut().and_then(|page| page.last_mut());
            parsed
                .attach(previous)
                .map(|page_notes| (start, page_notes))
        });
        match found {
            Some((start, page_notes)) => {
                page.lines.truncate(start);
                notes.push(page_notes);
            }
            None => notes.push(Vec::new()),
        }
    }
    notes
}

/// Index of the first line of the small run at the foot of the page, when
/// body text stands above it.
fn note_block_start(page: &Page, metrics: Metrics) -> Option<usize> {
    let is_small = |line: &TextLine| line.font_size < metrics.body_size * NOTE_SIZE_RATIO;
    let start = page
        .lines
        .iter()
        .rposition(|line| !is_small(line))
        .map_or(0, |last_body| last_body + 1);
    (start > 0 && start < page.lines.len()).then_some(start)
}

/// The notes of one page, and the text that continues a note of the page
/// before.
struct Parsed {
    continuation: Option<String>,
    notes: Vec<Note>,
}

impl Parsed {
    /// Appends the continuation to `previous` and yields the page notes,
    /// or `None` when the run turns out not to be footnotes.
    fn attach(self, previous: Option<&mut Note>) -> Option<Vec<Note>> {
        match (self.continuation, previous) {
            (Some(text), Some(previous)) => {
                previous.text.push('\n');
                previous.text.push_str(&text);
                Some(self.notes)
            }
            (Some(_), None) => None,
            (None, _) if self.notes.is_empty() => None,
            (None, _) => Some(self.notes),
        }
    }
}

fn parse(lines: &[TextLine]) -> Parsed {
    let mut parsed = Parsed {
        continuation: None,
        notes: Vec::new(),
    };
    for line in lines {
        if let Some(note) = split_label(line) {
            parsed.notes.push(note);
            continue;
        }
        let text = restore_calls(&line.text, &line.note_calls);
        match parsed.notes.last_mut() {
            Some(note) => append_line(&mut note.text, &text),
            None => append_line(parsed.continuation.get_or_insert_with(String::new), &text),
        }
    }
    parsed
}

fn append_line(text: &mut String, line: &str) {
    if !text.is_empty() {
        text.push('\n');
    }
    text.push_str(line.trim());
}

/// A note that opens with its label, or `None` when the line has none.
fn split_label(line: &TextLine) -> Option<Note> {
    let text = line.text.trim_start();
    if let Some(rest) = text.strip_prefix(NOTE_CALL) {
        let (label, others) = line.note_calls.split_first()?;
        return note(label, &restore_calls(rest, others));
    }
    let restored = restore_calls(text, &line.note_calls);
    let label_len = numeric_label_len(&restored).or_else(|| symbol_label_len(&restored))?;
    let (label, rest) = restored.split_at(label_len);
    note(label.trim_end_matches(LABEL_TERMINATORS), rest)
}

fn note(label: &str, rest: &str) -> Option<Note> {
    let text = rest.trim();
    (!text.is_empty()).then(|| Note {
        label: label.to_owned(),
        text: text.to_owned(),
    })
}

/// Length of a `12`, `12.` or `12)` label followed by a space.
fn numeric_label_len(text: &str) -> Option<usize> {
    let digits = text.chars().take_while(char::is_ascii_digit).count();
    if digits == 0 || digits > MAX_LABEL_DIGITS {
        return None;
    }
    let after = &text[digits..];
    let terminator = after
        .chars()
        .next()
        .filter(|c| LABEL_TERMINATORS.contains(c))
        .map_or(0, char::len_utf8);
    after[terminator..]
        .starts_with(char::is_whitespace)
        .then_some(digits + terminator)
}

/// Length of a `*` or `††` label.
fn symbol_label_len(text: &str) -> Option<usize> {
    let symbols: Vec<char> = text
        .chars()
        .take_while(|c| LABEL_SYMBOLS.contains(c))
        .collect();
    (!symbols.is_empty() && symbols.len() <= MAX_SYMBOL_LABEL_LEN)
        .then(|| symbols.iter().map(|c| c.len_utf8()).sum())
}

/// Pairs the note calls of the text with the footnotes of their page.
///
/// Notes get book-wide indices in the order they are called; the outline
/// later renumbers them within each chapter.
pub(crate) struct Calls {
    pages: Vec<Vec<Option<Note>>>,
    resolved: Vec<Note>,
}

impl Calls {
    pub fn new(pages: Vec<Vec<Note>>) -> Self {
        Self {
            pages: pages
                .into_iter()
                .map(|notes| notes.into_iter().map(Some).collect())
                .collect(),
            resolved: Vec::new(),
        }
    }

    /// The text of a line on `page` with each call to one of the page's
    /// footnotes turned into a core note call. Calls to no footnote become
    /// their label as plain text.
    pub fn link(&mut self, page: usize, line: &TextLine) -> String {
        let mut labels = line.note_calls.iter();
        let mut out = String::with_capacity(line.text.len());
        for c in line.text.chars() {
            if c != NOTE_CALL {
                out.push(c);
                continue;
            }
            let Some(label) = labels.next() else {
                continue;
            };
            match self.take(page, label).and_then(note_call) {
                Some(call) => out.push(call),
                None => out.push_str(label),
            }
        }
        out
    }

    /// Book-wide index of the first unused footnote of `page` with `label`.
    fn take(&mut self, page: usize, label: &str) -> Option<usize> {
        let note = self
            .pages
            .get_mut(page)?
            .iter_mut()
            .find(|note| note.as_ref().is_some_and(|note| note.label == label))?
            .take()?;
        self.resolved.push(note);
        Some(self.resolved.len() - 1)
    }

    /// Book-wide indices of the footnotes of `page` that nothing called.
    pub fn uncalled(&mut self, page: usize) -> Vec<usize> {
        let Some(notes) = self.pages.get_mut(page) else {
            return Vec::new();
        };
        let start = self.resolved.len();
        self.resolved
            .extend(notes.iter_mut().filter_map(Option::take));
        (start..self.resolved.len()).collect()
    }

    pub fn into_notes(self) -> Vec<Note> {
        self.resolved
    }
}

/// Puts the labels of note calls back as plain text, for superscripts that
/// call no note (an exponent, a call inside a note).
pub(crate) fn restore_calls(text: &str, labels: &[String]) -> String {
    let mut labels = labels.iter();
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c == NOTE_CALL {
            out.push_str(labels.next().map_or("", String::as_str));
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str) -> TextLine {
        TextLine {
            text: text.into(),
            ..TextLine::default()
        }
    }

    #[test]
    fn numeric_labels_in_their_usual_shapes() {
        for (text, label) in [("1 Nota", "1"), ("12. Nota", "12"), ("3) Nota", "3")] {
            assert_eq!(split_label(&line(text)).unwrap().label, label, "{text}");
        }
    }

    #[test]
    fn a_year_or_a_bare_number_is_not_a_label() {
        for text in ["1990 fue un año", "7", "12abc", "1.5 litros"] {
            assert_eq!(split_label(&line(text)), None, "{text}");
        }
    }

    #[test]
    fn symbol_labels() {
        assert_eq!(split_label(&line("** Nota")).unwrap().label, "**");
        assert_eq!(split_label(&line("†Nota")).unwrap().label, "†");
    }
}
