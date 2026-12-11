//! The words a book writes whole, used to tell a hyphenated compound
//! (`rose-red`) from a word split by the line wrapping (`ciga-rettes`).
//!
//! Only words inside a line count: the halves of a word broken at a line
//! end are fragments, not spellings, and never vote.

use super::{ends_with_word_hyphen, fix_ligatures, remove_invisible};
use std::collections::HashMap;

/// Hyphen between the halves of a compound word.
const HYPHEN: char = '-';
/// Apostrophes that belong to a word (`don't`, `maker’s`).
const APOSTROPHES: [char; 2] = ['\'', '’'];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Vocabulary {
    /// Lowercase spelling → times it appears inside a line.
    counts: HashMap<String, usize>,
}

impl Vocabulary {
    /// Collects the vocabulary of every text, normalised as the cleanup
    /// will normalise it, so ligatures and soft hyphens do not hide words.
    pub fn from_texts<'a>(texts: impl IntoIterator<Item = &'a str>) -> Self {
        let mut vocabulary = Self::default();
        for text in texts {
            vocabulary.add(&fix_ligatures(&remove_invisible(text)));
        }
        vocabulary
    }

    /// Whether the hyphen between `before` and `after`, broken across two
    /// lines, belongs to the word: the book writes it hyphenated more often
    /// than joined.
    pub fn keeps_hyphen(&self, before: &str, after: &str) -> bool {
        let hyphenated = self.count(&format!("{before}{HYPHEN}{after}"));
        let joined = self.count(&format!("{before}{after}"));
        hyphenated > joined
    }

    fn count(&self, word: &str) -> usize {
        self.counts
            .get(&word.to_lowercase())
            .copied()
            .unwrap_or_default()
    }

    fn add(&mut self, text: &str) {
        let mut previous_broken = false;
        for line in text.lines() {
            let line = line.trim();
            let broken = ends_with_word_hyphen(line);
            let words: Vec<&str> = words(line).collect();
            let skip_first = usize::from(previous_broken);
            let keep = words.len().saturating_sub(usize::from(broken));
            for word in words.iter().take(keep).skip(skip_first) {
                *self.counts.entry(word.to_lowercase()).or_default() += 1;
            }
            previous_broken = broken;
        }
    }
}

/// Words of a line, with their inner hyphens and apostrophes.
fn words(line: &str) -> impl Iterator<Item = &str> {
    line.split(|c: char| !is_word_char(c))
        .map(|word| word.trim_matches(|c: char| c == HYPHEN || APOSTROPHES.contains(&c)))
        .filter(|word| !word.is_empty())
}

pub(super) fn is_word_char(c: char) -> bool {
    c.is_alphabetic() || c == HYPHEN || APOSTROPHES.contains(&c)
}

/// The word that ends `text` just before its final hyphen, with the inner
/// hyphens of a compound (`good-for` in `good-for-`).
pub(super) fn word_before_hyphen(text: &str) -> &str {
    let body = text.strip_suffix(HYPHEN).unwrap_or(text);
    let start = body
        .char_indices()
        .rev()
        .find(|&(_, c)| !is_word_char(c))
        .map_or(0, |(index, c)| index + c.len_utf8());
    body[start..].trim_start_matches(HYPHEN)
}

/// The word that opens `line`.
pub(super) fn first_word(line: &str) -> &str {
    let end = line
        .char_indices()
        .find(|&(_, c)| !is_word_char(c))
        .map_or(line.len(), |(index, _)| index);
    &line[..end]
}
