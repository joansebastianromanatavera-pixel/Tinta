//! Round trip through the real pdfium engine: laid-out pages are written as
//! PDF files, read back with pdfium and rebuilt into books.
//!
//! Needs the pdfium library: run `scripts/fetch-pdfium.sh` once.

mod support;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use support::columns::{two_columns, LEFT, RIGHT};
use support::{document, page, pdf};
use tinta_core::{note_call, Block, Note};
use tinta_pdf::layout::{Document, TextLine};
use tinta_pdf::{read, PdfError, PdfiumLibrary};

const CHAPTER_SIZE: f32 = 18.0;
const BODY: &str = "Había una vez, en un lugar no muy lejano, una casa junto al";

fn library() -> PdfiumLibrary {
    let vendor = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/pdfium");
    PdfiumLibrary::load(&[vendor]).expect("pdfium no está instalado: corre scripts/fetch-pdfium.sh")
}

fn write_pdf(name: &str, document: &Document) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}.pdf"));
    std::fs::write(&path, pdf::write(document)).expect("write test PDF");
    path
}

fn ignore_progress(_: usize, _: usize) {}

fn novel() -> Document {
    let mut doc = document(vec![
        page()
            .heading("La partida", CHAPTER_SIZE)
            .indented(BODY)
            .body("mar donde vivía una familia de pescadores que")
            .footer("1")
            .build(),
        page()
            .header("LA PARTIDA")
            .body("salía cada mañana antes del alba y volvía")
            .indented(BODY)
            .last("río.")
            .footer("2")
            .build(),
        page()
            .heading("El regreso", CHAPTER_SIZE)
            .indented(BODY)
            .last("puerto.")
            .footer("3")
            .build(),
    ]);
    doc.title = Some("Mar de fondo".into());
    doc.author = Some("Ana Pérez".into());
    doc
}

#[test]
fn a_real_pdf_keeps_metadata_chapters_and_joined_paragraphs() {
    let path = write_pdf("novel-structure", &novel());

    let read = read(&library(), &path, &ignore_progress).expect("readable PDF");
    assert_eq!(read.pages_with_images, 0);
    let book = read.book;

    assert_eq!(book.metadata.title, "Mar de fondo");
    assert_eq!(book.metadata.authors, ["Ana Pérez"]);
    let titles: Vec<_> = book.chapters().map(|c| c.title.as_str()).collect();
    assert_eq!(titles, ["La partida", "El regreso"]);
    let first = &book.parts[0].chapters[0].blocks;
    assert_eq!(first.len(), 2, "the paragraph crossing the page is one");
}

#[test]
fn progress_is_reported_for_every_page() {
    let path = write_pdf("progress", &novel());
    let seen = RefCell::new(Vec::new());

    read(&library(), &path, &|done, total| {
        seen.borrow_mut().push((done, total));
    })
    .expect("readable PDF");

    assert_eq!(seen.into_inner(), [(1, 3), (2, 3), (3, 3)]);
}

#[test]
fn a_pdf_without_text_is_reported_as_empty() {
    let path = write_pdf("blank", &document(vec![page().build()]));

    let error = read(&library(), &path, &ignore_progress).unwrap_err();

    assert!(matches!(error, PdfError::Empty), "{error:?}");
}

#[test]
fn a_file_that_is_not_a_pdf_is_invalid() {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join("not-a.pdf");
    std::fs::write(&path, b"esto no es un PDF").unwrap();

    let error = read(&library(), &path, &ignore_progress).unwrap_err();

    assert!(matches!(error, PdfError::Invalid), "{error:?}");
}

#[test]
fn a_missing_file_is_unreadable() {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join("no-existe.pdf");

    let error = read(&library(), &path, &ignore_progress).unwrap_err();

    assert!(matches!(error, PdfError::Unreadable), "{error:?}");
}

#[test]
fn footnotes_and_their_calls_survive_the_real_engine() {
    let doc = document(vec![page()
        .heading("La partida", CHAPTER_SIZE)
        .indented(BODY)
        .last("y se fue[^1] lejos.")
        .gap()
        .footnote("[^1]", "Una nota al pie.")
        .build()]);
    let path = write_pdf("footnotes", &doc);

    let book = read(&library(), &path, &ignore_progress).unwrap().book;

    let chapter = &book.parts[0].chapters[0];
    assert_eq!(
        chapter.notes,
        [Note {
            label: "1".into(),
            text: "Una nota al pie.".into(),
        }]
    );
    let call = note_call(0).unwrap();
    let Block::Paragraph { text, .. } = &chapter.blocks[0] else {
        panic!("a paragraph");
    };
    assert!(
        text.ends_with(&format!("y se fue{call} lejos.")),
        "{text:?}"
    );
}

#[test]
fn lines_side_by_side_across_a_gutter_stay_apart() {
    let row = |text: &str, left: f32| TextLine {
        text: text.into(),
        left,
        right: left + 150.0,
        top: 100.0,
        bottom: 111.0,
        font_size: 11.0,
        ..TextLine::default()
    };
    let mut doc = document(vec![page().build()]);
    doc.pages[0].lines = vec![
        row("Columna izquierda", 54.0),
        row("Columna derecha", 240.0),
    ];
    let path = write_pdf("gutter", &doc);

    let read = tinta_pdf::pdfium::extract(&library(), &path, &ignore_progress).unwrap();

    let texts: Vec<&str> = read.pages[0]
        .lines
        .iter()
        .map(|l| l.text.as_str())
        .collect();
    assert_eq!(texts, ["Columna izquierda", "Columna derecha"]);
}

#[test]
fn a_two_column_page_is_read_column_by_column() {
    let doc = document(vec![two_columns(&LEFT, &RIGHT, Vec::new())]);
    let path = write_pdf("two-columns", &doc);

    let book = read(&library(), &path, &ignore_progress).unwrap().book;

    let texts: Vec<String> = book.parts[0].chapters[0]
        .blocks
        .iter()
        .filter_map(|block| block.text().map(|text| text.replace('\n', " ")))
        .collect();
    assert_eq!(
        texts,
        [
            "Era una vez una casa junto al mar donde vivía una familia de pescadores muy humildes.",
            "Cada mañana salían antes del alba y volvían cuando el sol ya se escondía tras el faro.",
            "Un día llegó una carta que nadie esperaba y que lo cambió todo para siempre en aquella casa junto al mar.",
        ]
    );
}
