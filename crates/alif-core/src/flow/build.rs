//! Makes the flowing text from the pages.

use super::*;
use crate::table::shape;
use crate::{link_notes, paragraphs, Note, Page, PageText, Paragraph, Role};
use std::ops::Range;

/// The text of the book, from its pages in order and their numbers in the project file.
pub fn build<'a>(pages: impl IntoIterator<Item = (i64, &'a Page)>) -> Flow {
    let mut book = Builder::default();
    for (at, (id, page)) in pages.into_iter().enumerate() {
        book.page(PageMark { id, number: at as u32 + 1 }, page);
    }
    book.finish()
}

#[derive(Default)]
struct Builder {
    blocks: Vec<Block>,
    /// Footnotes without a place that stand under a paragraph which may go on on the next page.
    waiting: Vec<Block>,
    /// The page that begins with the next thing.
    starts: Option<PageMark>,
    /// Whether the last paragraph stops in the middle of a sentence.
    open: bool,
}

impl Builder {
    fn page(&mut self, mark: PageMark, page: &Page) {
        self.starts = Some(mark);
        let text = link_notes(paragraphs(page));
        // The notes are counted unless that could clash with a note that is still plain text, or the book marks its
        // notes with stars. Then the marks of the book are kept.
        let own = text.notes.iter().any(|n| n.mark.contains('*')) || !text.untied().is_empty();
        let in_text = |p: &Paragraph| p.role != Role::Footnote;
        let last = text.paragraphs.iter().rposition(in_text);
        for (i, p) in text.paragraphs.iter().enumerate() {
            let goes_on = i == 0 && self.open && p.role == Role::Body && p.align.is_none();
            let (starts, content) = (self.starts, pieces(&text, i, 0..p.text.len(), own));
            if let (true, Some(mark), Some(Block::Paragraph { content: before, .. })) =
                (goes_on, starts, self.blocks.last_mut())
            {
                before.push(Inline::plain(" "));
                before.push(Inline::Page { attrs: mark });
                before.extend(content);
                self.starts = None;
            } else {
                let Some(mut block) = block(page, mark.id, &text, i, content, own) else { continue };
                block.set_starts(self.starts.take());
                if self.open && last.is_some_and(|l| l < i) {
                    self.waiting.push(block);
                } else {
                    self.blocks.append(&mut self.waiting);
                    self.blocks.push(block);
                }
            }
            if Some(i) == last {
                self.open = p.role == Role::Body && p.cell.is_none() && p.picture.is_none() && goes_on_after(&p.text);
            }
        }
    }

    fn finish(mut self) -> Flow {
        self.blocks.append(&mut self.waiting);
        Flow { content: self.blocks }
    }
}

/// Whether a paragraph stops in the middle of a sentence.
fn goes_on_after(text: &str) -> bool {
    text.chars()
        .next_back()
        .is_some_and(|c| c.is_alphabetic() || "،,؛;-ـ".contains(c) || ('\u{64B}'..='\u{652}').contains(&c))
}

/// The block that begins with a paragraph; nothing for the later paragraphs of a table.
fn block(page: &Page, id: i64, text: &PageText, i: usize, content: Vec<Inline>, own: bool) -> Option<Block> {
    let p = &text.paragraphs[i];
    if let Some(picture) = &p.picture {
        let width = (picture.place.width() / page.width.max(1) as f32).clamp(0.02, 1.0);
        return Some(Block::Picture { attrs: PictureLook::new(id, picture, width) });
    }
    if let Some(cell) = p.cell {
        let before = i.checked_sub(1).and_then(|i| text.paragraphs[i].cell);
        return before.is_none_or(|c| c.table != cell.table).then(|| table(page, text, i, cell.table, own));
    }
    if p.role == Role::Verse {
        if let Some((first, _)) = p.text.split_once('\t') {
            let half = |part| Half { content: pieces(text, i, part, own) };
            let content = vec![half(0..first.len()), half(first.len() + 1..p.text.len())];
            return Some(Block::Verse { attrs: Place::default(), content });
        }
    }
    let style = match p.role {
        Role::Heading => Style::Heading1,
        Role::Footnote => Style::Note,
        Role::Caption => Style::Caption,
        _ => Style::Body,
    };
    // A verse with one half stands in the middle.
    let align = p.align.or((p.role == Role::Verse).then_some(Align::Center));
    Some(Block::Paragraph { attrs: Kind { style, align, ..Kind::default() }, content })
}

