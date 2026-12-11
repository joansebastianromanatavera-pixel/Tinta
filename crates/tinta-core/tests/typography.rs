use tinta_core::typography::{
    clean, clean_with, collapse_spaces, fix_ligatures, join_broken_lines, join_broken_lines_with,
    normalize_punctuation, remove_invisible, smart_quotes, Vocabulary,
};

#[test]
fn expands_broken_ligatures() {
    assert_eq!(
        fix_ligatures("ﬁn de la ﬂor, eﬀecto, oﬃcina"),
        "fin de la flor, effecto, officina"
    );
}

#[test]
fn removes_soft_hyphens_and_zero_width_characters() {
    assert_eq!(
        remove_invisible("con\u{00AD}ver\u{200B}sión\u{FEFF}"),
        "conversión"
    );
}

#[test]
fn keeps_zero_width_joiner_used_by_emoji() {
    let family = "👨\u{200D}👩\u{200D}👧";
    assert_eq!(remove_invisible(family), family);
}

#[test]
fn joins_words_split_by_hyphen_at_line_end() {
    assert_eq!(
        join_broken_lines("la conver-\nsión del libro"),
        "la conversión del libro"
    );
}

#[test]
fn keeps_hyphen_when_next_line_starts_with_uppercase() {
    assert_eq!(join_broken_lines("Hispano-\nAmérica"), "Hispano-América");
}

#[test]
fn joins_lines_broken_mid_sentence_with_a_space() {
    assert_eq!(
        join_broken_lines("era una noche\r\noscura y fría"),
        "era una noche oscura y fría"
    );
}

#[test]
fn collapses_repeated_whitespace_and_trims() {
    assert_eq!(collapse_spaces("  hola   \t mundo  "), "hola mundo");
}

#[test]
fn preserves_non_breaking_spaces() {
    assert_eq!(collapse_spaces("10\u{00A0}km"), "10\u{00A0}km");
}

#[test]
fn converts_ellipsis_and_double_hyphen() {
    assert_eq!(
        normalize_punctuation("Pues... no -- dijo"),
        "Pues… no — dijo"
    );
}

#[test]
fn converts_leading_hyphen_into_dialogue_dash() {
    assert_eq!(normalize_punctuation("- ¿Vienes?"), "—¿Vienes?");
    assert_eq!(normalize_punctuation("-Hola"), "—Hola");
}

#[test]
fn leaves_negative_numbers_untouched() {
    assert_eq!(normalize_punctuation("-5 grados"), "-5 grados");
}

#[test]
fn curls_double_quotes() {
    assert_eq!(
        smart_quotes(r#"dijo "hola" y "adiós""#),
        "dijo “hola” y “adiós”"
    );
}

#[test]
fn curls_apostrophes_inside_words() {
    assert_eq!(smart_quotes("it's 'fine'"), "it’s ‘fine’");
}

#[test]
fn clean_applies_every_rule() {
    let raw = "  \"Era el ﬁn...\" -- pensó, mien-\ntras  la\u{00AD} noche\ncaía ";
    assert_eq!(clean(raw), "“Era el fin…” — pensó, mientras la noche caía");
}

#[test]
fn clean_is_idempotent() {
    let once = clean("\"Hola\" -- dijo... con-\nversando");
    assert_eq!(clean(&once), once);
}

// --- Hyphens at line ends, decided by the book's own vocabulary ----------

#[test]
fn keeps_the_hyphen_of_a_compound_the_book_writes_with_a_hyphen() {
    let vocabulary = Vocabulary::from_texts(["the rose-red sky"]);

    assert_eq!(
        join_broken_lines_with("a rose-\nred flower", &vocabulary),
        "a rose-red flower"
    );
}

#[test]
fn joins_a_word_the_book_writes_whole() {
    let vocabulary = Vocabulary::from_texts(["two cigarettes"]);

    assert_eq!(
        join_broken_lines_with("his ciga-\nrettes", &vocabulary),
        "his cigarettes"
    );
}

#[test]
fn the_more_frequent_spelling_wins() {
    let vocabulary = Vocabulary::from_texts(["to-morrow", "tomorrow", "tomorrow"]);

    assert_eq!(
        join_broken_lines_with("see you to-\nmorrow", &vocabulary),
        "see you tomorrow"
    );
}

#[test]
fn an_unknown_word_is_joined() {
    assert_eq!(
        join_broken_lines_with("la conver-\nsión", &Vocabulary::default()),
        "la conversión"
    );
}

#[test]
fn compounds_of_several_words_are_recognised() {
    let vocabulary = Vocabulary::from_texts(["a good-for-nothing boy"]);

    assert_eq!(
        join_broken_lines_with("that good-for-\nnothing", &vocabulary),
        "that good-for-nothing"
    );
}

#[test]
fn fragments_of_broken_words_are_not_vocabulary() {
    // "frame-" and "maker" here are halves of a broken line, not the
    // compound itself: they must not vote for keeping the hyphen.
    let vocabulary = Vocabulary::from_texts(["the frame-\nmaker came"]);

    assert_eq!(
        join_broken_lines_with("a frame-\nmaker", &vocabulary),
        "a framemaker"
    );
}

#[test]
fn vocabulary_sees_through_ligatures_and_soft_hyphens() {
    let vocabulary =
        Vocabulary::from_texts(["self-\u{FB01}nancing", "a self-\u{FB01}nancing fund"]);

    assert_eq!(
        clean_with("self-\nfinancing", &vocabulary),
        "self-financing"
    );
}

// --- Double hyphens -------------------------------------------------------

#[test]
fn a_double_hyphen_between_words_is_a_dash() {
    assert_eq!(normalize_punctuation("palabra--palabra"), "palabra—palabra");
}

#[test]
fn command_line_options_keep_their_hyphens() {
    assert_eq!(
        normalize_punctuation("usa --verbose o --dry-run para ver más"),
        "usa --verbose o --dry-run para ver más"
    );
}

#[test]
fn typewritten_dialogue_gets_its_dashes() {
    assert_eq!(
        normalize_punctuation("--Hola --dijo él--. Vamos."),
        "—Hola —dijo él—. Vamos."
    );
}

#[test]
fn rules_and_tables_made_of_hyphens_are_left_alone() {
    assert_eq!(normalize_punctuation("------"), "------");
    assert_eq!(normalize_punctuation("|---|---|"), "|---|---|");
    assert_eq!(normalize_punctuation("|--|--|"), "|--|--|");
    assert_eq!(normalize_punctuation("a --> b"), "a --> b");
}

#[test]
fn a_triple_hyphen_between_words_is_a_dash() {
    assert_eq!(
        normalize_punctuation("palabra---palabra"),
        "palabra—palabra"
    );
}
