use std::cell::RefCell;
use tinta_core::phases::{DropEmptyChapters, MarkOpeningParagraphs, TypographyCleanup};
use tinta_core::{
    Block, Book, Chapter, Metadata, Note, Part, Phase, PhaseError, Pipeline, Progress,
};

fn chapter(title: &str, blocks: Vec<Block>) -> Chapter {
    Chapter {
        title: title.into(),
        blocks,
        ..Chapter::default()
    }
}

fn book(chapters: Vec<Chapter>) -> Book {
    Book {
        metadata: Metadata {
            title: "Prueba".into(),
            ..Metadata::default()
        },
        parts: vec![Part {
            title: None,
            chapters,
        }],
    }
}

#[test]
fn runs_phases_in_order_and_reports_progress() {
    let reported = RefCell::new(Vec::new());
    let pipeline = Pipeline::new()
        .with(TypographyCleanup)
        .with(MarkOpeningParagraphs);

    let result = pipeline
        .run(
            book(vec![chapter("Uno", vec![Block::paragraph("ﬁn")])]),
            &|p: Progress| {
                reported.borrow_mut().push((p.phase, p.index, p.total));
            },
        )
        .unwrap();

    assert_eq!(
        reported.into_inner(),
        vec![
            ("Limpieza tipográfica", 0, 2),
            ("Inicio de capítulos", 1, 2)
        ]
    );
    assert_eq!(
        result.parts[0].chapters[0].blocks[0],
        Block::Paragraph {
            text: "fin".into(),
            opening: true
        }
    );
}

#[test]
fn progress_fraction_is_relative_to_total() {
    let progress = Progress {
        phase: "x",
        index: 1,
        total: 4,
    };
    assert!((progress.fraction() - 0.25).abs() < f32::EPSILON);
}

struct Failing;

impl Phase for Failing {
    fn name(&self) -> &'static str {
        "Falla"
    }
    fn apply(&self, _: Book) -> Result<Book, PhaseError> {
        Err(PhaseError("boom".into()))
    }
}

#[test]
fn stops_at_first_failing_phase_and_names_it() {
    let pipeline = Pipeline::new().with(Failing).with(TypographyCleanup);
    let error = pipeline
        .run(Book::default(), &|_: Progress| {})
        .unwrap_err();
    assert_eq!(error.phase, "Falla");
}

#[test]
fn marks_only_first_paragraph_of_each_chapter_as_opening() {
    let input = book(vec![chapter(
        "Uno",
        vec![
            Block::Heading {
                level: 2,
                text: "Uno".into(),
            },
            Block::paragraph("primero"),
            Block::paragraph("segundo"),
        ],
    )]);

    let output = MarkOpeningParagraphs.apply(input).unwrap();
    let openings: Vec<bool> = output.parts[0].chapters[0]
        .blocks
        .iter()
        .filter_map(|b| match b {
            Block::Paragraph { opening, .. } => Some(*opening),
            _ => None,
        })
        .collect();

    assert_eq!(openings, vec![true, false]);
}

#[test]
fn cleans_chapter_titles_and_all_text_blocks() {
    let input = book(vec![chapter(
        "  El  ﬁnal ",
        vec![
            Block::Quote {
                text: "\"cita\"".into(),
            },
            Block::Image {
                source: "a.png".into(),
                alt: "ﬁg".into(),
            },
        ],
    )]);

    let output = TypographyCleanup.apply(input).unwrap();
    let ch = &output.parts[0].chapters[0];

    assert_eq!(ch.title, "El final");
    assert_eq!(
        ch.blocks[0],
        Block::Quote {
            text: "“cita”".into()
        }
    );
    assert_eq!(
        ch.blocks[1],
        Block::Image {
            source: "a.png".into(),
            alt: "ﬁg".into()
        }
    );
}

#[test]
fn drops_empty_chapters_and_parts() {
    let input = Book {
        metadata: Metadata::default(),
        parts: vec![
            Part {
                title: Some("I".into()),
                chapters: vec![chapter("vacío", vec![])],
            },
            Part {
                title: Some("II".into()),
                chapters: vec![chapter("ok", vec![Block::paragraph("x")])],
            },
        ],
    };

    let output = DropEmptyChapters.apply(input).unwrap();

    assert_eq!(output.parts.len(), 1);
    assert_eq!(output.chapter_count(), 1);
}