fn table(page: &Page, text: &PageText, from: usize, table: u16, own: bool) -> Block {
    let look = shape(&page.lines, table);
    let mut rows: Vec<Row> = (0..look.rows).map(|_| Row { content: Vec::new() }).collect();
    let mut before = None;
    for (i, p) in text.paragraphs.iter().enumerate().skip(from) {
        let Some(cell) = p.cell.filter(|c| c.table == table) else { break };
        let row = &mut rows[cell.row as usize].content;
        if before != Some(cell) {
            let attrs = Span { rowspan: cell.rows.max(1), colspan: cell.cols.max(1) };
            row.push(TableCell { attrs, content: Vec::new() });
        }
        before = Some(cell);
        let attrs = Kind { align: p.align, ..Kind::default() };
        let content = pieces(text, i, 0..p.text.len(), own);
        row.last_mut().expect("just added").content.push(Block::Paragraph { attrs, content });
    }
    Block::Table { attrs: TableLook { rtl: look.rtl, widths: look.widths, header: false, starts: None }, content: rows }
}

/// A part of a paragraph, with its notes at their places.
fn pieces(text: &PageText, at: usize, part: Range<usize>, own: bool) -> Vec<Inline> {
    let p = &text.paragraphs[at];
    // Headings are bold by their style.
    let bold = p.bold && p.role != Role::Heading;
    let mut out = Vec::new();
    let mut from = part.start;
    let mine = |n: &&Note| n.paragraph == at && part.start <= n.place.start && n.place.end <= part.end;
    for note in text.notes.iter().filter(mine) {
        push(&mut out, &p.text[from..note.place.start], bold);
        let mut content = Vec::new();
        for (k, p) in note.text.iter().enumerate() {
            if k > 0 {
                content.push(Inline::Break);
            }
            push(&mut content, p.text.trim(), p.bold);
        }
        out.push(Inline::Note { attrs: NoteMark { mark: own.then(|| note.mark.clone()) }, content });
        from = note.place.end;
    }
    push(&mut out, &p.text[from..part.end], bold);
    out
}

fn push(out: &mut Vec<Inline>, text: &str, bold: bool) {
    if !text.is_empty() {
        let marks = if bold { vec![Mark::Bold] } else { Vec::new() };
        out.push(Inline::Text { text: text.replace('\t', " "), marks });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paragraphs::tests::page;

    fn texts(flow: &Flow) -> Vec<String> {
        let text = |b: &Block| match b {
            Block::Paragraph { content, .. } => plain(content),
            Block::Verse { content, .. } => format!("{} | {}", plain(&content[0].content), plain(&content[1].content)),
            Block::Table { .. } => "table".into(),
            Block::Picture { .. } => "picture".into(),
            Block::PageBreak => "break".into(),
        };
        flow.content.iter().map(text).collect()
    }

    #[test]
    fn a_sentence_goes_on_over_the_page_and_past_its_notes() {
        let first =
            page(&[(Role::Heading, true, "باب"), (Role::Body, true, "قال الرجل"), (Role::Footnote, true, "حاشية")]);
        let second = page(&[(Role::Body, true, "لصاحبه (١) نعم."), (Role::Footnote, true, "(١) هو زيد")]);
        let third = page(&[(Role::Body, true, "ثم مضى.")]);
        let flow = build([(7, &first), (8, &second), (9, &third)]);
        assert_eq!(texts(&flow), ["باب", "قال الرجل لصاحبه  نعم.", "حاشية", "ثم مضى."]);
        let Block::Paragraph { content, .. } = &flow.content[1] else { panic!() };
        assert_eq!(content[2], Inline::Page { attrs: PageMark { id: 8, number: 2 } });
        let note = Inline::Note { attrs: NoteMark::default(), content: vec![Inline::plain("هو زيد")] };
        assert_eq!(content[4], note);
        assert_eq!(
            flow.content.iter().map(|b| b.starts().map(|s| s.id)).collect::<Vec<_>>(),
            [Some(7), None, None, Some(9)]
        );
        // Page by page, it is as it was.
        let pages = flow.clone().by_pages();
        assert_eq!(pages.iter().map(|p| (p.0.unwrap().id, p.1.len())).collect::<Vec<_>>(), [(7, 2), (8, 2), (9, 1)]);
        assert_eq!(texts(&flow.only(|n| n == 3)), ["ثم مضى."]);
    }

    #[test]
    fn it_has_the_form_of_the_editor() {
        let mut p = page(&[(Role::Verse, true, "أ *** ب"), (Role::Body, true, "نص")]);
        p.lines[1].bold = true;
        let flow = build([(1, &p)]);
        let json = serde_json::to_value(&flow).unwrap();
        assert_eq!(json["type"], "doc");
        assert_eq!(
            json["content"][0]["content"][1],
            serde_json::json!({"type":"half","content":[{"type":"text","text":"ب"}]})
        );
        assert_eq!(json["content"][1]["content"][0]["marks"], serde_json::json!([{"type":"bold"}]));
        assert_eq!(serde_json::from_value::<Flow>(json).unwrap(), flow);
    }
}
