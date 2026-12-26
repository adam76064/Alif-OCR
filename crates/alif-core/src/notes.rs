//! Finds where in the text each footnote of a page belongs.

use crate::{Paragraph, Role};
use std::ops::Range;

/// A page with its footnotes tied to their places in the text.
#[derive(Debug, Clone, PartialEq)]
pub struct PageText {
    /// Everything but the tied notes. A footnote whose place is not certain stays here.
    pub paragraphs: Vec<Paragraph>,
    /// In the order of their places.
    pub notes: Vec<Note>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    /// The number as the book prints it in the text, such as `(١)`.
    pub mark: String,
    /// The text without its number. The first paragraph is the note itself, others continue it.
    pub text: Vec<Paragraph>,
    /// The paragraph the mark is in, and the bytes it takes up there.
    pub paragraph: usize,
    pub place: Range<usize>,
}

/// How a number stands in the text. The ways are listed from the clearest one.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Style {
    Bracketed,
    /// Right after a word, as small raised numbers are read.
    Attached,
    /// On its own after a verse.
    Alone,
}

struct Found {
    key: String,
    style: Style,
    paragraph: usize,
    place: Range<usize>,
}

/// Ties the footnotes to the text. A wrong link is worse than none, so a note is only tied when
/// one place fits it.
pub fn link_notes(paragraphs: Vec<Paragraph>) -> PageText {
    let (notes, mut rest) = collect_notes(paragraphs);
    let marks: Vec<Found> =
        rest.iter().enumerate().filter(|(_, p)| p.role != Role::Footnote).flat_map(|(i, p)| marks(i, p)).collect();
    let mut tied: Vec<Note> = Vec::new();
    let mut after = (0, 0);
    for (n, note) in notes.iter().enumerate() {
        let twice = notes.iter().enumerate().any(|(k, o)| k != n && o.key == note.key);
        let place = (!twice).then(|| place_of(note, &marks, after)).flatten();
        let Some(found) = place else {
            rest.extend(note.whole.iter().cloned());
            continue;
        };
        after = (found.paragraph, found.place.end);
        let mut text = note.whole.clone();
        text[0].text.drain(..note.skip);
        tied.push(Note {
            mark: rest[found.paragraph].text[found.place.clone()].to_owned(),
            text,
            paragraph: found.paragraph,
            place: found.place.clone(),
        });
    }
    tied.sort_by_key(|n| (n.paragraph, n.place.start));
    PageText { paragraphs: rest, notes: tied }
}

impl PageText {
    /// The first lines of numbered notes that have no place in the text.
    pub fn untied(&self) -> Vec<i64> {
        let untied = |p: &&Paragraph| p.role == Role::Footnote && starts_with_number(&p.text);
        self.paragraphs.iter().filter(untied).map(|p| p.first_line).collect()
    }
}

struct Numbered {
    key: String,
    bracketed: bool,
    /// Bytes the number takes up at the start.
    skip: usize,
    whole: Vec<Paragraph>,
}

/// Takes the numbered notes out. Text before the first number goes on from the page before.
fn collect_notes(paragraphs: Vec<Paragraph>) -> (Vec<Numbered>, Vec<Paragraph>) {
    let (mut notes, mut rest): (Vec<Numbered>, Vec<Paragraph>) = Default::default();
    for p in paragraphs {
        if p.role != Role::Footnote {
            rest.push(p);
        } else if let Some((key, bracketed, skip)) = number_at_start(&p.text).filter(|n| n.2 < p.text.len()) {
            notes.push(Numbered { key, bracketed, skip, whole: vec![p] });
        } else if let Some(last) = notes.last_mut() {
            last.whole.push(p);
        } else {
            rest.push(p);
        }
    }
    (notes, rest)
}

fn place_of<'a>(note: &Numbered, marks: &'a [Found], after: (usize, usize)) -> Option<&'a Found> {
    let order = if note.bracketed {
        [Style::Bracketed, Style::Attached, Style::Alone]
    } else {
        [Style::Attached, Style::Bracketed, Style::Alone]
    };
    let fits = |style| marks.iter().filter(|m| m.key == note.key && m.style == style).collect::<Vec<_>>();
    let mut all = order.into_iter().map(fits).find(|f| !f.is_empty())?;
    if all.len() > 1 {
        all.retain(|m| (m.paragraph, m.place.start) >= after);
    }
    match all[..] {
        [one] => Some(one),
        _ => None,
    }
}

