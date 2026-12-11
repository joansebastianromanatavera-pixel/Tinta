//! Positioned text as it sits on the pages of a PDF.
//!
//! This is the boundary between the PDF engine and the reconstruction logic:
//! the adapter fills it, everything else only reads it. Coordinates are in
//! PDF points and grow downwards from the top-left corner of the page.

/// Stands in the text of a line for a superscript note call; the call's
/// label is in [`TextLine::note_calls`], in the same order.
pub const NOTE_CALL: char = '\u{FFFC}';

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Document {
    /// Title from the PDF metadata, if any.
    pub title: Option<String>,
    /// Author from the PDF metadata, if any.
    pub author: Option<String>,
    pub pages: Vec<Page>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Page {
    pub width: f32,
    pub height: f32,
    pub lines: Vec<TextLine>,
    /// Number of raster images drawn on the page.
    pub image_count: usize,
}

/// One visual line of text: glyphs that share a baseline.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TextLine {
    pub text: String,
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
    /// Dominant font size of the line, in points.
    pub font_size: f32,
    /// Every glyph of the line is set in a bold face.
    pub bold: bool,
    /// Labels of the superscript note calls marked by [`NOTE_CALL`].
    pub note_calls: Vec<String>,
}

/// Pieces whose boxes overlap vertically by at least this share of the
/// shorter one share a row. Glyph boxes differ (digits have no
/// descenders), so baselines alone do not tell.
const SAME_ROW_OVERLAP: f32 = 0.5;

/// Joins the pieces of each row of `lines`, sorted top to bottom.
pub(crate) fn join_rows(lines: Vec<TextLine>) -> Vec<TextLine> {
    let mut joined: Vec<TextLine> = Vec::with_capacity(lines.len());
    let mut row: Vec<TextLine> = Vec::new();
    for line in lines {
        if row.first().is_some_and(|first| !first.same_row(&line)) {
            joined.push(join(std::mem::take(&mut row)));
        }
        row.push(line);
    }
    if !row.is_empty() {
        joined.push(join(row));
    }
    joined
}

/// The pieces of a row, left to right, as one line.
fn join(mut pieces: Vec<TextLine>) -> TextLine {
    pieces.sort_by(|a, b| a.left.total_cmp(&b.left));
    let mut pieces = pieces.into_iter();
    let mut line = pieces.next().unwrap_or_default();
    for piece in pieces {
        line.text.push(' ');
        line.text.push_str(&piece.text);
        line.left = line.left.min(piece.left);
        line.right = line.right.max(piece.right);
        line.top = line.top.min(piece.top);
        line.bottom = line.bottom.max(piece.bottom);
        line.bold &= piece.bold;
        line.note_calls.extend(piece.note_calls);
    }
    line
}

impl TextLine {
    /// Same size and mostly the same height on the page: two pieces of
    /// one row.
    fn same_row(&self, other: &TextLine) -> bool {
        let overlap = self.bottom.min(other.bottom) - self.top.max(other.top);
        let shorter = (self.bottom - self.top).min(other.bottom - other.top);
        crate::metrics::size_key(self.font_size) == crate::metrics::size_key(other.font_size)
            && overlap >= shorter * SAME_ROW_OVERLAP
    }

    pub fn char_count(&self) -> usize {
        self.text.chars().filter(|c| !c.is_whitespace()).count()
    }

    /// Vertical whitespace between this line and one below it.
    pub fn gap_to(&self, below: &TextLine) -> f32 {
        below.top - self.bottom
    }

    pub fn overlaps_vertically(&self, other: &TextLine) -> bool {
        self.top < other.bottom && other.top < self.bottom
    }
}

impl Page {
    /// Sorts lines into reading order: top to bottom, then left to right.
    pub(crate) fn sort_lines(&mut self) {
        self.lines
            .sort_by(|a, b| a.top.total_cmp(&b.top).then(a.left.total_cmp(&b.left)));
    }

    /// Joins the pieces of each row, left to right, into one line. The
    /// engine splits a row where wide whitespace separates its text (a
    /// running header with the page number far from the title); the
    /// rebuild reads rows. Expects sorted lines.
    pub(crate) fn join_rows(&mut self) {
        self.lines = join_rows(std::mem::take(&mut self.lines));
    }

    pub fn char_count(&self) -> usize {
        self.lines.iter().map(TextLine::char_count).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(text: &str, left: f32, top: f32, size: f32) -> TextLine {
        TextLine {
            text: text.into(),
            left,
            right: left + 50.0,
            top,
            bottom: top + size,
            font_size: size,
            ..TextLine::default()
        }
    }

    fn page(lines: Vec<TextLine>) -> Page {
        let mut page = Page {
            lines,
            ..Page::default()
        };
        page.sort_lines();
        page.join_rows();
        page
    }

    fn texts(page: &Page) -> Vec<&str> {
        page.lines.iter().map(|line| line.text.as_str()).collect()
    }

    #[test]
    fn pieces_of_one_row_join_left_to_right() {
        let page = page(vec![
            piece("The Picture of Dorian Gray", 200.0, 30.4, 8.0),
            piece("10", 40.0, 30.0, 8.0),
        ]);

        assert_eq!(texts(&page), ["10 The Picture of Dorian Gray"]);
        assert!((page.lines[0].left - 40.0).abs() < f32::EPSILON);
        assert!((page.lines[0].right - 250.0).abs() < f32::EPSILON);
    }

    #[test]
    fn a_page_number_without_descenders_still_shares_the_row() {
        // Page 22 of a real PDF: the digits' box sits higher than the
        // title's, which has descenders.
        let number = TextLine {
            bottom: 417.3,
            ..piece("22", 41.5, 414.2, 7.0)
        };
        let title = TextLine {
            bottom: 419.8,
            ..piece("The Picture of Dorian Gray", 189.3, 410.9, 7.0)
        };

        let page = page(vec![title, number]);

        assert_eq!(texts(&page), ["22 The Picture of Dorian Gray"]);
    }

    #[test]
    fn lines_on_different_baselines_stay_apart() {
        let page = page(vec![
            piece("uno", 40.0, 30.0, 11.0),
            piece("dos", 40.0, 44.0, 11.0),
        ]);

        assert_eq!(texts(&page), ["uno", "dos"]);
    }

    #[test]
    fn a_drop_cap_beside_its_line_is_not_joined() {
        let page = page(vec![
            piece("E", 40.0, 30.0, 30.0),
            piece("ra una vez", 70.0, 30.0, 11.0),
        ]);

        assert_eq!(texts(&page), ["E", "ra una vez"]);
    }

    #[test]
    fn note_calls_follow_their_pieces() {
        let mut first = piece("a\u{FFFC}", 40.0, 30.0, 11.0);
        first.note_calls = vec!["1".into()];
        let mut second = piece("b\u{FFFC}", 200.0, 30.0, 11.0);
        second.note_calls = vec!["2".into()];

        let page = page(vec![second, first]);

        assert_eq!(page.lines[0].note_calls, ["1", "2"]);
    }
}
