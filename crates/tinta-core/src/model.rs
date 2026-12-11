//! The internal book model every source is normalised into.
//!
//! A book is organised as parts that contain chapters, giving the two-level
//! table of contents used by published books. Books without parts use a
//! single untitled part.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Book {
    pub metadata: Metadata,
    pub parts: Vec<Part>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Metadata {
    pub title: String,
    pub authors: Vec<String>,
    /// BCP 47 language tag, e.g. `es` or `en-US`.
    pub language: Option<String>,
    pub series: Option<Series>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Series {
    pub name: String,
    pub index: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Part {
    /// `None` when the book has no part divisions.
    pub title: Option<String>,
    pub chapters: Vec<Chapter>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Chapter {
    pub title: String,
    pub blocks: Vec<Block>,
    /// Matter before the first real chapter (title page, dedication,
    /// epigraph): "Go to beginning" skips it and it gets no drop cap.
    #[serde(default)]
    pub front_matter: bool,
    /// Footnotes, called from the text by [`note_call`] markers whose
    /// index is the position of the note in this list.
    #[serde(default)]
    pub notes: Vec<Note>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Note {
    /// Mark the source used for the note: `1`, `*`, `†`…
    pub label: String,
    pub text: String,
}

/// First code point of the markers that call notes from the text: the
/// Supplementary Private Use Area-A, which no real text uses and no
/// typographic rule touches.
const NOTE_CALL_BASE: u32 = 0xF_0000;
/// Last code point of that area that is a valid character.
const NOTE_CALL_LAST: u32 = 0xF_FFFD;

/// The marker that calls the note at `index` of its chapter, or `None`
/// past the 65 534 notes a chapter can hold.
pub fn note_call(index: usize) -> Option<char> {
    let code = u32::try_from(index).ok()?.checked_add(NOTE_CALL_BASE)?;
    (code <= NOTE_CALL_LAST).then(|| char::from_u32(code))?
}

/// The chapter note index a marker calls, if `c` is a note call.
pub fn note_index(c: char) -> Option<usize> {
    let code = u32::from(c);
    (NOTE_CALL_BASE..=NOTE_CALL_LAST)
        .contains(&code)
        .then(|| usize::try_from(code - NOTE_CALL_BASE).ok())?
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Block {
    Heading {
        level: u8,
        text: String,
    },
    /// `opening` marks the first paragraph of a chapter, rendered with a
    /// drop cap and small caps.
    Paragraph {
        text: String,
        opening: bool,
    },
    Quote {
        text: String,
    },
    Image {
        source: String,
        alt: String,
    },
}

impl Block {
    pub fn paragraph(text: impl Into<String>) -> Self {
        Self::Paragraph {
            text: text.into(),
            opening: false,
        }
    }

    /// The block's text, if it carries any.
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Heading { text, .. } | Self::Paragraph { text, .. } | Self::Quote { text } => {
                Some(text)
            }
            Self::Image { .. } => None,
        }
    }

    /// Mutable access to the block's text, if it carries any.
    pub fn text_mut(&mut self) -> Option<&mut String> {
        match self {
            Self::Heading { text, .. } | Self::Paragraph { text, .. } | Self::Quote { text } => {
                Some(text)
            }
            Self::Image { .. } => None,
        }
    }
}

impl Book {
    pub fn chapters(&self) -> impl Iterator<Item = &Chapter> {
        self.parts.iter().flat_map(|part| part.chapters.iter())
    }

    pub fn chapters_mut(&mut self) -> impl Iterator<Item = &mut Chapter> {
        self.parts
            .iter_mut()
            .flat_map(|part| part.chapters.iter_mut())
    }

    pub fn chapter_count(&self) -> usize {
        self.parts.iter().map(|part| part.chapters.len()).sum()
    }
}
