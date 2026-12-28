//! Brings what was corrected on the pages since into a text that a person has changed on the book screen.

use super::*;
use similar::{capture_diff_slices, Algorithm, DiffOp};
use std::collections::HashMap;

/// `base` is the text of the pages as it was when the person began, `new` as it is now, and `mine` what the person
/// made of it. Where both changed the same words, those of the person stay.
pub fn merge(base: &Flow, new: Flow, mine: Flow) -> Flow {
    if *base == new {
        return mine;
    }
    if *base == mine {
        return new;
    }
    Flow { content: join(blend(cut(&base.content), cut(&new.content), cut(&mine.content))) }
}

/// The text is compared piece by piece: words with the space after them, and the starts of paragraphs.
#[derive(Debug, Clone, PartialEq)]
enum Piece {
    /// A paragraph or a verse, without its text.
    Start(Block),
    /// A thing without text of its own to compare.
    Whole(Block),
    /// Between the halves of a verse.
    Half,
    /// A word whose letters may look different from each other.
    Word(Vec<Inline>),
    /// Something else in a line.
    Other(Inline),
}

impl Piece {
    /// Two pieces with the same name are the same thing, though it may have changed.
    fn name(&self) -> String {
        match self {
            Self::Word(parts) => plain(parts).trim().to_owned(),
            Self::Start(_) => "\u{1}start".into(),
            Self::Half => "\u{1}half".into(),
            Self::Whole(Block::Table { .. }) => "\u{1}table".into(),
            Self::Whole(Block::Picture { .. }) => "\u{1}picture".into(),
            Self::Whole(_) => "\u{1}break".into(),
            Self::Other(Inline::Page { attrs }) => format!("\u{1}page {}", attrs.id),
            Self::Other(Inline::Note { .. }) => "\u{1}note".into(),
            Self::Other(_) => "\u{1}line".into(),
        }
    }
}

fn cut(blocks: &[Block]) -> Vec<Piece> {
    let mut out = Vec::new();
    for block in blocks {
        match block {
            Block::Paragraph { attrs, content } => {
                out.push(Piece::Start(Block::Paragraph { attrs: attrs.clone(), content: Vec::new() }));
                cut_line(content, &mut out);
            }
            Block::Verse { attrs, content } => {
                out.push(Piece::Start(Block::Verse { attrs: attrs.clone(), content: Vec::new() }));
                for (k, half) in content.iter().enumerate() {
                    if k > 0 {
                        out.push(Piece::Half);
                    }
                    cut_line(&half.content, &mut out);
                }
            }
            other => out.push(Piece::Whole(other.clone())),
        }
    }
    out
}

fn cut_line(content: &[Inline], out: &mut Vec<Piece>) {
    // The word being put together, and whether its space has begun.
    let (mut word, mut spaced) = (Vec::new(), false);
    for inline in content {
        let Inline::Text { text, marks } = inline else {
            if !word.is_empty() {
                out.push(Piece::Word(std::mem::take(&mut word)));
            }
            out.push(Piece::Other(inline.clone()));
            continue;
        };
        let mut part = String::new();
        for c in text.chars() {
            if spaced && !c.is_whitespace() {
                add(&mut word, std::mem::take(&mut part), marks);
                if !word.is_empty() {
                    out.push(Piece::Word(std::mem::take(&mut word)));
                }
            }
            spaced = c.is_whitespace();
            part.push(c);
        }
        add(&mut word, part, marks);
    }
    if !word.is_empty() {
        out.push(Piece::Word(word));
    }
}

/// Adds text at the end, to the last piece when it looks the same.
fn add(line: &mut Vec<Inline>, new: String, look: &[Mark]) {
    match line.last_mut() {
        _ if new.is_empty() => {}
        Some(Inline::Text { text, marks }) if marks == look => text.push_str(&new),
        _ => line.push(Inline::Text { text: new, marks: look.to_vec() }),
    }
}

fn join(pieces: Vec<Piece>) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    // Which half of a verse the words go into.
    let mut half = 0;
    for piece in pieces {
        let line = match piece {
            Piece::Start(mut block) => {
                if let Block::Verse { content, .. } = &mut block {
                    *content = vec![Half::default(), Half::default()];
                }
                half = 0;
                out.push(block);
                continue;
            }
            Piece::Whole(block) => {
                out.push(block);
                continue;
            }
            Piece::Half => {
                half = 1;
                continue;
            }
            Piece::Word(parts) => parts,
            Piece::Other(inline) => vec![inline],
        };
        // Text whose paragraph is gone gets a new one.
        if !matches!(out.last(), Some(Block::Paragraph { .. } | Block::Verse { .. })) {
            out.push(Block::Paragraph { attrs: Kind::default(), content: Vec::new() });
        }
        let content = match out.last_mut() {
            Some(Block::Paragraph { content, .. }) => content,
            Some(Block::Verse { content, .. }) => &mut content[half].content,
            _ => unreachable!("a paragraph was just added"),
        };
        for inline in line {
            match inline {
                Inline::Text { text, marks } => add(content, text, &marks),
                other => content.push(other),
            }
        }
    }
    out
}

