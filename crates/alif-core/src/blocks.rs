//! The blocks a page is made of, as a person sees them: paragraphs, poems, tables and pictures. They are not
//! kept: they follow from the lines, and a change to a block is another arrangement of the lines.

use crate::bidi::is_rtl;
use crate::{BBox, Line, Role};
use serde::Deserialize;
use std::ops::Range;

/// The blocks of a page, as ranges of its lines.
pub fn blocks(lines: &[Line]) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    for i in 0..lines.len() {
        match out.last_mut() {
            Some(last) if goes_on(&lines[i - 1], &lines[i]) => last.end = i + 1,
            _ => out.push(i..i + 1),
        }
    }
    out
}

fn goes_on(a: &Line, b: &Line) -> bool {
    match (a.cell, b.cell) {
        (Some(x), Some(y)) if a.role == Role::Table && b.role == Role::Table => return x.table == y.table,
        (None, None) => {}
        _ => return false,
    }
    let picture = a.is_picture() || b.is_picture();
    !picture && a.role == b.role && (a.role == Role::Verse || !b.starts_paragraph)
}

/// A change to a block, given by its number, or to a line in it, given by its place on the page.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockChange {
    /// Puts it before the block that has this number now, or at the end.
    Move(usize),
    /// Joins it with the next block.
    Join,
    /// Starts another block at this line.
    Split(usize),
    Delete,
    /// Gives a picture another place on the page.
    Area(BBox),
}

