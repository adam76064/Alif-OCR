//! A small Word file writer. Arabic is stored the way Word itself does it: right-to-left
//! paragraphs, with every run marked by its direction.

mod parts;

use crate::book::Book;
use crate::Cut;
use alif_core::bidi::is_rtl;
use alif_core::flow::{plain, Block, Half, Inline, Kind, List, Mark, NoteMark, PictureLook, Style, TableLook};
use alif_core::flow::{Row, TableCell};
use alif_core::Align;
use anyhow::Result;
use std::fmt::Write as _;
use std::io::{Seek, Write};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

/// Word's units in a centimetre, for text and for pictures.
const TWIPS: f32 = 567.0;
const EMUS: f32 = 360_000.0;

/// A paragraph too small to see, for where Word needs one.
const TINY: &str = r#"<w:spacing w:before="0" w:after="0" w:line="20" w:lineRule="exact"/></w:pPr></w:p>"#;

const NEW_PAGE: &str = "<w:pageBreakBefore/>";

/// Writes a Word file.
pub(crate) fn write(book: &Book, cut: Cut, out: impl Write + Seek) -> Result<()> {
    let written = document(book);
    let mut zip = ZipWriter::new(out);
    let files = [
        ("[Content_Types].xml", parts::TYPES.to_owned()),
        ("_rels/.rels", parts::RELS.to_owned()),
        ("docProps/core.xml", parts::properties(book)),
        ("word/_rels/document.xml.rels", parts::links(written.pictures.len())),
        ("word/styles.xml", parts::styles(book)),
        ("word/settings.xml", parts::SETTINGS.to_owned()),
        ("word/numbering.xml", parts::numbering(&written.lists)),
        ("word/header1.xml", parts::header(&book.title)),
        ("word/footer1.xml", parts::FOOTER.to_owned()),
        ("word/footnotes.xml", written.notes),
        ("word/document.xml", written.body),
    ];
    for (name, content) in files {
        zip.start_file(name, SimpleFileOptions::default())?;
        zip.write_all(content.as_bytes())?;
    }
    for (n, picture) in written.pictures.iter().enumerate() {
        let packed = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        zip.start_file(format!("word/media/picture{}.jpg", n + 1), packed)?;
        zip.write_all(&cut(picture)?)?;
    }
    zip.finish()?.flush()?;
    Ok(())
}