/// Takes from each side what only it changed.
fn blend(base: Vec<Piece>, new: Vec<Piece>, mine: Vec<Piece>) -> Vec<Piece> {
    let (in_new, in_mine) = (matches(&base, &new), matches(&base, &mine));
    let mut out = Vec::with_capacity(mine.len());
    let (mut n, mut m, mut from) = (0, 0, 0);
    for at in 0..=base.len() {
        // The next piece that all three have, or the end.
        let (n_at, m_at) = if at == base.len() {
            (new.len(), mine.len())
        } else {
            let (Some(n), Some(m)) = (in_new[at], in_mine[at]) else { continue };
            (n, m)
        };
        let kept: Vec<_> = in_mine[from..at].iter().map(|k| k.map(|k| k - m)).collect();
        out.extend(choose(&base[from..at], &new[n..n_at], &mine[m..m_at], &kept));
        if at < base.len() {
            out.push(blend_one(&base[at], &new[n_at], &mine[m_at]));
            (n, m, from) = (n_at + 1, m_at + 1, at + 1);
        }
    }
    out
}

/// Where each piece of `a` is in `b`.
fn matches(a: &[Piece], b: &[Piece]) -> Vec<Option<usize>> {
    // Numbers are faster to compare than names.
    let mut numbers = HashMap::new();
    let mut number = |p: &Piece| {
        let next = numbers.len();
        *numbers.entry(p.name()).or_insert(next)
    };
    let (a, b): (Vec<usize>, Vec<usize>) = (a.iter().map(&mut number).collect(), b.iter().map(&mut number).collect());
    let mut out = vec![None; a.len()];
    for op in capture_diff_slices(Algorithm::Myers, &a, &b) {
        if let DiffOp::Equal { old_index, new_index, len } = op {
            (0..len).for_each(|i| out[old_index + i] = Some(new_index + i));
        }
    }
    out
}

/// A stretch that is not the same in all three. `kept` tells where in `mine` the pieces of `base` still are.
fn choose(base: &[Piece], new: &[Piece], mine: &[Piece], kept: &[Option<usize>]) -> Vec<Piece> {
    let same = |a: &[Piece], b: &[Piece]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.name() == b.name());
    if same(base, new) {
        return mine.to_vec();
    }
    if base.len() == new.len() {
        // Word for word: those the person left alone are exchanged.
        let mut out = mine.to_vec();
        for ((b, n), at) in base.iter().zip(new).zip(kept) {
            if let Some(at) = at.filter(|_| b.name() != n.name()) {
                out[at] = dressed(n, b, &mine[at]);
            }
        }
        return out;
    }
    if same(base, mine) {
        new.to_vec()
    } else {
        mine.to_vec()
    }
}

/// A new word, in the look the person gave to the old one and with the same space around it.
fn dressed(new: &Piece, old: &Piece, mine: &Piece) -> Piece {
    match (new, mine) {
        (Piece::Word(word), Piece::Word(look)) if old != mine => {
            let marks = look.iter().find_map(|i| match i {
                Inline::Text { marks, .. } => Some(marks.clone()),
                _ => None,
            });
            let text = plain(look).replacen(&mine.name(), plain(word).trim(), 1);
            Piece::Word(vec![Inline::Text { text, marks: marks.unwrap_or_default() }])
        }
        _ => new.clone(),
    }
}

/// The same thing in all three.
fn blend_one(base: &Piece, new: &Piece, mine: &Piece) -> Piece {
    if base == mine {
        return new.clone();
    }
    match (base, new, mine) {
        // Everything but where its page begins is the choice of the person, unless they left it as it was.
        (
            Piece::Start(Block::Paragraph { attrs: b, .. }),
            Piece::Start(Block::Paragraph { attrs: n, .. }),
            Piece::Start(Block::Paragraph { attrs: m, .. }),
        ) => {
            let attrs = Kind {
                style: if b.style == m.style { n.style } else { m.style },
                align: if b.align == m.align { n.align } else { m.align },
                list: m.list,
                starts: if b.starts == m.starts { n.starts } else { m.starts },
            };
            Piece::Start(Block::Paragraph { attrs, content: Vec::new() })
        }
        (
            Piece::Other(Inline::Note { content: b, .. }),
            Piece::Other(Inline::Note { attrs, content: n }),
            Piece::Other(Inline::Note { content: m, .. }),
        ) => {
            let content = blend_lines(b, n, m);
            Piece::Other(Inline::Note { attrs: attrs.clone(), content })
        }
        (
            Piece::Whole(Block::Table { content: b, .. }),
            Piece::Whole(Block::Table { content: n, .. }),
            Piece::Whole(Block::Table { attrs, content: m }),
        ) if same_cells(b, n) && same_cells(b, m) => {
            let cells = |rows: &[Row]| -> Vec<TableCell> { rows.iter().flat_map(|r| r.content.clone()).collect() };
            let mut content = m.clone();
            let all = content.iter_mut().flat_map(|r| &mut r.content);
            for ((cell, b), n) in all.zip(cells(b)).zip(cells(n)) {
                cell.content = join(blend(cut(&b.content), cut(&n.content), cut(&cell.content)));
            }
            Piece::Whole(Block::Table { attrs: attrs.clone(), content })
        }
        // The person chooses its width and its place here. Everything else comes from its page.
        (
            Piece::Whole(Block::Picture { attrs: b }),
            Piece::Whole(Block::Picture { attrs: n }),
            Piece::Whole(Block::Picture { attrs: m }),
        ) if same_picture(b, m) => {
            let attrs = PictureLook {
                width: if b.width == m.width { n.width } else { m.width },
                description: if b.description == m.description { n.description.clone() } else { m.description.clone() },
                starts: if b.starts == m.starts { n.starts } else { m.starts },
                ..n.clone()
            };
            Piece::Whole(Block::Picture { attrs })
        }
        _ => mine.clone(),
    }
}

