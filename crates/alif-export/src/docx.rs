//! A small Word file writer. Arabic is stored the way Word itself does it: right-to-left
//! paragraphs, with every run marked by its direction.

use crate::Cut;
use alif_core::bidi::is_rtl;
use alif_core::table::{shape, Shape};
use alif_core::{link_notes, paragraphs, Align, Cell, Note, Page, PageText, Paragraph, Picture, Role};
use anyhow::Result;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{Seek, Write};
use std::ops::Range;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="jpg" ContentType="image/jpeg"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/word/settings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"/><Override PartName="/word/footnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"/></Types>"#;

const RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;

const DOCUMENT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings" Target="settings.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes" Target="footnotes.xml"/>"#;

const SETTINGS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:footnotePr><w:numRestart w:val="eachPage"/><w:footnote w:id="-1"/><w:footnote w:id="0"/></w:footnotePr><w:compat><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/></w:compat></w:settings>"#;

/// Word asks for these two: the line above the notes, and the one above a note that goes on.
const SEPARATORS: &str = r#"<w:footnote w:type="separator" w:id="-1"><w:p><w:pPr><w:bidi/><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr><w:r><w:separator/></w:r></w:p></w:footnote><w:footnote w:type="continuationSeparator" w:id="0"><w:p><w:pPr><w:bidi/><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr><w:r><w:continuationSeparator/></w:r></w:p></w:footnote>"#;

/// A table without lines: first half, a gap, second half.
const VERSES: &str = r#"<w:tbl><w:tblPr><w:bidiVisual/><w:tblW w:w="5000" w:type="pct"/><w:jc w:val="center"/><w:tblLayout w:type="fixed"/></w:tblPr><w:tblGrid><w:gridCol w:w="4600"/><w:gridCol w:w="438"/><w:gridCol w:w="4600"/></w:tblGrid>"#;

/// The settings of a table from the book, up to its columns.
const TABLE: &str = r#"<w:tblW w:w="5000" w:type="pct"/><w:tblBorders><w:top w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:left w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:bottom w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:right w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:insideH w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:insideV w:val="single" w:sz="4" w:space="0" w:color="auto"/></w:tblBorders><w:tblLayout w:type="fixed"/></w:tblPr><w:tblGrid>"#;

/// A paragraph too small to see, for where Word needs one.
const TINY: &str = r#"<w:spacing w:before="0" w:after="0" w:line="20" w:lineRule="exact"/></w:pPr></w:p>"#;

const STYLES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:cs="Times New Roman"/><w:sz w:val="26"/><w:szCs w:val="30"/><w:lang w:val="en-US" w:bidi="ar-SA"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="120" w:line="300" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>
<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>
<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:pPr><w:keepNext/><w:spacing w:before="240"/><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:bCs/><w:sz w:val="32"/><w:szCs w:val="36"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="PageNote"><w:name w:val="Page Note"/><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:after="40"/></w:pPr><w:rPr><w:sz w:val="20"/><w:szCs w:val="24"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="FootnoteText"><w:name w:val="footnote text"/><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:after="40"/></w:pPr><w:rPr><w:sz w:val="20"/><w:szCs w:val="24"/></w:rPr></w:style>
<w:style w:type="character" w:styleId="FootnoteReference"><w:name w:val="footnote reference"/><w:rPr><w:vertAlign w:val="superscript"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Verse"><w:name w:val="Verse"/><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:after="60"/></w:pPr></w:style>
<w:style w:type="paragraph" w:styleId="TableText"><w:name w:val="Table Text"/><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:after="0"/></w:pPr></w:style>
<w:style w:type="paragraph" w:styleId="Caption"><w:name w:val="caption"/><w:basedOn w:val="Normal"/><w:pPr><w:jc w:val="center"/></w:pPr><w:rPr><w:sz w:val="22"/><w:szCs w:val="26"/></w:rPr></w:style>
</w:styles>"#;

/// Sizes in Word's units, 914,400 to an inch: a sheet of A4, and the most a picture can take of it.
const SHEET: f32 = 7_560_310.0;
const WIDEST: f32 = 6_120_130.0;
const TALLEST: f32 = 8_800_000.0;

