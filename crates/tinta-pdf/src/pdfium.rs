//! Adapter over the pdfium engine: the only module that touches it.
//!
//! It reads every glyph with its position, size and weight and groups them
//! into the [`TextLine`]s of the layout model. pdfium is a native library
//! loaded at runtime; see `scripts/fetch-pdfium.sh`.

use crate::analysis::{classify, pages_with_images, Content};
use crate::footnotes::LABEL_SYMBOLS;
use crate::layout::{Document, Page, TextLine, NOTE_CALL};
use crate::metrics::size_key;
use crate::rebuild;
use pdfium_render::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use thiserror::Error;
use tinta_core::Book;

/// Overrides the folder searched for the pdfium library.
pub const LIBRARY_DIR_VARIABLE: &str = "TINTA_PDFIUM_DIR";
/// Fonts at or above this weight are bold.
const BOLD_WEIGHT: u32 = 600;
const BOLD_NAME_MARKERS: [&str; 4] = ["bold", "black", "heavy", "semibold"];
/// A glyph whose baseline moves more than this fraction of its size has
/// started a new line.
const BASELINE_JUMP_RATIO: f32 = 0.5;
/// Rotated glyphs (margin notes, watermarks) are not part of the text flow.
const MAX_TEXT_ANGLE_DEGREES: f32 = 1.0;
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
/// pdfium reports the hyphen that breaks a word at the end of a line as
/// this control character.
const ENGINE_HYPHEN: char = '\u{2}';

/// What a character from the engine means for line building.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Glyph {
    Visible(char),
    Space,
    LineBreak,
}

fn normalize_glyph(c: char) -> Option<Glyph> {
    match c {
        '\n' | '\r' => Some(Glyph::LineBreak),
        ENGINE_HYPHEN => Some(Glyph::Visible('-')),
        // Reserved for note calls: never let the source text fake one.
        NOTE_CALL => None,
        c if c.is_whitespace() => Some(Glyph::Space),
        c if c.is_control() => None,
        c => Some(Glyph::Visible(c)),
    }
}

#[derive(Debug, Error)]
pub enum PdfError {
    #[error("No se encontró el motor de PDF (pdfium). Vuelve a instalar Tinta.")]
    LibraryMissing,
    #[error("El archivo no es un PDF válido o está dañado.")]
    Invalid,
    #[error("El PDF está protegido con contraseña.")]
    Encrypted,
    #[error("No se pudo abrir el archivo.")]
    Unreadable,
    #[error("Este PDF es un escaneo: sus páginas son imágenes sin texto.")]
    Scanned,
    #[error("El PDF no tiene texto.")]
    Empty,
    #[error("No se pudo leer la página {0}.")]
    Page(usize),
}

/// The pdfium engine, bound once per process.
pub struct PdfiumLibrary(&'static Pdfium);

static ENGINE: OnceLock<Pdfium> = OnceLock::new();
static BINDING: Mutex<()> = Mutex::new(());

impl PdfiumLibrary {
    /// Binds the pdfium library, looking first in the folder named by
    /// [`LIBRARY_DIR_VARIABLE`], then in `search_dirs`, then in the system.
    ///
    /// # Errors
    /// [`PdfError::LibraryMissing`] when no usable library is found.
    pub fn load(search_dirs: &[PathBuf]) -> Result<Self, PdfError> {
        let _guard = BINDING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(engine) = ENGINE.get() {
            return Ok(Self(engine));
        }
        let bindings = bind(search_dirs).ok_or(PdfError::LibraryMissing)?;
        Ok(Self(ENGINE.get_or_init(|| Pdfium::new(bindings))))
    }
}

fn bind(search_dirs: &[PathBuf]) -> Option<Box<dyn PdfiumLibraryBindings>> {
    let from_env = std::env::var_os(LIBRARY_DIR_VARIABLE).map(PathBuf::from);
    from_env
        .iter()
        .chain(search_dirs)
        .find_map(|dir| {
            Pdfium::bind_to_library(Pdfium::pdfium_platform_library_name_at_path(dir)).ok()
        })
        .or_else(|| Pdfium::bind_to_system_library().ok())
}

/// A book read from a PDF, with what the reading had to leave out.
#[derive(Debug, Clone, PartialEq)]
pub struct PdfBook {
    pub book: Book,
    /// Pages whose images are not in the book yet.
    pub pages_with_images: usize,
}

/// Reads a PDF into a book. `on_page` receives `(pages_read, page_count)`.
///
/// # Errors
/// See [`PdfError`]: unreadable, encrypted, scanned or empty documents.
pub fn read(
    library: &PdfiumLibrary,
    path: &Path,
    on_page: &dyn Fn(usize, usize),
) -> Result<PdfBook, PdfError> {
    let document = extract(library, path, on_page)?;
    match classify(&document) {
        Content::Text => {
            let fallback = path
                .file_stem()
                .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
            Ok(PdfBook {
                book: rebuild(&document, &fallback),
                pages_with_images: pages_with_images(&document),
            })
        }
        Content::Scanned => Err(PdfError::Scanned),
        Content::Empty => Err(PdfError::Empty),
    }
}

/// Extracts the positioned lines of every page.
///
/// # Errors
/// See [`PdfError`].
pub fn extract(
    library: &PdfiumLibrary,
    path: &Path,
    on_page: &dyn Fn(usize, usize),
) -> Result<Document, PdfError> {
    let pdf = library
        .0
        .load_pdf_from_file(path, None)
        .map_err(|error| open_error(&error))?;
    let metadata = |tag| {
        pdf.metadata()
            .get(tag)
            .map(|entry| entry.value().to_owned())
    };
    let total = usize::try_from(pdf.pages().len()).unwrap_or_default();
    let mut pages = Vec::with_capacity(total);
    for (index, page) in pdf.pages().iter().enumerate() {
        pages.push(extract_page(&page).ok_or(PdfError::Page(index + 1))?);
        on_page(index + 1, total);
    }
    Ok(Document {
        title: metadata(PdfDocumentMetadataTagType::Title),
        author: metadata(PdfDocumentMetadataTagType::Author),
        pages,
    })
}

fn open_error(error: &PdfiumError) -> PdfError {
    match error {
        PdfiumError::PdfiumLibraryInternalError(
            PdfiumInternalError::PasswordError | PdfiumInternalError::SecurityError,
        ) => PdfError::Encrypted,
        PdfiumError::IoError(_)
        | PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::FileError) => {
            PdfError::Unreadable
        }
        _ => PdfError::Invalid,
    }
}

