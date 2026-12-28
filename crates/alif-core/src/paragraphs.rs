//! Joins the lines of a page into paragraphs.

use crate::table::cell_of;
use crate::{Align, BBox, Better, Cell, Description, Page, Role};

#[derive(Debug, Clone, PartialEq)]
pub struct Paragraph {
    pub role: Role,
    /// The two halves of a verse have a tab between them.
    pub text: String,
    pub align: Option<Align>,
    pub bold: bool,
    /// The line it starts on.
    pub first_line: i64,
    /// The table cell it is in. A cell without text has one empty paragraph.
    pub cell: Option<Cell>,
    /// A picture has no text.
    pub picture: Option<Picture>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    /// Its line in the project file.
    pub line: i64,
    /// Its place on the page.
    pub place: BBox,
    pub better: Option<Better>,
    pub description: Option<Description>,
}

impl Picture {
    /// Its height for a width of 1.
    pub fn shape(&self) -> f32 {
        match self.better {
            Some(b) => b.height as f32 / b.width as f32,
            None => self.place.height() / self.place.width(),
        }
    }
}

/// The paragraphs of a page. Running headers, page numbers and the words inside pictures are
/// left out.
pub fn paragraphs(page: &Page) -> Vec<Paragraph> {
    let mut out: Vec<Paragraph> = Vec::new();
    let mut open = false;
    for line in &page.lines {
        let text = line.text.trim();
        if line.is_picture() {
            out.push(Paragraph {
                role: line.role,
                text: String::new(),
                align: None,
                bold: false,
                first_line: line.id,
                cell: None,
                picture: Some(Picture {
                    line: line.id,
                    place: line.bbox,
                    better: line.better,
                    description: line.description.clone(),
                }),
            });
            open = false;
            continue;
        }
        let cell = cell_of(line);
        let new_cell = cell.is_some() && out.last().is_none_or(|p| p.cell != cell);
        if text.is_empty() && !new_cell || matches!(line.role, Role::Header | Role::PageNumber | Role::Figure) {
            // A paragraph that started on an emptied line starts on the next one instead.
            open &= !line.starts_paragraph;
            continue;
        }
        match out.last_mut() {
            // The empty paragraph of a cell gives way to its text.
            Some(p) if cell.is_some() && p.cell == cell && p.text.is_empty() => {
                (p.text, p.align, p.bold) = (text.replace('\t', " "), line.align, line.bold);
                p.first_line = line.id;
            }
            Some(p) if open && !line.starts_paragraph && p.role == line.role && p.cell == cell => join(p, text),
            _ => out.push(Paragraph {
                role: line.role,
                text: text.replace('\t', " "),
                align: line.align,
                bold: line.bold,
                first_line: line.id,
                cell,
                picture: None,
            }),
        }
        open = true;
    }
    for p in out.iter_mut().filter(|p| p.role == Role::Verse) {
        part_halves(&mut p.text);
    }
    out
}

fn join(p: &mut Paragraph, next: &str) {
    let text = &mut p.text;
    let split_word = text.strip_suffix('-').is_some_and(|t| t.ends_with(|c: char| c.is_ascii_lowercase()))
        && next.starts_with(|c: char| c.is_ascii_lowercase());
    if split_word {
        text.pop();
    } else if p.role == Role::Verse && !text.contains('\t') {
        text.push('\t');
    } else {
        text.push(' ');
    }
    text.push_str(&next.replace('\t', " "));
}

/// A verse on a single line can have its halves parted by stars or dots, as in `... *** ...`.
pub(crate) fn part_halves(text: &mut String) {
    if text.contains('\t') {
        return;
    }
    let is_sign = |w: &str| w == "…" || w.chars().all(|c| c == '*') || (w.len() > 1 && w.chars().all(|c| c == '.'));
    let words: Vec<&str> = text.split_whitespace().collect();
    let from = words.iter().position(|w| is_sign(w));
    let to = words.iter().rposition(|w| is_sign(w));
    let (Some(from), Some(to)) = (from, to) else { return };
    // Several signs in a row, such as `* * *`, are one mark; signs far apart are something else.
    if from > 0 && to + 1 < words.len() && words[from..=to].iter().all(|w| is_sign(w)) {
        *text = format!("{}\t{}", words[..from].join(" "), words[to + 1..].join(" "));
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{BBox, Line};

    pub fn page(lines: &[(Role, bool, &str)]) -> Page {
        let line = |&(role, starts_paragraph, text): &(Role, bool, &str)| Line {
            role,
            starts_paragraph,
            ..Line::new(BBox::new(0., 0., 1., 1.), text)
        };
        Page { index: 0, width: 1, height: 1, lines: lines.iter().map(line).collect() }
    }

    fn texts(p: &Page) -> Vec<String> {
        paragraphs(p).into_iter().map(|p| p.text).collect()
    }

    #[test]
    fn lines_become_paragraphs() {
        let p = page(&[
            (Role::Header, true, "رأس"),
            (Role::Body, true, "أول"),
            (Role::Body, false, "تتمة"),
            (Role::Body, true, "read-"),
            (Role::Body, false, "ing"),
            (Role::Body, true, " "),
            (Role::Body, false, "ثالث"),
            (Role::PageNumber, true, "٣"),
        ]);
        assert_eq!(texts(&p), ["أول تتمة", "reading", "ثالث"]);
    }

    #[test]
    fn a_picture_stands_alone_and_the_words_in_it_are_left_out() {
        let p = page(&[
            (Role::Body, true, "قبل"),
            (Role::Figure, true, ""),
            (Role::Figure, true, "كلمة في الصورة"),
            (Role::Body, false, "بعد"),
        ]);
        let found = paragraphs(&p);
        assert_eq!(found.iter().map(|p| p.picture.is_some()).collect::<Vec<_>>(), [false, true, false]);
        assert_eq!(found[2].text, "بعد");
    }

    #[test]
    fn verse_halves_are_kept_apart() {
        let p = page(&[
            (Role::Verse, true, "قفا نبك"),
            (Role::Verse, false, "بسقط اللوى"),
            (Role::Verse, true, "فتوضح * * * لما نسجتها"),
            (Role::Verse, true, "بلا شطر ..."),
        ]);
        assert_eq!(texts(&p), ["قفا نبك\tبسقط اللوى", "فتوضح\tلما نسجتها", "بلا شطر ..."]);
    }
}
