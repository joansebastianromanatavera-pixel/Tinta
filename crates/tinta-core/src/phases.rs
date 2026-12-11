//! Built-in pipeline phases that operate on the book model.

use crate::language;
use crate::model::{note_index, Block, Book};
use crate::pipeline::{Phase, PhaseError, Pipeline};
use crate::typography::{self, Vocabulary};

/// Deep typographic cleanup of every text block (phase 6).
pub struct TypographyCleanup;

impl Phase for TypographyCleanup {
    fn name(&self) -> &'static str {
        "Limpieza tipográfica"
    }

    fn apply(&self, mut book: Book) -> Result<Book, PhaseError> {
        let vocabulary = Vocabulary::from_texts(book.chapters().flat_map(|chapter| {
            let blocks = chapter.blocks.iter().filter_map(Block::text);
            blocks.chain(chapter.notes.iter().map(|note| note.text.as_str()))
        }));
        for title in book.parts.iter_mut().filter_map(|part| part.title.as_mut()) {
            *title = typography::clean(title);
        }
        for chapter in book.chapters_mut() {
            chapter.title = typography::clean(&chapter.title);
            for text in chapter.blocks.iter_mut().filter_map(Block::text_mut) {
                *text = typography::clean_with(text, &vocabulary);
            }
            for note in &mut chapter.notes {
                note.text = typography::clean_with(&note.text, &vocabulary);
            }
        }
        Ok(book)
    }
}

/// Marks the first paragraph of each chapter so it is rendered with a drop
/// cap and small caps, like a professionally typeset edition. Front matter
/// is not a chapter opening and keeps plain paragraphs.
pub struct MarkOpeningParagraphs;

impl Phase for MarkOpeningParagraphs {
    fn name(&self) -> &'static str {
        "Inicio de capítulos"
    }

    fn apply(&self, mut book: Book) -> Result<Book, PhaseError> {
        for chapter in book.chapters_mut() {
            let opens_chapter = !chapter.front_matter;
            let mut paragraphs = chapter.blocks.iter_mut().filter_map(|block| match block {
                Block::Paragraph { opening, .. } => Some(opening),
                _ => None,
            });
            if let Some(first) = paragraphs.next() {
                *first = opens_chapter;
            }
            paragraphs.for_each(|opening| *opening = false);
        }
        Ok(book)
    }
}

/// Removes chapters that contain no blocks, e.g. blank pages in a PDF.
pub struct DropEmptyChapters;

impl Phase for DropEmptyChapters {
    fn name(&self) -> &'static str {
        "Capítulos vacíos"
    }

    fn apply(&self, mut book: Book) -> Result<Book, PhaseError> {
        for part in &mut book.parts {
            part.chapters.retain(|chapter| !chapter.blocks.is_empty());
        }
        book.parts.retain(|part| !part.chapters.is_empty());
        if book.parts.is_empty() {
            return Err(PhaseError("El libro no tiene contenido".into()));
        }
        Ok(book)
    }
}

/// Fills in the book language, which drives hyphenation and the
/// dictionary on the Kindle. A language already known is kept.
pub struct DetectLanguage;

impl Phase for DetectLanguage {
    fn name(&self) -> &'static str {
        "Idioma"
    }

    fn apply(&self, mut book: Book) -> Result<Book, PhaseError> {
        if book.metadata.language.is_none() {
            book.metadata.language = language::detect(&book).map(str::to_owned);
        }
        Ok(book)
    }
}

/// Last check before packaging: the book must be presentable.
pub struct Validate;

impl Phase for Validate {
    fn name(&self) -> &'static str {
        "Validación"
    }

    fn apply(&self, book: Book) -> Result<Book, PhaseError> {
        if book.metadata.title.trim().is_empty() {
            return Err(PhaseError("El libro no tiene título".into()));
        }
        if let Some(index) = book
            .chapters()
            .position(|chapter| chapter.title.trim().is_empty())
        {
            return Err(PhaseError(format!(
                "El capítulo {} no tiene título",
                index + 1
            )));
        }
        validate_note_calls(&book)?;
        let has_text = book
            .chapters()
            .flat_map(|chapter| &chapter.blocks)
            .any(|block| matches!(block, Block::Paragraph { .. } | Block::Quote { .. }));
        if !has_text {
            return Err(PhaseError("El libro no tiene texto".into()));
        }
        Ok(book)
    }
}

/// Every note call points to a note of its own chapter.
fn validate_note_calls(book: &Book) -> Result<(), PhaseError> {
    for (number, chapter) in book.chapters().enumerate() {
        let missing = chapter
            .blocks
            .iter()
            .filter_map(Block::text)
            .flat_map(str::chars)
            .filter_map(note_index)
            .find(|&index| index >= chapter.notes.len());
        if let Some(index) = missing {
            return Err(PhaseError(format!(
                "La nota {} del capítulo {} no existe",
                index + 1,
                number + 1
            )));
        }
    }
    Ok(())
}

/// Every phase, in the order a conversion runs them: empty chapters go
/// first so nothing is cleaned in vain, the text is cleaned before the
/// opening paragraphs are marked, and validation has the last word.
pub fn standard_pipeline() -> Pipeline {
    Pipeline::new()
        .with(DropEmptyChapters)
        .with(TypographyCleanup)
        .with(MarkOpeningParagraphs)
        .with(DetectLanguage)
        .with(Validate)
}