fn extract_page(page: &PdfPage) -> Option<Page> {
    let height = page.height().value;
    let text = page.text().ok()?;
    let mut lines = LineCollector::new(height);
    for glyph in text.chars().iter() {
        lines.push(&glyph);
    }
    let image_count = page
        .objects()
        .iter()
        .filter(|object| object.object_type() == PdfPageObjectType::Image)
        .count();
    Some(Page {
        width: page.width().value,
        height,
        lines: lines.finish(),
        image_count,
    })
}

/// Groups glyphs, in content order, into lines.
struct LineCollector {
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
    fn new(page_height: f32) -> Self {
        Self {
            page_height,
            lines: Vec::new(),
            current: None,
        }
    }

    fn push(&mut self, glyph: &PdfPageTextChar) {
        let c = match glyph.unicode_char().and_then(normalize_glyph) {
            // The engine also breaks lines where the text rise changes,
            // around a superscript: where a line ends is decided by the
            // position of the next glyph instead.
            None | Some(Glyph::LineBreak) => return,
            Some(Glyph::Space) => {
                if let Some(line) = &mut self.current {
                    line.glyphs.push(DraftGlyph::Space);
                }
                return;
            }
            Some(Glyph::Visible(c)) => c,
        };
        let rotated = glyph
            .angle_degrees()
            .is_ok_and(|angle| angle.abs() > MAX_TEXT_ANGLE_DEGREES);
        let Ok(bounds) = glyph.loose_bounds() else {
            return;
        };
        if rotated {
            return;
        }
        self.push_visible(c, &bounds, glyph.scaled_font_size().value, is_bold(glyph));
    }

    fn push_visible(&mut self, c: char, bounds: &PdfRect, size: f32, bold: bool) {
        let baseline = bounds.bottom().value;
        let left = bounds.left().value;
        match self
            .current
            .as_ref()
            .map(|line| line.place(left, baseline, size))
        {
            Some(Placement::Elsewhere) => self.end_line(),
            Some(Placement::AfterSpace) => {
                if let Some(line) = &mut self.current {
                    line.glyphs.push(DraftGlyph::Space);
                }
            }
            Some(Placement::Adjacent) | None => {}
        }
        let top = self.page_height - bounds.top().value;
        let bottom = self.page_height - baseline;
        let line = self.current.get_or_insert_with(|| LineDraft {
            glyphs: Vec::new(),
            baseline,
            size,
            left: bounds.left().value,
            right: bounds.right().value,
            top,
            bottom,
            all_bold: true,
        });
        line.glyphs.push(DraftGlyph::Visible { c, size, baseline });
        line.size = line.size.max(size);
        line.left = line.left.min(bounds.left().value);
        line.right = line.right.max(bounds.right().value);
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

    fn finish(mut self) -> Vec<TextLine> {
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

fn is_bold(glyph: &PdfPageTextChar) -> bool {
    let heavy = match glyph.font_weight() {
        Some(PdfFontWeight::Custom(weight)) => weight >= BOLD_WEIGHT,
        Some(
            PdfFontWeight::Weight600
            | PdfFontWeight::Weight700Bold
            | PdfFontWeight::Weight800
            | PdfFontWeight::Weight900,
        ) => true,
        _ => false,
    };
    heavy || {
        let name = glyph.font_name().to_lowercase();
        BOLD_NAME_MARKERS.iter().any(|marker| name.contains(marker))
    }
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

    #[test]
    fn the_engine_hyphen_marker_becomes_a_hyphen() {
        assert_eq!(normalize_glyph(ENGINE_HYPHEN), Some(Glyph::Visible('-')));
    }

    #[test]
    fn control_characters_are_dropped_and_breaks_end_lines() {
        assert_eq!(normalize_glyph('\u{1}'), None);
        assert_eq!(normalize_glyph('\n'), Some(Glyph::LineBreak));
        assert_eq!(normalize_glyph('\t'), Some(Glyph::Space));
        assert_eq!(normalize_glyph('a'), Some(Glyph::Visible('a')));
    }
}