/// Whether a footnote starts with its number, such as `(1) ...` or `١ - ...`.
pub fn starts_with_number(text: &str) -> bool {
    number_at_start(text).is_some()
}

/// The number a footnote starts with, whether it is in brackets, and where its text begins.
fn number_at_start(text: &str) -> Option<(String, bool, usize)> {
    let inner = text.trim_start_matches(|c| is_open(c) || c == ' ');
    let bracketed = text.len() - inner.len() > 0 && !text.starts_with(' ');
    let len = sign_length(inner)?;
    let after = &inner[len..];
    let next = after.chars().next()?;
    if !(next == ' ' || is_close(next) || "-–—ـ.:".contains(next)) {
        return None;
    }
    let body = after.trim_start_matches(|c| is_close(c) || " -–—ـ.:".contains(c));
    // A number with a decimal point or a date is not a note.
    if next != ' ' && !is_close(next) && body.starts_with(|c: char| c.is_numeric()) {
        return None;
    }
    Some((key(&inner[..len]), bracketed || is_close(next), text.len() - body.len()))
}

/// Every place in a paragraph that could be the mark of a note.
fn marks(paragraph: usize, p: &Paragraph) -> Vec<Found> {
    let text = &p.text;
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        let run = text[at..].chars().take_while(|&d| same_kind(c, d)).map(char::len_utf8).sum::<usize>();
        let from = at;
        at += if is_sign(c) { run } else { c.len_utf8() };
        if !is_sign(c) || sign_length(&text[from..at]) != Some(at - from) {
            continue;
        }
        let before = text[..from].chars().next_back();
        let next = text[at..].chars().next();
        let found = match (before, next) {
            (Some(b), Some(n)) if (is_open(b) || is_close(b)) && (is_open(n) || is_close(n)) && b != n => {
                Some((Style::Bracketed, from - b.len_utf8()..at + n.len_utf8()))
            }
            (Some(b), n)
                if (b.is_alphabetic() || is_tashkeel(b) || "»\".،؛!؟?)﴾".contains(b)) && ends(n, &text[at..]) =>
            {
                Some((Style::Attached, from..at))
            }
            (Some(' '), n) if p.role == Role::Verse && c != '*' && n.is_none_or(|n| n == '\t') => {
                Some((Style::Alone, from..at))
            }
            _ => None,
        };
        // A number that opens a paragraph belongs to a list.
        if let Some((style, place)) = found.filter(|(_, place)| !text[..place.start].trim().is_empty()) {
            out.push(Found { key: key(&text[from..at]), style, paragraph, place });
        }
    }
    out
}

/// Whether a number stops here, and is not the start of a date, a fraction or a word.
fn ends(next: Option<char>, after: &str) -> bool {
    match next {
        None => true,
        Some(n) if n.is_alphanumeric() => false,
        Some('/' | '-' | ':' | '.' | ',' | '٫') => !after.chars().nth(1).is_some_and(char::is_numeric),
        Some(_) => true,
    }
}

/// The length of a number of up to three digits, or of up to three stars.
fn sign_length(text: &str) -> Option<usize> {
    let first = text.chars().next().filter(|c| is_sign(*c))?;
    let run: Vec<char> = text.chars().take_while(|&c| same_kind(first, c)).collect();
    (run.len() <= 3).then(|| run.iter().map(|c| c.len_utf8()).sum())
}

fn is_sign(c: char) -> bool {
    c == '*' || digit(c).is_some()
}

fn same_kind(a: char, b: char) -> bool {
    a == b || digit(a).is_some() && digit(b).is_some()
}

fn digit(c: char) -> Option<u32> {
    match c {
        '0'..='9' => Some(c as u32 - '0' as u32),
        '٠'..='٩' => Some(c as u32 - '٠' as u32),
        '۰'..='۹' => Some(c as u32 - '۰' as u32),
        '¹' => Some(1),
        '²' => Some(2),
        '³' => Some(3),
        '⁰' | '⁴'..='⁹' => Some(c as u32 - '⁰' as u32),
        _ => None,
    }
}