/// The text of the book, its footnotes, pictures and lists.
fn document(book: &Book) -> Writer {
    const OPEN: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
"#;
    const SPACE: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;
    let (width, height) = book.look.paper.centimetres();
    let margin = book.look.paper.margin.clamp(0.0, 0.4 * width);
    let mut writer = Writer {
        body: format!("{OPEN}<w:document {SPACE}><w:body>"),
        notes: format!("{OPEN}<w:footnotes {SPACE}>{}", parts::SEPARATORS),
        count: 0,
        headings: 0,
        pictures: Vec::new(),
        lists: Vec::new(),
        new_page: false,
        room: (width - 2.0 * margin, height - 2.0 * margin),
        paper: width,
    };
    writer.front(book);
    if book.options.same_pages {
        for (n, (_, blocks)) in book.flow.clone().by_pages().iter().enumerate() {
            writer.new_page |= n > 0;
            writer.blocks(blocks);
        }
    } else {
        writer.blocks(&book.flow.content);
    }
    let paper = &book.look.paper;
    let running = paper.running && !book.title.trim().is_empty();
    let header = if running { r#"<w:headerReference w:type="default" r:id="rId5"/>"# } else { "" };
    let footer = if paper.numbers { r#"<w:footerReference w:type="default" r:id="rId6"/>"# } else { "" };
    let count = if paper.notes_by_page || book.options.same_pages { "eachPage" } else { "continuous" };
    let [w, h, m] = [width, height, margin].map(|cm| (cm * TWIPS) as u32);
    let edge = (m / 2).max(283);
    // The first page, often a title, has neither header nor number.
    let title = if book.options.title_page { "<w:titlePg/>" } else { "" };
    let _ = write!(
        writer.body,
        r#"<w:sectPr>{header}{footer}<w:footnotePr><w:numRestart w:val="{count}"/></w:footnotePr><w:pgSz w:w="{w}" w:h="{h}"/><w:pgMar w:top="{m}" w:right="{m}" w:bottom="{m}" w:left="{m}" w:header="{edge}" w:footer="{edge}" w:gutter="0"/>{title}<w:bidi/></w:sectPr></w:body></w:document>"#
    );
    writer.notes.push_str("</w:footnotes>");
    writer
}

struct Writer {
    body: String,
    notes: String,
    /// The notes and headings written so far.
    count: usize,
    headings: usize,
    pictures: Vec<PictureLook>,
    /// Whether each list is numbered.
    lists: Vec<List>,
    /// The next thing begins on a new page.
    new_page: bool,
    /// The width and height between the margins, in centimetres.
    room: (f32, f32),
    /// The width of the paper.
    paper: f32,
}

impl Writer {
    /// The title page and the table of contents.
    fn front(&mut self, book: &Book) {
        if book.options.title_page {
            let _ = write!(self.body, "{}</w:p>", titled("Title", &book.title));
            for line in book.details.lines() {
                let _ = write!(self.body, "{}</w:p>", titled("Subtitle", line));
            }
            self.new_page = true;
        }
        if !book.has_contents() {
            return;
        }
        let headings: Vec<_> = book.flow.headings().collect();
        let field = |kind| format!(r#"<w:r><w:fldChar w:fldCharType="{kind}"/></w:r>"#);
        let begin = r#"<w:r><w:fldChar w:fldCharType="begin" w:dirty="true"/></w:r>"#;
        for (n, (_, level, text)) in headings.iter().enumerate() {
            let extra = if n == 0 { self.break_here() } else { "" };
            let look = Kind::default();
            self.body.push_str(&opening(&look, right_to_left(text), Some(&format!("TOC{level}")), extra));
            if n == 0 {
                // Word fills in the numbers of the pages itself.
                let _ = write!(
                    self.body,
                    r#"{begin}<w:r><w:instrText xml:space="preserve"> TOC \o "1-3" \h \z \u </w:instrText></w:r>{}"#,
                    field("separate")
                );
            }
            let runs = text_runs(text, right_to_left(text), "");
            let _ = write!(self.body, r#"<w:hyperlink w:anchor="_Toc{}">{runs}</w:hyperlink>"#, n + 1);
            if n + 1 == headings.len() {
                self.body.push_str(&field("end"));
            }
            self.body.push_str("</w:p>");
        }
        self.new_page = true;
    }

    fn break_here(&mut self) -> &'static str {
        if std::mem::take(&mut self.new_page) {
            NEW_PAGE
        } else {
            ""
        }
    }

    /// Before a table, which cannot begin a page itself.
    fn break_before_table(&mut self) {
        if std::mem::take(&mut self.new_page) {
            let _ = write!(self.body, "<w:p><w:pPr>{NEW_PAGE}{TINY}");
        }
    }

    fn blocks(&mut self, blocks: &[Block]) {
        for (i, block) in blocks.iter().enumerate() {
            let before = i.checked_sub(1).map(|i| &blocks[i]);
            match block {
                Block::Paragraph { attrs, content } => {
                    if let Some(list) = attrs.list {
                        let goes_on =
                            matches!(before, Some(Block::Paragraph { attrs, .. }) if attrs.list == Some(list));
                        if !goes_on {
                            self.lists.push(list);
                        }
                    }
                    let first_note = attrs.style == Style::Note
                        && !matches!(before, Some(Block::Paragraph { attrs, .. }) if attrs.style == Style::Note);
                    self.paragraph(attrs, content, None, first_note);
                }
                Block::Verse { content, .. } => {
                    if !matches!(before, Some(Block::Verse { .. })) {
                        self.break_before_table();
                        let _ = write!(self.body, "{}", parts::verses(self.room.0));
                    }
                    self.verse(content);
                    if !matches!(blocks.get(i + 1), Some(Block::Verse { .. })) {
                        let _ = write!(self.body, "</w:tbl><w:p><w:pPr>{TINY}");
                    }
                }
                Block::Table { attrs, content } => {
                    self.break_before_table();
                    self.table(attrs, content);
                }
                Block::Picture { attrs } => self.picture(attrs),
                Block::PageBreak => self.new_page = true,
            }
        }
    }

    fn paragraph(&mut self, kind: &Kind, content: &[Inline], style: Option<&str>, first_note: bool) {
        let rtl = right_to_left(&plain(content));
        let mut extra = self.break_here().to_owned();
        if kind.list.is_some() {
            let _ = write!(extra, r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="{}"/></w:numPr>"#, self.lists.len());
        }
        if first_note {
            extra.push_str(r#"<w:pBdr><w:top w:val="single" w:sz="4" w:space="4" w:color="auto"/></w:pBdr>"#);
        }
        self.body.push_str(&opening(kind, rtl, style.or(style_name(kind.style)), &extra));
        let heading = kind.style.level().is_some() && !plain(content).trim().is_empty();
        if heading {
            self.headings += 1;
            let n = self.headings;
            let _ = write!(self.body, r#"<w:bookmarkStart w:id="{n}" w:name="_Toc{n}"/>"#);
        }
        self.line(content, rtl);
        if heading {
            let _ = write!(self.body, r#"<w:bookmarkEnd w:id="{}"/>"#, self.headings);
        }
        self.body.push_str("</w:p>");
    }

    fn line(&mut self, content: &[Inline], rtl: bool) {
        for inline in content {
            match inline {
                Inline::Text { text, marks } => self.body.push_str(&text_runs(text, rtl, &look(marks))),
                Inline::Break => self.body.push_str("<w:r><w:br/></w:r>"),
                Inline::Page { .. } => {}
                Inline::Note { attrs, content } => self.note(attrs, content),
            }
        }
    }

    fn picture(&mut self, look: &PictureLook) {
        self.pictures.push(look.clone());
        let n = self.pictures.len();
        let extra = self.break_here();
        // What screen readers say in its place, and nothing at all for decoration.
        let about = match &look.description {
            Some(d) if d.decoration => r#"><a:extLst xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:ext uri="{C183D7F6-B498-43B3-948B-1728B52AA6E4}"><adec:decorative xmlns:adec="http://schemas.microsoft.com/office/drawing/2017/decorative" val="1"/></a:ext></a:extLst></wp:docPr>"#.into(),
            Some(d) => format!(r#" descr="{}"/>"#, quoted(&d.text)),
            None => "/>".into(),
        };
        let shape = look.shape.max(0.001);
        // Its part of the paper, but never more than the room between the margins.
        let width = (look.width * self.paper).min(self.room.0).min(0.95 * self.room.1 / shape);
        let (w, h) = ((width * EMUS) as u32, (width * shape * EMUS) as u32);
        let _ = write!(
            self.body,
            r#"<w:p><w:pPr>{extra}<w:jc w:val="center"/></w:pPr><w:r><w:drawing><wp:inline xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{w}" cy="{h}"/><wp:docPr id="{n}" name="Picture {n}"{about}<a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:nvPicPr><pic:cNvPr id="{n}" name="picture{n}.jpg"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="picture{n}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{w}" cy="{h}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#
        );
    }

    fn table(&mut self, look: &TableLook, rows: &[Row]) {
        let cells = grid(rows);
        let cols = cells.iter().map(Vec::len).max().unwrap_or(0);
        if cols == 0 {
            return;
        }
        let room = self.room.0 * TWIPS;
        let part = |i: usize| match look.widths.len() == cols {
            true => look.widths[i],
            false => 1.0 / cols as f32,
        };
        let widths: Vec<u32> = (0..cols).map(|i| (part(i) * room) as u32).collect();
        let _ = write!(
            self.body,
            "<w:tbl><w:tblPr>{}{}",
            if look.rtl { "<w:bidiVisual/>" } else { "" },
            parts::table(look.header)
        );
        for w in &widths {
            let _ = write!(self.body, r#"<w:gridCol w:w="{w}"/>"#);
        }
        self.body.push_str("</w:tblGrid>");
        for (r, row) in cells.iter().enumerate() {
            // Word repeats it on every page, and screen readers say it with the cells below.
            let header = look.header && r < header_rows(rows);
            self.body.push_str(if header { "<w:tr><w:trPr><w:tblHeader/></w:trPr>" } else { "<w:tr>" });
            let mut col = 0;
            while col < cols {
                // A cell that goes on from a row above is written again, empty, in every row.
                let place = row.get(col).copied().flatten();
                let span = place.map_or(1, |p| p.cell.attrs.colspan.max(1) as usize).min(cols - col);
                let width: u32 = widths[col..col + span].iter().sum();
                let _ = write!(self.body, r#"<w:tc><w:tcPr><w:tcW w:w="{width}" w:type="dxa"/>"#);
                if span > 1 {
                    let _ = write!(self.body, r#"<w:gridSpan w:val="{span}"/>"#);
                }
                let first = place.is_none_or(|p| p.row == r);
                if place.is_some_and(|p| p.cell.attrs.rowspan > 1) {
                    self.body.push_str(if first { r#"<w:vMerge w:val="restart"/>"# } else { "<w:vMerge/>" });
                }
                self.body.push_str("</w:tcPr>");
                let inside = place.filter(|_| first).map_or(&[][..], |p| &p.cell.content);
                if inside.is_empty() {
                    self.body.push_str(r#"<w:p><w:pPr><w:pStyle w:val="TableText"/></w:pPr></w:p>"#);
                }
                for block in inside {
                    if let Block::Paragraph { attrs, content } = block {
                        self.paragraph(
                            &Kind { list: None, ..attrs.clone() },
                            content,
                            Some(if header { "TableHead" } else { "TableText" }),
                            false,
                        );
                    }
                }
                self.body.push_str("</w:tc>");
                col += span;
            }
            self.body.push_str("</w:tr>");
        }
        // Two tables without a paragraph between them would become one.
        let _ = write!(self.body, "</w:tbl><w:p><w:pPr>{TINY}");
    }

    fn verse(&mut self, halves: &[Half]) {
        let [half, gap] = parts::verse_widths(self.room.0);
        let part = |i: usize| halves.get(i).map_or(&[][..], |h| &h.content);
        self.body.push_str("<w:tr>");
        for (width, content) in [(half, part(0)), (gap, &[]), (half, part(1))] {
            let _ = write!(self.body, r#"<w:tc><w:tcPr><w:tcW w:w="{width}" w:type="dxa"/></w:tcPr>"#);
            self.paragraph(&Kind::default(), content, Some("Verse"), false);
            self.body.push_str("</w:tc>");
        }
        self.body.push_str("</w:tr>");
    }

    fn note(&mut self, mark: &NoteMark, content: &[Inline]) {
        self.count += 1;
        let id = self.count;
        let look = r#"<w:rPr><w:rStyle w:val="FootnoteReference"/><w:rtl/></w:rPr>"#;
        let (link, mark) = match &mark.mark {
            None => (format!(r#"<w:footnoteReference w:id="{id}"/>"#), "<w:footnoteRef/>".to_owned()),
            Some(mark) => {
                let mark = format!("<w:t>{}</w:t>", escape(mark));
                (format!(r#"<w:footnoteReference w:customMarkFollows="1" w:id="{id}"/>{mark}"#), mark)
            }
        };
        let _ = write!(self.body, "<w:r>{look}{link}</w:r>");
        let rtl = right_to_left(&plain(content));
        // The text of the note is written like any other, but into the notes.
        let body = std::mem::take(&mut self.body);
        self.line(content, rtl);
        let text = std::mem::replace(&mut self.body, body);
        let _ = write!(
            self.notes,
            r#"<w:footnote w:id="{id}">{}<w:r>{look}{mark}</w:r>{}{text}</w:p></w:footnote>"#,
            opening(&Kind::default(), rtl, Some("FootnoteText"), ""),
            text_runs(" ", rtl, "")
        );
    }
}

/// A cell and the row it begins in.
#[derive(Clone, Copy)]
struct Placed<'a> {
    row: usize,
    cell: &'a TableCell,
}

/// What stands in every place of a table. Cells over several rows or columns are there several times.
fn grid(rows: &[Row]) -> Vec<Vec<Option<Placed<'_>>>> {
    let mut grid: Vec<Vec<Option<Placed>>> = vec![Vec::new(); rows.len()];
    for (r, row) in rows.iter().enumerate() {
        let mut col = 0;
        for cell in &row.content {
            while grid[r].get(col).is_some_and(Option::is_some) {
                col += 1;
            }
            let (high, wide) = (cell.attrs.rowspan.max(1) as usize, cell.attrs.colspan.max(1) as usize);
            for line in grid.iter_mut().skip(r).take(high) {
                if line.len() < col + wide {
                    line.resize(col + wide, None);
                }
                line[col..col + wide].fill(Some(Placed { row: r, cell }));
            }
            col += wide;
        }
    }
    grid
}

pub(crate) fn right_to_left(text: &str) -> bool {
    is_rtl(text) || !text.contains(|c: char| c.is_alphabetic())
}

fn style_name(style: Style) -> Option<&'static str> {
    match style {
        Style::Body => None,
        Style::Heading1 => Some("Heading1"),
        Style::Heading2 => Some("Heading2"),
        Style::Heading3 => Some("Heading3"),
        Style::Quote => Some("Quote"),
        Style::Caption => Some("Caption"),
        Style::Note => Some("PageNote"),
    }
}

/// Starts a paragraph. Word wants these settings in exactly this order.
fn opening(kind: &Kind, rtl: bool, style: Option<&str>, extra: &str) -> String {
    let mut x = String::from("<w:p><w:pPr>");
    if let Some(style) = style {
        let _ = write!(x, r#"<w:pStyle w:val="{style}"/>"#);
    }
    x.push_str(extra);
    // The styles are right to left.
    x.push_str(if rtl { "<w:bidi/>" } else { r#"<w:bidi w:val="0"/>"# });
    if let Some(side) = kind.align.map(side) {
        let _ = write!(x, r#"<w:jc w:val="{side}"/>"#);
    }
    x.push_str("</w:pPr>");
    x
}

/// In a right-to-left paragraph Word calls the right side "left".
fn side(align: Align) -> &'static str {
    match align {
        Align::Start => "left",
        Align::Center => "center",
        Align::End => "right",
        Align::Justify => "both",
    }
}

/// A paragraph of the title page, begun and with its text.
fn titled(style: &str, text: &str) -> String {
    let rtl = right_to_left(text);
    opening(&Kind::default(), rtl, Some(style), "") + &text_runs(text, rtl, "")
}

/// What a person set for some words, in the order Word wants it.
fn look(marks: &[Mark]) -> String {
    let mut parts: Vec<(u8, String)> = marks
        .iter()
        .map(|mark| match mark {
            Mark::Font { attrs } => {
                let f = quoted(&attrs.font);
                (0, format!(r#"<w:rFonts w:ascii="{f}" w:hAnsi="{f}" w:cs="{f}"/>"#))
            }
            Mark::Bold => (1, "<w:b/><w:bCs/>".into()),
            Mark::Italic => (2, "<w:i/><w:iCs/>".into()),
            Mark::Color { attrs } => (3, format!(r#"<w:color w:val="{}"/>"#, color(&attrs.color))),
            Mark::Size { attrs } => (4, sizes(attrs.size)),
            Mark::Underline => (5, r#"<w:u w:val="single"/>"#.into()),
        })
        .collect();
    parts.sort_by_key(|p| p.0);
    parts.into_iter().map(|p| p.1).collect()
}

/// The size of the Arabic letters in points; Latin ones look as large when they are a little smaller.
fn sizes(points: f32) -> String {
    let half = (2.0 * points).round() as u32;
    let latin = (2.0 * points * 13.0 / 15.0).round() as u32;
    format!(r#"<w:sz w:val="{latin}"/><w:szCs w:val="{half}"/>"#)
}

/// `#9c2f22` as Word writes it. Anything else is the usual colour.
fn color(css: &str) -> String {
    match css.strip_prefix('#') {
        Some(hex) if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) => hex.to_uppercase(),
        _ => "auto".into(),
    }
}

pub(crate) fn quoted(text: &str) -> String {
    escape(text).replace('"', "&quot;")
}

fn text_runs(text: &str, rtl: bool, look: &str) -> String {
    let mut x = String::new();
    for (run_rtl, text) in runs(text, rtl) {
        let look = format!("{look}{}", if run_rtl { "<w:rtl/>" } else { "" });
        let look = if look.is_empty() { look } else { format!("<w:rPr>{look}</w:rPr>") };
        let _ = write!(x, r#"<w:r>{look}<w:t xml:space="preserve">{}</w:t></w:r>"#, escape(&text));
    }
    x
}

/// Cuts text into stretches of one direction. Spaces and marks between two stretches go with the
/// paragraph's own direction; numbers stay with the letters before them.
fn runs(text: &str, rtl: bool) -> Vec<(bool, String)> {
    let direction = |c: char| {
        if !c.is_alphabetic() {
            return None;
        }
        Some(!is_latin(c))
    };
    let mut out: Vec<(bool, String)> = Vec::new();
    let mut waiting = String::new();
    for c in text.chars() {
        match direction(c) {
            None => waiting.push(c),
            Some(d) => {
                let marks = std::mem::take(&mut waiting);
                match out.last_mut() {
                    Some((last, t)) if *last == d => t.push_str(&marks),
                    Some((last, t)) if *last == rtl => {
                        t.push_str(&marks);
                        out.push((d, String::new()));
                    }
                    Some(_) => out.push((d, marks)),
                    None if d == rtl => out.push((d, marks)),
                    None => {
                        if !marks.is_empty() {
                            out.push((rtl, marks));
                        }
                        out.push((d, String::new()));
                    }
                }
                out.last_mut().expect("just added").1.push(c);
            }
        }
    }
    if !waiting.is_empty() {
        match out.last_mut() {
            Some((last, t)) if *last == rtl => t.push_str(&waiting),
            _ => out.push((rtl, waiting)),
        }
    }
    out
}

/// Every letter that is not from a right-to-left script.
fn is_latin(c: char) -> bool {
    !matches!(c, '\u{590}'..='\u{8FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}')
}

/// How many rows the header of a table is high, which can have cells over several rows.
fn header_rows(rows: &[Row]) -> usize {
    let first = rows.first().map_or(&[][..], |r| &r.content);
    first.iter().map(|c| c.attrs.rowspan.max(1) as usize).max().unwrap_or(1)
}

pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            // Characters XML does not allow at all.
            '\0'..='\u{8}' | '\u{B}' | '\u{C}' | '\u{E}'..='\u{1F}' | '\u{FFFE}' | '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::book::tests::book;
    use alif_core::{BBox, Cell, Line, Page, Role};

    fn document(pages: &[Page]) -> Writer {
        super::document(&book(pages))
    }

    fn by_pages(pages: &[Page]) -> Writer {
        let mut book = book(pages);
        book.options.same_pages = true;
        super::document(&book)
    }

    pub fn page(lines: &[(Role, bool, &str)]) -> Page {
        let line = |&(role, starts_paragraph, text): &(Role, bool, &str)| Line {
            role,
            starts_paragraph,
            ..Line::new(BBox::new(0., 0., 1., 1.), text)
        };
        Page { index: 0, width: 1, height: 1, lines: lines.iter().map(line).collect() }
    }

    #[test]
    fn directions_are_marked() {
        let Writer { body: x, .. } =
            document(&[page(&[(Role::Body, true, "قال word ثم <قام> & جلس"), (Role::Body, true, "English only 12")])]);
        assert!(x.contains(r#"<w:bidi/></w:pPr><w:r><w:rPr><w:rtl/></w:rPr><w:t xml:space="preserve">قال </w:t></w:r><w:r><w:t xml:space="preserve">word</w:t></w:r>"#), "{x}");
        assert!(x.contains("&lt;قام&gt; &amp; جلس"));
        assert!(x.contains(
            r#"<w:p><w:pPr><w:bidi w:val="0"/></w:pPr><w:r><w:t xml:space="preserve">English only 12</w:t></w:r></w:p>"#
        ));
    }

    #[test]
    fn runs_lose_nothing() {
        for t in ["", "...", "(a) ب", "abc, «قال» 12 - x.", "١٢ كتاب 34 book!"] {
            for rtl in [true, false] {
                assert_eq!(runs(t, rtl).into_iter().map(|r| r.1).collect::<String>(), t);
            }
        }
    }

    #[test]
    fn empty_pages_and_control_characters_are_fine() {
        let Writer { body: x, .. } =
            by_pages(&[page(&[]), page(&[(Role::Body, true, "نص")]), page(&[(Role::Body, true, "a\u{1}b")])]);
        assert!(x.contains("ab") && x.contains("pageBreakBefore"));
    }

    /// A heading over two columns, a cell two rows high, and an empty cell.
    pub fn table_page() -> Page {
        let line = |x: f32, cell: [u16; 4], text: &str| Line {
            role: Role::Table,
            starts_paragraph: true,
            cell: Some(Cell { table: 0, row: cell[0], col: cell[1], rows: cell[2], cols: cell[3] }),
            ..Line::new(BBox::new(x, 0., x + 50., 10.), text)
        };
        let mut lines = page(&[(Role::Body, true, "قبل")]).lines;
        lines.push(line(0., [0, 0, 1, 2], "العنوان"));
        lines.push(line(50., [1, 0, 2, 1], "يمين"));
        lines.push(line(0., [1, 1, 1, 1], "يسار"));
        lines.push(line(0., [1, 1, 1, 1], "فقرة ثانية"));
        lines.push(line(0., [2, 1, 1, 1], ""));
        Page { index: 0, width: 100, height: 100, lines }
    }

    #[test]
    fn tables_keep_their_merged_and_empty_cells() {
        let Writer { body: x, .. } = document(&[table_page()]);
        assert_eq!(x.matches("<w:tr>").count(), 3, "{x}");
        assert_eq!(x.matches("<w:tc>").count(), 5);
        assert!(x.contains(r#"<w:tbl><w:tblPr><w:bidiVisual/><w:tblW"#));
        assert!(x.contains(r#"<w:gridSpan w:val="2"/></w:tcPr>"#));
        assert!(x.contains(r#"<w:vMerge w:val="restart"/></w:tcPr>"#) && x.contains("<w:vMerge/></w:tcPr>"));
        assert!(x.contains(r#"<w:gridCol w:w="4819"/><w:gridCol w:w="4819"/>"#));
        assert!(!x.contains("</w:tbl><w:sectPr>"));
    }

    #[test]
    fn blind_readers_are_told_of_pictures_and_header_rows() {
        let mut p = table_page();
        for (text, decoration) in [("امرأة \"تغسل\" & طفل", false), ("", true)] {
            let description = Some(alif_core::Description { text: text.into(), decoration });
            let place = BBox::new(0., 20., 50., 40.);
            p.lines.push(Line { role: Role::Figure, description, ..Line::new(place, "") });
        }
        let mut book = book(&[p]);
        let Block::Table { attrs, .. } = &mut book.flow.content[1] else { panic!() };
        attrs.header = true;
        let x = super::document(&book).body;
        assert!(x.contains(r#"name="Picture 1" descr="امرأة &quot;تغسل&quot; &amp; طفل"/>"#), "{x}");
        assert!(x.contains(
            r#"<adec:decorative xmlns:adec="http://schemas.microsoft.com/office/drawing/2017/decorative" val="1"/>"#
        ));
        assert_eq!((x.matches("<w:tblHeader/>").count(), x.matches(r#"w:val="TableHead""#).count()), (1, 1));
        assert!(x.contains(r#"<w:tblLook w:val="0020" w:firstRow="1""#));
    }

    #[test]
    fn pictures_are_cut_from_their_pages() {
        let mut second = page(&[(Role::Body, true, "نص"), (Role::Figure, true, "")]);
        (second.width, second.height) = (1000, 1400);
        second.lines[1].bbox = BBox::new(100., 200., 600., 450.);
        let pages = [page(&[(Role::Body, true, "أول")]), second];
        let mut file = std::io::Cursor::new(Vec::new());
        let cut = |p: &PictureLook| Ok(format!("{} {}", p.page, p.place.x1).into_bytes());
        let mut book = book(&pages);
        book.font = Some("Sakkal & \"Co\"".into());
        write(&book, &cut, &mut file).unwrap();
        let mut zip = zip::ZipArchive::new(file).unwrap();
        let mut read = |name: &str| std::io::read_to_string(zip.by_name(name).unwrap()).unwrap();
        assert_eq!(read("word/media/picture1.jpg"), "2 600");
        assert!(read("word/styles.xml").contains(r#"w:hAnsi="Times New Roman" w:cs="Sakkal &amp; &quot;Co&quot;"/>"#));
        assert!(read("word/_rels/document.xml.rels").contains(r#"Id="picture1""#));
        // Half as wide as the sheet, and half as tall as wide.
        assert!(read("word/document.xml").contains(r#"<wp:extent cx="3780000" cy="1890000"/>"#));
    }

    #[test]
    fn verses_and_notes() {
        let verse = [
            (Role::Verse, true, "أرى من فرندي"),
            (Role::Verse, false, "جودة الصقل١"),
            (Role::Footnote, true, "١ الفرند : جوهر"),
            (Role::Footnote, true, "٢ بلا موضع"),
        ];
        let Writer { body: x, .. } = document(&[page(&verse[..3])]);
        assert!(x.contains(r#"جودة الصقل</w:t></w:r><w:r><w:rPr><w:rStyle w:val="FootnoteReference"/><w:rtl/></w:rPr><w:footnoteReference w:id="1"/></w:r>"#), "{x}");
        // The second note has no place in the text, so the book's own numbers are kept.
        let Writer { body: x, notes, .. } = document(&[page(&verse), page(&verse[..2])]);
        assert_eq!((x.matches("<w:tbl>").count(), x.matches("</w:tbl>").count()), (2, 2));
        assert!(x.contains(r#"جودة الصقل</w:t></w:r><w:r><w:rPr><w:rStyle w:val="FootnoteReference"/><w:rtl/></w:rPr><w:footnoteReference w:customMarkFollows="1" w:id="1"/><w:t>١</w:t></w:r>"#), "{x}");
        assert!(notes.contains("الفرند : جوهر") && !x.contains("جوهر"));
        assert!(x.contains("٢ بلا موضع") && !notes.contains("بلا موضع"));
        // Word calls a file broken when a table is the last thing before the page settings.
        assert!(!x.contains("</w:tbl><w:sectPr>"));
    }
}