/// Whether two are the same picture of the scan. Books from before format 14 do not know its line.
fn same_picture(a: &PictureLook, b: &PictureLook) -> bool {
    a.page == b.page && a.place == b.place
}

fn same_cells(a: &[Row], b: &[Row]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.content.len() == b.content.len())
}

fn blend_lines(base: &[Inline], new: &[Inline], mine: &[Inline]) -> Vec<Inline> {
    let [base, new, mine] = [base, new, mine].map(|line| {
        let mut out = Vec::new();
        cut_line(line, &mut out);
        out
    });
    match join(blend(base, new, mine)).into_iter().next() {
        Some(Block::Paragraph { content, .. }) => content,
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> Block {
        Block::Paragraph { attrs: Kind::default(), content: vec![Inline::plain(text)] }
    }

    fn flow(texts: &[&str]) -> Flow {
        Flow { content: texts.iter().map(|t| text(t)).collect() }
    }

    fn bold(text: &str) -> Inline {
        Inline::Text { text: text.into(), marks: vec![Mark::Bold] }
    }

    #[test]
    fn both_sides_are_kept() {
        let base = flow(&["قال الرحل لصاحبه نعم", "ثم مضى", "وعاد"]);
        let new = flow(&["قال الرجل لصاحبه نعم", "ثم مضى", "سطر جديد", "وعاد"]);
        let mine = flow(&["قال الرحل", "لصاحبه: نعم", "وعاد إليه"]);
        let merged = merge(&base, new, mine);
        assert_eq!(merged, flow(&["قال الرجل", "لصاحبه: نعم", "سطر جديد", "وعاد إليه"]));
    }

    #[test]
    fn the_person_wins_and_the_look_stays() {
        let base = flow(&["واحد اثنان ثلاثة أربعة"]);
        let mine = |second: Inline, fourth: &str| Flow {
            content: vec![Block::Paragraph {
                attrs: Kind { style: Style::Quote, ..Kind::default() },
                content: vec![Inline::plain("واحد "), second, Inline::plain(format!("ثلاثة {fourth}"))],
            }],
        };
        let new = flow(&["واحد إثنان ثلاثة رابعة"]);
        assert_eq!(merge(&base, new, mine(bold("اثنان "), "الرابع")), mine(bold("إثنان "), "الرابع"));
    }

    #[test]
    fn notes_verses_and_tables_are_merged_inside() {
        let make = |note: &str, half: &str, cell: &str, end: &str| {
            let note = Inline::Note { attrs: NoteMark::default(), content: vec![Inline::plain(note)] };
            let cell = TableCell { attrs: Span::default(), content: vec![text("أ"), text(cell)] };
            Flow {
                content: vec![
                    Block::Paragraph {
                        attrs: Kind::default(),
                        content: vec![Inline::plain("متن"), note, Inline::plain(end)],
                    },
                    Block::Verse {
                        attrs: Place::default(),
                        content: vec![
                            Half { content: vec![Inline::plain("صدر")] },
                            Half { content: vec![Inline::plain(half)] },
                        ],
                    },
                    Block::Table { attrs: TableLook::default(), content: vec![Row { content: vec![cell] }] },
                    Block::PageBreak,
                ],
            }
        };
        let base = make("هو زبد أخي", "عجر", "خليه", " نهاية");
        let new = make("هو زيد أخي", "عجز", "خلية", " نهاية");
        let mine = make("هو زبد أخي الكبير", "عجر", "خليه ثانية", " النهاية");
        assert_eq!(merge(&base, new, mine), make("هو زيد أخي الكبير", "عجز", "خلية ثانية", " النهاية"));
    }

    #[test]
    fn nothing_is_lost_by_cutting() {
        let line = vec![Inline::plain(" أ"), bold("ب  ج"), Inline::Break, Inline::plain("د "), bold("ه")];
        let empty = Block::Paragraph { attrs: Kind::default(), content: Vec::new() };
        let all = vec![Block::Paragraph { attrs: Kind::default(), content: line }, empty, text("و")];
        assert_eq!(join(cut(&all)), all);
    }
}
