//! Footnotes of a chapter: the calls inside the text and the notes that
//! close the chapter.
//!
//! A call links to its note and the note links back, which is what lets
//! the Kindle open the note in a pop-up instead of jumping to it.

use crate::xml::escape;
use std::fmt::Write as _;
use tinta_core::{note_index, Note};

/// Renders the note calls of one chapter and remembers which notes were
/// called, so each note links back to its first call only once.
pub(crate) struct NoteCalls<'a> {
    notes: &'a [Note],
    called: Vec<bool>,
}

impl<'a> NoteCalls<'a> {
    pub fn new(notes: &'a [Note]) -> Self {
        Self {
            notes,
            called: vec![false; notes.len()],
        }
    }

    /// Escapes `text` and turns its note calls into links. A call to a
    /// note that does not exist is dropped.
    pub fn inline(&mut self, text: &str) -> String {
        let mut html = String::with_capacity(text.len());
        let mut plain = String::new();
        for c in text.chars() {
            let Some(index) = note_index(c) else {
                plain.push(c);
                continue;
            };
            html.push_str(&escape(&plain));
            plain.clear();
            if let Some(note) = self.notes.get(index) {
                self.call(&mut html, index, note);
            }
        }
        html.push_str(&escape(&plain));
        html
    }

    fn call(&mut self, html: &mut String, index: usize, note: &Note) {
        let number = index + 1;
        let id = if self.called[index] {
            String::new()
        } else {
            format!(r#" id="noteref-{number}""#)
        };
        self.called[index] = true;
        let _ = write!(
            html,
            r##"<sup><a class="noteref" epub:type="noteref" role="doc-noteref" href="#note-{number}"{id}>{}</a></sup>"##,
            escape(&note.label)
        );
    }

    /// The notes that close the chapter, empty when it has none.
    pub fn section(&self) -> String {
        if self.notes.is_empty() {
            return String::new();
        }
        let mut html = String::from(r#"<section class="notes" epub:type="footnotes">"#);
        for (index, note) in self.notes.iter().enumerate() {
            let number = index + 1;
            let label = escape(&note.label);
            let mark = if self.called[index] {
                format!(r##"<a class="note-label" href="#noteref-{number}">{label}</a>"##)
            } else {
                format!(r#"<span class="note-label">{label}</span>"#)
            };
            let text = NoteCalls::new(&[]).inline(&note.text);
            let _ = write!(
                html,
                r#"<aside epub:type="footnote" role="doc-footnote" id="note-{number}"><p>{mark} {text}</p></aside>"#
            );
        }
        html.push_str("</section>");
        html
    }
}