/// Writes a Word file with one Word page for each book page.
pub fn write(pages: &[Page], font: Option<&str>, cut: Cut, out: impl Write + Seek) -> Result<()> {
    let mut zip = ZipWriter::new(out);
    let Book { body: document, notes: footnotes, pictures, .. } = document(pages);
    let mut links = DOCUMENT_RELS.to_owned();
    for n in 1..=pictures.len() {
        let _ = write!(
            links,
            r#"<Relationship Id="picture{n}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/picture{n}.jpg"/>"#
        );
    }
    links.push_str("</Relationships>");
    let styles = match font {
        Some(font) => STYLES.replacen(
            r#"w:cs="Times New Roman""#,
            &format!(r#"w:cs="{}""#, escape(font).replace('"', "&quot;")),
            1,
        ),
        None => STYLES.to_owned(),
    };
    let files = [
        ("[Content_Types].xml", TYPES),
        ("_rels/.rels", RELS),
        ("word/_rels/document.xml.rels", &links),
        ("word/styles.xml", &styles),
        ("word/settings.xml", SETTINGS),
        ("word/footnotes.xml", &footnotes),
        ("word/document.xml", &document),
    ];
    for (name, content) in files {
        zip.start_file(name, SimpleFileOptions::default())?;
        zip.write_all(content.as_bytes())?;
    }
    for (n, (page, picture)) in pictures.iter().enumerate() {
        let packed = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        zip.start_file(format!("word/media/picture{}.jpg", n + 1), packed)?;
        zip.write_all(&cut(*page, picture)?)?;
    }
    zip.finish()?.flush()?;
    Ok(())
}

/// The text of the book, its footnotes and its pictures.
fn document(pages: &[Page]) -> Book {
    const OPEN: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
"#;
    const SPACE: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;
    let mut book = Book {
        body: format!("{OPEN}<w:document {SPACE}><w:body>"),
        notes: format!("{OPEN}<w:footnotes {SPACE}>{SEPARATORS}"),
        count: 0,
        numbered: true,
        pictures: Vec::new(),
    };
    for (n, page) in pages.iter().enumerate() {
        book.page(page, n);
    }
    book.body.push_str(r#"<w:sectPr><w:footnotePr><w:numRestart w:val="eachPage"/></w:footnotePr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1134" w:right="1134" w:bottom="1134" w:left="1134" w:header="567" w:footer="567" w:gutter="0"/><w:bidi/></w:sectPr></w:body></w:document>"#);
    book.notes.push_str("</w:footnotes>");
    book
}

struct Book {
    body: String,
    notes: String,
    count: usize,
    /// Whether Word numbers the notes of this page itself.
    numbered: bool,
    /// The page of each picture, and the picture.
    pictures: Vec<(usize, Picture)>,
}

impl Book {
    fn page(&mut self, page: &Page, number: usize) {
        let mut new_page = number > 0;
        let text = link_notes(paragraphs(page));
        // Word's own numbers are used unless they could clash with a note that is still plain
        // text, or the book marks its notes with stars. Then the book's marks are kept.
        self.numbered = text.notes.iter().all(|n| !n.mark.contains('*')) && text.untied().is_empty();
        if text.paragraphs.is_empty() {
            let _ =
                write!(self.body, "<w:p>{}</w:p>", if new_page { "<w:pPr><w:pageBreakBefore/></w:pPr>" } else { "" });
        }
        let (mut in_notes, mut in_verses) = (false, false);
        for (i, p) in text.paragraphs.iter().enumerate() {
            if let Some(cell) = p.cell {
                // The first paragraph of a table writes it whole.
                if i == 0 || text.paragraphs[i - 1].cell.is_none_or(|c| c.table != cell.table) {
                    if std::mem::take(&mut in_verses) {
                        let _ = write!(self.body, "</w:tbl><w:p><w:pPr>{TINY}");
                    }
                    if std::mem::take(&mut new_page) {
                        let _ = write!(self.body, "<w:p><w:pPr><w:pageBreakBefore/>{TINY}");
                    }
                    self.table(&text, i, &shape(&page.lines, cell.table));
                }
                continue;
            }
            let notes: Vec<&Note> = text.notes.iter().filter(|n| n.paragraph == i).collect();
            let halves = p.text.split_once('\t').filter(|_| p.role == Role::Verse);
            if in_verses && halves.is_none() {
                self.body.push_str("</w:tbl>");
                in_verses = false;
            }
            if let Some((first, _)) = halves {
                if !std::mem::replace(&mut in_verses, true) {
                    if std::mem::take(&mut new_page) {
                        let _ = write!(self.body, "<w:p><w:pPr><w:pageBreakBefore/>{TINY}");
                    }
                    self.body.push_str(VERSES);
                }
                self.verse(p, first.len(), &notes);
                continue;
            }
            let mut extra = String::new();
            if std::mem::take(&mut new_page) {
                extra.push_str("<w:pageBreakBefore/>");
            }
            if let Some(picture) = p.picture {
                self.pictures.push((number, picture));
                self.picture(&extra, picture.place.width() / page.width as f32, picture.shape());
                continue;
            }
            if p.role == Role::Footnote && !std::mem::replace(&mut in_notes, true) {
                extra.push_str(r#"<w:pBdr><w:top w:val="single" w:sz="4" w:space="4" w:color="auto"/></w:pBdr>"#);
            }
            self.body.push_str(&opening(p, style(p.role), &extra));
            self.pieces(p, 0..p.text.len(), &notes);
            self.body.push_str("</w:p>");
        }
        if in_verses {
            let _ = write!(self.body, "</w:tbl><w:p><w:pPr>{TINY}");
        }
    }

    /// Writes the last picture of the list. `part` is how much of the width of the page it takes.
    fn picture(&mut self, extra: &str, part: f32, shape: f32) {
        let n = self.pictures.len();
        let width = (part * SHEET).min(WIDEST).min(TALLEST / shape);
        let (w, h) = (width as u32, (width * shape) as u32);
        let _ = write!(
            self.body,
            r#"<w:p><w:pPr>{extra}<w:jc w:val="center"/></w:pPr><w:r><w:drawing><wp:inline xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{w}" cy="{h}"/><wp:docPr id="{n}" name="Picture {n}"/><a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:nvPicPr><pic:cNvPr id="{n}" name="picture{n}.jpg"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" r:embed="picture{n}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{w}" cy="{h}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#
        );
    }

    /// Writes the table that begins with paragraph `from`.
    fn table(&mut self, text: &PageText, from: usize, shape: &Shape) {
        const WIDTH: f32 = 9638.0;
        let table = text.paragraphs[from].cell.map(|c| c.table);
        let mut cells: BTreeMap<(u16, u16), (Cell, Vec<usize>)> = BTreeMap::new();
        for (i, p) in text.paragraphs.iter().enumerate().skip(from) {
            match p.cell.filter(|c| Some(c.table) == table) {
                Some(c) => cells.entry((c.row, c.col)).or_insert((c, Vec::new())).1.push(i),
                None => break,
            }
        }
        let widths: Vec<u32> = shape.widths.iter().map(|w| (w * WIDTH) as u32).collect();
        let _ = write!(self.body, "<w:tbl><w:tblPr>{}{TABLE}", if shape.rtl { "<w:bidiVisual/>" } else { "" });
        for w in &widths {
            let _ = write!(self.body, r#"<w:gridCol w:w="{w}"/>"#);
        }
        self.body.push_str("</w:tblGrid>");
        for row in 0..shape.rows {
            self.body.push_str("<w:tr>");
            let mut col = 0;
            while (col as usize) < widths.len() {
                // A cell that goes on from a row above is written again, empty, in every row.
                let covers = |c: &Cell| c.col == col && c.row <= row && row < c.row + c.rows;
                let (cell, inside) =
                    cells.values().find(|(c, _)| covers(c)).map_or((None, &[][..]), |(c, i)| (Some(*c), i));
                let cols = cell.map_or(1, |c| c.cols.max(1));
                let width: u32 = widths.iter().skip(col as usize).take(cols as usize).sum();
                let _ = write!(self.body, r#"<w:tc><w:tcPr><w:tcW w:w="{width}" w:type="dxa"/>"#);
                if cols > 1 {
                    let _ = write!(self.body, r#"<w:gridSpan w:val="{cols}"/>"#);
                }
                let first = cell.is_none_or(|c| c.row == row);
                if cell.is_some_and(|c| c.rows > 1) {
                    self.body.push_str(if first { r#"<w:vMerge w:val="restart"/>"# } else { "<w:vMerge/>" });
                }
                self.body.push_str("</w:tcPr>");
                if !first || inside.is_empty() {
                    self.body.push_str(r#"<w:p><w:pPr><w:pStyle w:val="TableText"/></w:pPr></w:p>"#);
                }
                for &i in inside.iter().filter(|_| first) {
                    let p = &text.paragraphs[i];
                    let notes: Vec<&Note> = text.notes.iter().filter(|n| n.paragraph == i).collect();
                    self.body.push_str(&opening(p, Some("TableText"), ""));
                    self.pieces(p, 0..p.text.len(), &notes);
                    self.body.push_str("</w:p>");
                }
                self.body.push_str("</w:tc>");
                col += cols;
            }
            self.body.push_str("</w:tr>");
        }
        // Two tables without a paragraph between them would become one.
        let _ = write!(self.body, "</w:tbl><w:p><w:pPr>{TINY}");
    }

    fn verse(&mut self, p: &Paragraph, half: usize, notes: &[&Note]) {
        self.body.push_str("<w:tr>");
        for (k, part) in [0..half, half..half, half + 1..p.text.len()].into_iter().enumerate() {
            let width = if k == 1 { 438 } else { 4600 };
            let _ = write!(self.body, r#"<w:tc><w:tcPr><w:tcW w:w="{width}" w:type="dxa"/></w:tcPr>"#);
            self.body.push_str(&opening(p, Some("Verse"), ""));
            self.pieces(p, part, notes);
            self.body.push_str("</w:p></w:tc>");
        }
        self.body.push_str("</w:tr>");
    }

    /// Writes a part of a paragraph, with the marks of its notes turned into real ones.
    fn pieces(&mut self, p: &Paragraph, part: Range<usize>, notes: &[&Note]) {
        let rtl = right_to_left(&p.text);
        let mut from = part.start;
        for note in notes.iter().filter(|n| part.start <= n.place.start && n.place.end <= part.end) {
            self.body.push_str(&text_runs(&p.text[from..note.place.start], rtl, p.bold));
            self.note(note);
            from = note.place.end;
        }
        self.body.push_str(&text_runs(&p.text[from..part.end], rtl, p.bold));
    }

    fn note(&mut self, note: &Note) {
        self.count += 1;
        let id = self.count;
        let look = r#"<w:rPr><w:rStyle w:val="FootnoteReference"/><w:rtl/></w:rPr>"#;
        let mark = escape(&note.mark);
        let (link, mark) = if self.numbered {
            (format!(r#"<w:footnoteReference w:id="{id}"/>"#), "<w:footnoteRef/>".to_owned())
        } else {
            let mark = format!("<w:t>{mark}</w:t>");
            (format!(r#"<w:footnoteReference w:customMarkFollows="1" w:id="{id}"/>{mark}"#), mark)
        };
        let _ = write!(self.body, "<w:r>{look}{link}</w:r>");
        let _ = write!(self.notes, r#"<w:footnote w:id="{id}">"#);
        for (k, p) in note.text.iter().enumerate() {
            self.notes.push_str(&opening(p, Some("FootnoteText"), ""));
            let rtl = right_to_left(&p.text);
            if k == 0 {
                let _ = write!(self.notes, r#"<w:r>{look}{mark}</w:r>{}"#, text_runs(" ", rtl, false));
            }
            self.notes.push_str(&text_runs(&p.text, rtl, p.bold));
            self.notes.push_str("</w:p>");
        }
        self.notes.push_str("</w:footnote>");
    }
}

pub(crate) fn right_to_left(text: &str) -> bool {
    is_rtl(text) || !text.contains(|c: char| c.is_alphabetic())
}

fn style(role: Role) -> Option<&'static str> {
    match role {
        Role::Heading => Some("Heading1"),
        Role::Footnote => Some("PageNote"),
        Role::Caption => Some("Caption"),
        Role::Verse => Some("Verse"),
        _ => None,
    }
}

/// Starts a paragraph. Word wants these settings in exactly this order.
fn opening(p: &Paragraph, style: Option<&str>, extra: &str) -> String {
    let mut x = String::from("<w:p><w:pPr>");
    if let Some(style) = style {
        let _ = write!(x, r#"<w:pStyle w:val="{style}"/>"#);
    }
    x.push_str(extra);
    if right_to_left(&p.text) {
        x.push_str("<w:bidi/>");
    }
    // In a right-to-left paragraph Word calls the right side "left".
    let side = match p.align {
        Some(Align::Start) => Some("left"),
        Some(Align::Center) => Some("center"),
        Some(Align::End) => Some("right"),
        Some(Align::Justify) => Some("both"),
        None if matches!(p.role, Role::Body | Role::Footnote) => Some("both"),
        None => None,
    };
    if let Some(side) = side {
        let _ = write!(x, r#"<w:jc w:val="{side}"/>"#);
    }
    x.push_str("</w:pPr>");
    x
}

fn text_runs(text: &str, rtl: bool, bold: bool) -> String {
    let mut x = String::new();
    let bold = if bold { "<w:b/><w:bCs/>" } else { "" };
    for (run_rtl, text) in runs(text, rtl) {
        let look = format!("{bold}{}", if run_rtl { "<w:rtl/>" } else { "" });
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
    use alif_core::{BBox, Line};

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
        let Book { body: x, .. } =
            document(&[page(&[(Role::Body, true, "قال word ثم <قام> & جلس"), (Role::Body, true, "English only 12")])]);
        assert!(x.contains(r#"<w:bidi/><w:jc w:val="both"/></w:pPr><w:r><w:rPr><w:rtl/></w:rPr><w:t xml:space="preserve">قال </w:t></w:r><w:r><w:t xml:space="preserve">word</w:t></w:r>"#), "{x}");
        assert!(x.contains("&lt;قام&gt; &amp; جلس"));
        assert!(x.contains(r#"<w:p><w:pPr><w:jc w:val="both"/></w:pPr><w:r><w:t xml:space="preserve">English only 12</w:t></w:r></w:p>"#));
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
        let Book { body: x, .. } = document(&[page(&[]), page(&[(Role::Body, true, "a\u{1}b")])]);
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
        let Book { body: x, .. } = document(&[table_page()]);
        assert_eq!(x.matches("<w:tr>").count(), 3, "{x}");
        assert_eq!(x.matches("<w:tc>").count(), 5);
        assert!(x.contains(r#"<w:tbl><w:tblPr><w:bidiVisual/><w:tblW"#));
        assert!(x.contains(r#"<w:gridSpan w:val="2"/></w:tcPr>"#));
        assert!(x.contains(r#"<w:vMerge w:val="restart"/></w:tcPr>"#) && x.contains("<w:vMerge/></w:tcPr>"));
        assert!(x.contains(r#"<w:gridCol w:w="4819"/><w:gridCol w:w="4819"/>"#));
        assert!(!x.contains("</w:tbl><w:sectPr>"));
    }

    #[test]
    fn pictures_are_cut_from_their_pages() {
        let mut second = page(&[(Role::Body, true, "نص"), (Role::Figure, true, "")]);
        (second.width, second.height) = (1000, 1400);
        second.lines[1].bbox = BBox::new(100., 200., 600., 450.);
        let pages = [page(&[(Role::Body, true, "أول")]), second];
        let mut file = std::io::Cursor::new(Vec::new());
        let cut = |page: usize, p: &Picture| Ok(format!("{page} {}", p.place.x1).into_bytes());
        write(&pages, Some("Sakkal & \"Co\""), &cut, &mut file).unwrap();
        let mut zip = zip::ZipArchive::new(file).unwrap();
        let mut read = |name: &str| std::io::read_to_string(zip.by_name(name).unwrap()).unwrap();
        assert_eq!(read("word/media/picture1.jpg"), "1 600");
        assert!(read("word/styles.xml").contains(r#"w:hAnsi="Times New Roman" w:cs="Sakkal &amp; &quot;Co&quot;"/>"#));
        assert!(read("word/_rels/document.xml.rels").contains(r#"Id="picture1""#));
        // Half as wide as the sheet, and half as tall as wide.
        assert!(read("word/document.xml").contains(r#"<wp:extent cx="3780155" cy="1890077"/>"#));
    }

    #[test]
    fn verses_and_notes() {
        let verse = [
            (Role::Verse, true, "أرى من فرندي"),
            (Role::Verse, false, "جودة الصقل١"),
            (Role::Footnote, true, "١ الفرند : جوهر"),
            (Role::Footnote, true, "٢ بلا موضع"),
        ];
        let Book { body: x, .. } = document(&[page(&verse[..3])]);
        assert!(x.contains(r#"جودة الصقل</w:t></w:r><w:r><w:rPr><w:rStyle w:val="FootnoteReference"/><w:rtl/></w:rPr><w:footnoteReference w:id="1"/></w:r>"#), "{x}");
        // The second note has no place in the text, so the book's own numbers are kept.
        let Book { body: x, notes, .. } = document(&[page(&verse), page(&verse[..2])]);
        assert_eq!((x.matches("<w:tbl>").count(), x.matches("</w:tbl>").count()), (2, 2));
        assert!(x.contains(r#"جودة الصقل</w:t></w:r><w:r><w:rPr><w:rStyle w:val="FootnoteReference"/><w:rtl/></w:rPr><w:footnoteReference w:customMarkFollows="1" w:id="1"/><w:t>١</w:t></w:r>"#), "{x}");
        assert!(notes.contains("الفرند : جوهر") && !x.contains("جوهر"));
        assert!(x.contains("٢ بلا موضع") && !notes.contains("بلا موضع"));
        // Word calls a file broken when a table is the last thing before the page settings.
        assert!(!x.contains("</w:tbl><w:sectPr>"));
    }
}