/// The same for every way of writing a number.
fn key(sign: &str) -> String {
    sign.chars().map(|c| digit(c).and_then(|d| char::from_digit(d, 10)).unwrap_or(c)).collect()
}

fn is_open(c: char) -> bool {
    matches!(c, '(' | '[')
}

fn is_close(c: char) -> bool {
    matches!(c, ')' | ']')
}

fn is_tashkeel(c: char) -> bool {
    matches!(c, '\u{64B}'..='\u{65F}' | '\u{670}')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paragraphs::{paragraphs, tests::page};

    fn link(lines: &[(Role, &str)]) -> PageText {
        let lines: Vec<_> = lines.iter().map(|&(role, text)| (role, true, text)).collect();
        link_notes(paragraphs(&page(&lines)))
    }

    fn summary(t: &PageText) -> Vec<(&str, &str, usize)> {
        t.notes.iter().map(|n| (n.mark.as_str(), n.text[0].text.as_str(), n.paragraph)).collect()
    }

    #[test]
    fn numbers_in_brackets_and_after_words() {
        let t = link(&[
            (Role::Body, "أو تحمله بدين(١) . وقال (2) غيره"),
            (Role::Body, "وَتَلاهُ للوجه فِعلَ العَرَبْ٣"),
            (Role::Footnote, "(١) خميس خضر"),
            (Role::Footnote, "(٢) انظر"),
            (Role::Footnote, "٣ تلاه : صرعاه"),
        ]);
        assert_eq!(summary(&t), [("(١)", "خميس خضر", 0), ("(2)", "انظر", 0), ("٣", "تلاه : صرعاه", 1)]);
        assert_eq!(t.paragraphs.len(), 2);
    }

    #[test]
    fn a_note_can_have_more_than_one_paragraph() {
        let t = link(&[
            (Role::Body, "نص(*) ونص(١)"),
            (Role::Footnote, "بقية حاشية سابقة"),
            (Role::Footnote, "(*) أستاذ"),
            (Role::Footnote, "(١) أول"),
            (Role::Footnote, "تتمة"),
        ]);
        assert_eq!(summary(&t), [("(*)", "أستاذ", 0), ("(١)", "أول", 0)]);
        assert_eq!(t.notes[1].text[1].text, "تتمة");
        assert_eq!(t.paragraphs[1].text, "بقية حاشية سابقة");
    }

    #[test]
    fn unclear_places_are_not_tied() {
        let t = link(&[
            (Role::Body, "(١) بند أول في قائمة سنة ١٩٩٧ ص٢/٣"),
            (Role::Body, "قال(٣) ثم قال(٣)"),
            (Role::Footnote, "(١) حاشية"),
            (Role::Footnote, "(٢) حاشية"),
            (Role::Footnote, "(٣) حاشية"),
            (Role::Footnote, "(٤) حاشية"),
            (Role::Footnote, "(٤) حاشية"),
        ]);
        assert_eq!(t.notes, []);
        assert_eq!(t.paragraphs.len(), 7);
        assert_eq!(t.paragraphs[2].text, "(١) حاشية");
    }

    #[test]
    fn the_order_of_the_notes_settles_a_repeated_number() {
        let t =
            link(&[(Role::Body, "البند(٢) ثم قال(١) وقال(٢)"), (Role::Footnote, "(١) أ"), (Role::Footnote, "(٢) ب")]);
        assert_eq!(summary(&t), [("(١)", "أ", 0), ("(٢)", "ب", 0)]);
        assert!(t.notes[1].place.start > t.notes[0].place.start);
    }

    #[test]
    fn years_and_page_numbers_do_not_start_a_note() {
        for t in ["١٩٩٧ م", "٢٣/٤", "3.5 kg", "كتاب", "", "١"] {
            assert!(!starts_with_number(t), "{t}");
        }
        for t in ["(١) انظر", "١) انظر", "١- انظر", "١ انظر", "[12] See", "* انظر"] {
            assert!(starts_with_number(t), "{t}");
        }
    }

    #[test]
    fn a_number_alone_counts_after_a_verse() {
        let t = link(&[(Role::Verse, "في جودة الصقل ١"), (Role::Footnote, "١ الفرند : جوهر السيف")]);
        assert_eq!(summary(&t), [("١", "الفرند : جوهر السيف", 0)]);
    }
}
