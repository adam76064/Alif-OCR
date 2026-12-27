//! What a person should look at on a page, apart from the doubtful words.

use crate::blocks::blocks;
use crate::quran::{find_verses, Verse};
use crate::spelling::{is_letter, is_mark};
use crate::{link_notes, paragraphs, Line, Page, Role};
use serde::Serialize;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Checks {
    pub verses: Vec<Seen>,
    /// The first line of every poem and of every table.
    pub poems: Vec<i64>,
    pub tables: Vec<i64>,
    /// The first lines of footnotes whose numbers are not found in the text.
    pub notes: Vec<i64>,
    /// The built-in reader could hardly read this page.
    pub hard: bool,
    /// The page seems to be upside down or on its side.
    pub turned: bool,
}

/// A verse of the Quran on a page.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Seen {
    #[serde(flatten)]
    pub verse: Verse,
    /// The first line it stands in.
    pub line: i64,
    /// The app corrected it, and nobody has looked at it since.
    pub corrected: bool,
}

fn seen(lines: &[Line], verse: Verse) -> Option<Seen> {
    let corrected = |l: &Line| !l.reviewed && l.text != l.ocr_text;
    Some(Seen {
        line: lines.get(*verse.lines.first()?)?.id,
        corrected: !verse.wrong && verse.lines.iter().filter_map(|&i| lines.get(i)).any(corrected),
        verse,
    })
}

/// `engine` is the one that read the page.
pub fn look_over(page: &Page, engine: &str) -> Checks {
    let firsts = |role: Role| {
        let all = blocks(&page.lines).into_iter().map(|b| &page.lines[b.start]);
        all.filter(|l| l.role == role).map(|l| l.id).collect()
    };
    let turned = looks_turned(&page.lines);
    Checks {
        verses: find_verses(&page.lines).into_iter().filter_map(|v| seen(&page.lines, v)).collect(),
        poems: firsts(Role::Verse),
        tables: firsts(Role::Table),
        notes: link_notes(paragraphs(page)).untied(),
        hard: !turned && engine == "waraqa-v1" && is_hard(&page.lines),
        turned,
    }
}

fn letters(line: &Line) -> f32 {
    line.ocr_text.chars().count() as f32
}

fn certainty<'a>(lines: impl Iterator<Item = &'a Line>) -> f32 {
    lines.map(|l| l.confidence * letters(l)).sum()
}

/// Upright print is read with a certainty of 0.94 and more, a manuscript with 0.86, and turned pages with less
/// than 0.75 or as tall lines of a letter or two.
fn looks_turned(lines: &[Line]) -> bool {
    if lines.len() < 3 || lines.iter().any(|l| l.reviewed) {
        return false;
    }
    let tall = lines.iter().filter(|l| l.bbox.height() > 1.5 * l.bbox.width()).count();
    tall * 2 > lines.len() || certainty(lines.iter()) < 0.78 * lines.iter().map(letters).sum::<f32>()
}

/// As happens with handwriting. On printed sample pages the reader was sure of its letters by 0.95 or more on
/// average, on handwritten ones by 0.85 or less. Tashkeel is harder to be sure of: a poor but well-read scan full
/// of it gave 0.84, and handwriting taken for such text 0.53.
fn is_hard(lines: &[Line]) -> bool {
    let read: Vec<&Line> = lines.iter().filter(|l| l.ocr_text.chars().any(is_letter)).collect();
    let all: f32 = read.iter().map(|l| letters(l)).sum();
    // Once most of it was checked, there is nothing to offer.
    let checked = read.iter().filter(|l| l.reviewed).count() * 2 > read.len();
    let marks = read.iter().map(|l| l.ocr_text.chars().filter(|&c| is_mark(c)).count()).sum::<usize>() as f32;
    let least = if marks > 0.15 * all { 0.7 } else { 0.9 };
    all > 100.0 && !checked && certainty(read.into_iter()) < least * all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BBox;

    fn page(lines: Vec<Line>) -> Page {
        Page { index: 0, width: 100, height: 100, lines }
    }

    fn line(n: i64, role: Role, confidence: f32, text: &str) -> Line {
        let place = BBox::new(0., 20. * n as f32, 100., 20. * n as f32 + 15.);
        Line { id: n, role, confidence, starts_paragraph: true, ..Line::new(place, text) }
    }

    #[test]
    fn poems_and_lost_notes_are_found() {
        let lines = vec![
            line(1, Role::Body, 0.99, "نص بلا رقم"),
            line(2, Role::Verse, 0.99, "صدر"),
            Line { starts_paragraph: false, ..line(3, Role::Verse, 0.99, "عجز") },
            line(4, Role::Footnote, 0.99, "(٣) حاشية"),
        ];
        let found = look_over(&page(lines), "waraqa-v1");
        assert_eq!((found.poems, found.notes, found.hard, found.turned), (vec![2], vec![4], false, false));
    }

    #[test]
    fn handwriting_is_hard_and_turned_pages_are_told_apart() {
        let text = "كلام مكتوب بخط اليد يصعب على القارئ";
        let read = |confidence, reviewed| {
            let lines = (0..6).map(|n| Line { reviewed, ..line(n, Role::Body, confidence, text) }).collect();
            let found = look_over(&page(lines), "waraqa-v1");
            (found.hard, found.turned)
        };
        assert_eq!(read(0.95, false), (false, false));
        assert_eq!(read(0.85, false), (true, false));
        assert_eq!(read(0.85, true), (false, false));
        assert_eq!(read(0.7, false), (false, true));
    }
}