#[test]
fn fails_when_book_has_no_content() {
    assert!(DropEmptyChapters
        .apply(book(vec![chapter("vacío", vec![])]))
        .is_err());
}

#[test]
fn standard_pipeline_cleans_before_marking_and_validates_last() {
    let names = tinta_core::phases::standard_pipeline().phase_names();

    assert_eq!(
        names,
        [
            "Capítulos vacíos",
            "Limpieza tipográfica",
            "Inicio de capítulos",
            "Idioma",
            "Validación"
        ]
    );
}

#[test]
fn standard_pipeline_turns_raw_pdf_text_into_a_finished_book() {
    let raw = book(vec![
        chapter("Vacío", vec![]),
        chapter(
            "Uno",
            vec![Block::paragraph(
                "En un lugar de la Man-\ncha, de cuyo nombre no quiero acor-\ndarme, no ha mucho tiempo que vivía un hidalgo.",
            )],
        ),
    ]);

    let book = tinta_core::phases::standard_pipeline()
        .run(raw, &|_| {})
        .unwrap();

    assert_eq!(book.chapter_count(), 1);
    assert_eq!(
        book.parts[0].chapters[0].blocks,
        [Block::Paragraph {
            text: "En un lugar de la Mancha, de cuyo nombre no quiero acordarme, no ha mucho tiempo que vivía un hidalgo.".into(),
            opening: true,
        }]
    );
    assert_eq!(book.metadata.language.as_deref(), Some("es"));
}

#[test]
fn front_matter_gets_no_opening_paragraph() {
    let mut dedication = chapter("Prueba", vec![Block::paragraph("Para mi madre.")]);
    dedication.front_matter = true;
    let book = book(vec![
        dedication,
        chapter("Uno", vec![Block::paragraph("Era una mañana.")]),
    ]);

    let book = MarkOpeningParagraphs.apply(book).unwrap();

    let openings: Vec<bool> = book
        .chapters()
        .map(|chapter| matches!(chapter.blocks[0], Block::Paragraph { opening: true, .. }))
        .collect();
    assert_eq!(openings, [false, true]);
}

#[test]
fn cleanup_keeps_hyphens_the_book_itself_uses() {
    let book = book(vec![chapter(
        "Uno",
        vec![
            Block::paragraph("The rose-red sky."),
            Block::paragraph("A rose-\nred flower and a ciga-\nrette."),
        ],
    )]);

    let book = TypographyCleanup.apply(book).unwrap();

    assert_eq!(
        book.parts[0].chapters[0].blocks[1],
        Block::paragraph("A rose-red flower and a cigarette.")
    );
}

#[test]
fn cleanup_also_cleans_part_titles() {
    let mut book = book(vec![chapter("Uno", vec![Block::paragraph("Texto.")])]);
    book.parts[0].title = Some("La \u{FB01}esta  de \"todos\"".into());

    let book = TypographyCleanup.apply(book).unwrap();

    assert_eq!(book.parts[0].title.as_deref(), Some("La fiesta de “todos”"));
}

#[test]
fn note_calls_round_trip_through_their_marker() {
    for index in [0, 1, 41, 9_999] {
        let call = tinta_core::note_call(index).unwrap();
        assert_eq!(tinta_core::note_index(call), Some(index));
    }
    assert_eq!(tinta_core::note_index('a'), None);
}

#[test]
fn cleanup_cleans_notes_and_leaves_their_calls_in_place() {
    let call = tinta_core::note_call(0).unwrap();
    let mut chapter = chapter(
        "Uno",
        vec![Block::paragraph(format!("Dijo \"no\"{call} y se fue."))],
    );
    chapter.notes.push(Note {
        label: "1".into(),
        text: "Una nota con ﬁn y \"comillas\".".into(),
    });

    let book = TypographyCleanup.apply(book(vec![chapter])).unwrap();

    let chapter = &book.parts[0].chapters[0];
    assert_eq!(
        chapter.blocks[0],
        Block::paragraph(format!("Dijo “no”{call} y se fue."))
    );
    assert_eq!(chapter.notes[0].text, "Una nota con fin y “comillas”.");
}