/// The lines after a change, or `None` when it cannot be made.
pub fn change_block(lines: &[Line], block: usize, change: BlockChange) -> Option<Vec<Line>> {
    let all = blocks(lines);
    let here = all.get(block)?.clone();
    let mut out = lines.to_vec();
    match change {
        BlockChange::Move(to) => {
            if to == block || to == block + 1 || to > all.len() {
                return None;
            }
            let at = all.get(to).map_or(lines.len(), |b| b.start);
            let mut moved: Vec<Line> = out.drain(here.clone()).collect();
            // Otherwise it would run into the block before it, or the next one into it.
            moved[0].starts_paragraph = true;
            if let Some(next) = out.get_mut(here.start) {
                next.starts_paragraph = true;
            }
            let at = if at > here.start { at - here.len() } else { at };
            if let Some(next) = out.get_mut(at) {
                next.starts_paragraph = true;
            }
            out.splice(at..at, moved);
        }
        BlockChange::Join => {
            let next = all.get(block + 1)?.clone();
            let text = |r: &Range<usize>| lines[r.clone()].iter().all(|l| l.cell.is_none() && !l.is_picture());
            if !text(&here) || !text(&next) {
                return None;
            }
            let role = lines[here.start].role;
            for l in &mut out[next.clone()] {
                l.role = role;
            }
            out[next.start].starts_paragraph = false;
        }
        BlockChange::Split(line) => {
            let l = out.get_mut(line).filter(|l| here.contains(&line) && line > here.start && l.cell.is_none())?;
            if l.role == Role::Verse {
                return None;
            }
            l.starts_paragraph = true;
        }
        BlockChange::Delete => {
            out.drain(here.clone());
            if let Some(next) = out.get_mut(here.start) {
                next.starts_paragraph = true;
            }
        }
        BlockChange::Area(area) => {
            let l =
                out.get_mut(here.start).filter(|l| l.is_picture() && area.width() >= 1.0 && area.height() >= 1.0)?;
            l.bbox = area;
        }
    }
    Some(out)
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineChange {
    /// Starts another line at this word of the text, counted from 0.
    Split(usize),
    /// Joins it with the next line of its block.
    Join,
    /// Adds an empty line after it.
    Add,
    Delete,
}

/// The lines after a change to one of them, or `None` when it cannot be made.
pub fn change_line(lines: &[Line], at: usize, change: LineChange) -> Option<Vec<Line>> {
    let line = lines.get(at)?;
    let mut out = lines.to_vec();
    match change {
        LineChange::Split(word) => {
            let (first, second) = split(line, word)?;
            out.splice(at..=at, [first, second]);
        }
        LineChange::Join => {
            let next = lines.get(at + 1).filter(|n| goes_on(line, n) && n.cell == line.cell && !line.is_picture())?;
            out.splice(at..=at + 1, [join(line, next)]);
        }
        LineChange::Add => {
            // It stands just under the line, as tall as it is.
            let (b, tall) = (line.bbox, line.bbox.height().min(0.5 * line.bbox.width()));
            let new = Line {
                role: if line.is_picture() { Role::Body } else { line.role },
                cell: line.cell,
                align: line.align,
                bold: line.bold,
                starts_paragraph: line.is_picture(),
                reviewed: true,
                ..Line::new(BBox::new(b.x0, b.y1, b.x1, b.y1 + tall), "")
            };
            out.insert(at + 1, new);
        }
        LineChange::Delete => {
            // Every cell of a table keeps a line.
            if line.cell.is_some() && lines.iter().filter(|l| l.cell == line.cell).count() < 2 {
                return None;
            }
            out.remove(at);
            if let Some(next) = out.get_mut(at).filter(|n| goes_on(line, n)) {
                next.starts_paragraph |= line.starts_paragraph;
            }
        }
    }
    Some(out)
}

fn split(line: &Line, word: usize) -> Option<(Line, Line)> {
    let now: Vec<&str> = line.text.split_whitespace().collect();
    let read: Vec<&str> = line.ocr_text.split_whitespace().collect();
    if word == 0 || word >= now.len() {
        return None;
    }
    // Where the text was changed, the words that were read are parted at the same share.
    let there = if read.len() == now.len() { word } else { (word * read.len() + now.len() / 2) / now.len() };
    let known = line.words.len() == read.len() && there > 0 && there < read.len();
    let b = line.bbox;
    let rtl = is_rtl(&line.text);
    let cut = if known {
        let (a, b) = (line.words[there - 1], line.words[there]);
        if rtl {
            (a.0 + b.1) / 2.0
        } else {
            (a.1 + b.0) / 2.0
        }
    } else {
        let before = now[..word].join(" ").chars().count() as f32 / line.text.chars().count() as f32;
        if rtl {
            b.x1 - before * b.width()
        } else {
            b.x0 + before * b.width()
        }
    }
    .clamp(b.x0, b.x1);
    let boxes = [BBox::new(b.x0, b.y0, cut, b.y1), BBox::new(cut, b.y0, b.x1, b.y1)];
    let piece = |first: bool| {
        let (words, from) = if first { (&read[..there], 0) } else { (&read[there..], there) };
        Line {
            id: 0,
            text: if first { now[..word].join(" ") } else { now[word..].join(" ") },
            ocr_text: words.join(" "),
            bbox: boxes[usize::from(first == rtl)],
            doubts: line.doubts.iter().filter(|&&d| (d as usize >= there) != first).map(|d| d - from as u32).collect(),
            words: if known { line.words[from..from + words.len()].to_vec() } else { Vec::new() },
            starts_paragraph: first && line.starts_paragraph,
            ..line.clone()
        }
    };
    Some((piece(true), piece(false)))
}

fn join(a: &Line, b: &Line) -> Line {
    let words = |t: &str| t.split_whitespace().count();
    let first = words(&a.ocr_text);
    let known = |l: &Line| l.words.len() == words(&l.ocr_text);
    let text = |a: &str, b: &str| format!("{a} {b}").trim().to_owned();
    // The doubts of a line that was reviewed are settled.
    let doubts = |l: &Line, from: usize| -> Vec<u32> {
        let open = l.doubts.iter().filter(|_| !l.reviewed);
        open.map(|d| d + from as u32).collect()
    };
    let (x, y) = (a.text.chars().count() as f32, b.text.chars().count() as f32);
    Line {
        id: 0,
        bbox: a.bbox.union(&b.bbox),
        text: text(&a.text, &b.text),
        ocr_text: text(&a.ocr_text, &b.ocr_text),
        confidence: if x + y > 0.0 { (a.confidence * x + b.confidence * y) / (x + y) } else { a.confidence },
        doubts: [doubts(a, 0), doubts(b, first)].concat(),
        guesses: [a.guesses.clone(), b.guesses.clone()].concat(),
        reviewed: a.reviewed && b.reviewed,
        vowelled: a.vowelled || b.vowelled,
        words: if known(a) && known(b) { [a.words.clone(), b.words.clone()].concat() } else { Vec::new() },
        ..a.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Cell;

    fn page() -> Vec<Line> {
        let line = |id, role, starts_paragraph, text: &str| Line {
            id,
            role,
            starts_paragraph,
            ..Line::new(BBox::new(0., 20. * id as f32, 100., 20. * id as f32 + 15.), text)
        };
        let cell = |col| Some(Cell { table: 0, row: 0, col, rows: 1, cols: 1 });
        vec![
            line(1, Role::Heading, true, "عنوان"),
            line(2, Role::Body, true, "أ ب"),
            line(3, Role::Body, false, "ج د"),
            line(4, Role::Verse, true, "صدر"),
            line(5, Role::Verse, false, "عجز"),
            line(6, Role::Verse, true, "صدر"),
            Line { cell: cell(0), ..line(7, Role::Table, true, "خ") },
            Line { cell: cell(1), ..line(8, Role::Table, true, "") },
            line(9, Role::Figure, true, ""),
            line(10, Role::Body, true, "آخر"),
        ]
    }

    fn show(lines: &[Line]) -> String {
        let block = |r: Range<usize>| lines[r].iter().map(|l| l.id.to_string()).collect::<Vec<_>>().join(" ");
        blocks(lines).into_iter().map(block).collect::<Vec<_>>().join(" | ")
    }

    #[test]
    fn a_page_is_parted_into_blocks() {
        assert_eq!(show(&page()), "1 | 2 3 | 4 5 6 | 7 8 | 9 | 10");
    }

    #[test]
    fn blocks_are_moved_joined_split_and_deleted() {
        let after = |block, change| change_block(&page(), block, change).map(|l| show(&l));
        let is = |s: &str| Some(s.to_owned());
        assert_eq!(after(1, BlockChange::Move(0)), is("2 3 | 1 | 4 5 6 | 7 8 | 9 | 10"));
        assert_eq!(after(0, BlockChange::Move(6)), is("2 3 | 4 5 6 | 7 8 | 9 | 10 | 1"));
        assert_eq!(after(1, BlockChange::Move(5)), is("1 | 4 5 6 | 7 8 | 9 | 2 3 | 10"));
        assert_eq!(after(1, BlockChange::Move(2)), None);
        assert_eq!(after(0, BlockChange::Join), is("1 2 3 | 4 5 6 | 7 8 | 9 | 10"));
        assert_eq!(
            (after(2, BlockChange::Join), after(4, BlockChange::Join), after(5, BlockChange::Join)),
            (None, None, None)
        );
        assert_eq!(after(1, BlockChange::Split(2)), is("1 | 2 | 3 | 4 5 6 | 7 8 | 9 | 10"));
        assert_eq!((after(1, BlockChange::Split(1)), after(1, BlockChange::Split(3))), (None, None));
        assert_eq!(after(3, BlockChange::Delete), is("1 | 2 3 | 4 5 6 | 9 | 10"));
        let area = BBox::new(1., 2., 30., 40.);
        assert_eq!(change_block(&page(), 4, BlockChange::Area(area)).unwrap()[8].bbox, area);
        assert_eq!(after(1, BlockChange::Area(area)), None);
    }

    #[test]
    fn a_line_is_split_and_joined_with_its_words() {
        let mut lines = page();
        lines[1] = Line {
            doubts: vec![0, 2],
            words: vec![(70., 100.), (40., 60.), (0., 30.)],
            ..Line {
                id: 2,
                role: Role::Body,
                starts_paragraph: true,
                ..Line::new(BBox::new(0., 40., 100., 55.), "أب جد هو")
            }
        };
        let cut = change_line(&lines, 1, LineChange::Split(1)).unwrap();
        let (a, b) = (&cut[1], &cut[2]);
        assert_eq!(
            (a.text.as_str(), a.bbox.x0, a.bbox.x1, &a.doubts[..], a.starts_paragraph),
            ("أب", 65., 100., &[0][..], true)
        );
        assert_eq!(
            (b.text.as_str(), b.bbox.x0, b.bbox.x1, &b.doubts[..], b.starts_paragraph),
            ("جد هو", 0., 65., &[1][..], false)
        );
        let whole = change_line(&cut, 1, LineChange::Join).unwrap();
        assert_eq!(Line { id: 2, ..whole[1].clone() }, lines[1]);
        assert_eq!(change_line(&lines, 1, LineChange::Split(3)), None);
        assert_eq!(change_line(&lines, 2, LineChange::Join), None);
    }

    #[test]
    fn lines_are_added_and_deleted() {
        let lines = page();
        let added = change_line(&lines, 1, LineChange::Add).unwrap();
        assert_eq!((show(&added), added[2].bbox.y0), ("1 | 2 0 3 | 4 5 6 | 7 8 | 9 | 10".into(), lines[1].bbox.y1));
        assert_eq!(show(&change_line(&lines, 1, LineChange::Delete).unwrap()), "1 | 3 | 4 5 6 | 7 8 | 9 | 10");
        assert_eq!(change_line(&lines, 6, LineChange::Delete), None);
    }
}
