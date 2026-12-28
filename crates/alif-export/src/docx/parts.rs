//! The files of a Word file beside the text itself.

use super::{color, escape, quoted, right_to_left, side, sizes, text_runs, TWIPS};
use crate::book::Book;
use alif_core::flow::{List, StyleLook};
use alif_core::Tongue;
use std::fmt::Write as _;

pub const TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="jpg" ContentType="image/jpeg"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/word/settings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"/><Override PartName="/word/footnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"/><Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/><Override PartName="/word/header1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"/><Override PartName="/word/footer1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"/></Types>"#;

pub const RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/></Relationships>"#;

pub const SETTINGS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:footnotePr><w:footnote w:id="-1"/><w:footnote w:id="0"/></w:footnotePr><w:compat><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/></w:compat></w:settings>"#;

/// Word asks for these two: the line above the notes, and the one above a note that goes on.
pub const SEPARATORS: &str = r#"<w:footnote w:type="separator" w:id="-1"><w:p><w:pPr><w:bidi/><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr><w:r><w:separator/></w:r></w:p></w:footnote><w:footnote w:type="continuationSeparator" w:id="0"><w:p><w:pPr><w:bidi/><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr><w:r><w:continuationSeparator/></w:r></w:p></w:footnote>"#;

/// The settings of a table from the book, up to its columns.
const TABLE: &str = r#"<w:tblW w:w="5000" w:type="pct"/><w:tblBorders><w:top w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:left w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:bottom w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:right w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:insideH w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:insideV w:val="single" w:sz="4" w:space="0" w:color="auto"/></w:tblBorders><w:tblLayout w:type="fixed"/>"#;

/// The look of a table, up to the widths of its columns.
pub fn table(header: bool) -> String {
    let first = if header {
        r#"<w:tblLook w:val="0020" w:firstRow="1" w:lastRow="0" w:firstColumn="0" w:lastColumn="0" w:noHBand="0" w:noVBand="0"/>"#
    } else {
        ""
    };
    format!("{TABLE}{first}</w:tblPr><w:tblGrid>")
}

pub const FOOTER: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:ftr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:p><w:pPr><w:pStyle w:val="Edge"/></w:pPr><w:r><w:rPr><w:rtl/></w:rPr><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:rPr><w:rtl/></w:rPr><w:instrText xml:space="preserve"> PAGE </w:instrText></w:r><w:r><w:rPr><w:rtl/></w:rPr><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:rPr><w:rtl/></w:rPr><w:t>1</w:t></w:r><w:r><w:rPr><w:rtl/></w:rPr><w:fldChar w:fldCharType="end"/></w:r></w:p></w:ftr>"#;

pub fn header(title: &str) -> String {
    let runs = text_runs(title.trim(), right_to_left(title), "");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:p><w:pPr><w:pStyle w:val="Edge"/></w:pPr>{runs}</w:p></w:hdr>"#
    )
}

pub fn links(pictures: usize) -> String {
    const KIND: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";
    let mut x = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#
        .to_owned();
    let names = ["styles", "settings", "footnotes", "numbering", "header", "footer"];
    for (n, name) in names.iter().enumerate() {
        let file = if n < 4 { format!("{name}.xml") } else { format!("{name}1.xml") };
        let _ = write!(x, r#"<Relationship Id="rId{}" Type="{KIND}{name}" Target="{file}"/>"#, n + 1);
    }
    for n in 1..=pictures {
        let _ = write!(x, r#"<Relationship Id="picture{n}" Type="{KIND}image" Target="media/picture{n}.jpg"/>"#);
    }
    x + "</Relationships>"
}

pub fn properties(book: &Book) -> String {
    let (title, author) = (escape(book.title.trim()), escape(book.details.author.trim()));
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>{title}</dc:title><dc:creator>{author}</dc:creator></cp:coreProperties>"#
    )
}

/// Every list has its own numbers, so each one begins with 1.
pub fn numbering(lists: &[List]) -> String {
    let mut x = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#
        .to_owned();
    for (id, kind, sign) in [(0, "bullet", "•"), (1, "decimal", "%1.")] {
        let _ = write!(
            x,
            r#"<w:abstractNum w:abstractNumId="{id}"><w:multiLevelType w:val="singleLevel"/><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="{kind}"/><w:lvlText w:val="{sign}"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="567" w:hanging="397"/></w:pPr></w:lvl></w:abstractNum>"#
        );
    }
    for (n, list) in lists.iter().enumerate() {
        let (n, kind) = (n + 1, (*list == List::Number) as u8);
        let _ = write!(
            x,
            r#"<w:num w:numId="{n}"><w:abstractNumId w:val="{kind}"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="1"/></w:lvlOverride></w:num>"#
        );
    }
    x + "</w:numbering>"
}

/// The widths of half a verse and of the gap in the middle, for the room in centimetres.
pub fn verse_widths(room: f32) -> [u32; 2] {
    let gap = 438;
    [((room * TWIPS) as u32).saturating_sub(gap) / 2, gap]
}

/// A table without lines: first half, a gap, second half.
pub fn verses(room: f32) -> String {
    let [half, gap] = verse_widths(room);
    format!(
        r#"<w:tbl><w:tblPr><w:bidiVisual/><w:tblW w:w="5000" w:type="pct"/><w:jc w:val="center"/><w:tblLayout w:type="fixed"/></w:tblPr><w:tblGrid><w:gridCol w:w="{half}"/><w:gridCol w:w="{gap}"/><w:gridCol w:w="{half}"/></w:tblGrid>"#
    )
}

pub fn styles(book: &Book) -> String {
    let styles = &book.look.styles;
    let font = styles.body.font.as_deref().or(book.font.as_deref()).unwrap_or("Times New Roman");
    let latin = if book.tongue == Tongue::French { "fr-FR" } else { "en-US" };
    let rtl = if book.tongue == Tongue::Persian { "fa-IR" } else { "ar-SA" };
    let mut x = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:cs="{}"/><w:lang w:val="{latin}" w:bidi="{rtl}"/></w:rPr></w:rPrDefault><w:pPrDefault/></w:docDefaults>
"#,
        quoted(font)
    );
    let mut style = |id: &str, name: &str, look: &StyleLook, more: &str| {
        let (first, parent) = match id {
            "Normal" => (r#" w:default="1""#, ""),
            _ => ("", r#"<w:basedOn w:val="Normal"/>"#),
        };
        let mut words = String::new();
        if let Some(font) = &look.font {
            let _ = write!(words, r#"<w:rFonts w:cs="{}"/>"#, quoted(font));
        }
        for (on, tags) in [(look.bold, "<w:b/><w:bCs/>"), (look.italic, "<w:i/><w:iCs/>")] {
            words.push_str(if on { tags } else { "" });
        }
        let _ = write!(words, r#"<w:color w:val="{}"/>"#, look.color.as_deref().map_or("auto".into(), color));
        words.push_str(&sizes(look.size));
        // Word wants what is in `more` around the spacing in this order.
        let (keep, level) = more.split_once('|').unwrap_or((more, ""));
        let before = match id {
            "Title" => 3600,
            _ if id.starts_with("Heading") => 240,
            _ => 0,
        };
        let _ = writeln!(
            x,
            r#"<w:style w:type="paragraph"{first} w:styleId="{id}"><w:name w:val="{name}"/>{parent}<w:pPr>{keep}<w:bidi/><w:spacing w:before="{before}" w:after="{}" w:line="{}" w:lineRule="auto"/><w:jc w:val="{}"/>{level}</w:pPr><w:rPr>{words}</w:rPr></w:style>"#,
            (look.after * 20.0) as u32,
            (look.gap * 240.0) as u32,
            side(look.align)
        );
    };
    let body = &styles.body;
    style("Normal", "Normal", body, "");
    for (n, look) in [&styles.heading1, &styles.heading2, &styles.heading3].into_iter().enumerate() {
        let level = format!(r#"<w:keepNext/>|<w:outlineLvl w:val="{n}"/>"#);
        style(&format!("Heading{}", n + 1), &format!("heading {}", n + 1), look, &level);
        let entry = StyleLook { after: 3.0, align: alif_core::Align::Start, ..body.clone() };
        let place = format!(r#"<w:tabs><w:tab w:val="right" w:leader="dot" w:pos="{}"/></w:tabs>"#, room(book));
        style(&format!("TOC{}", n + 1), &format!("toc {}", n + 1), &entry, &place);
    }
    style("Quote", "Quote", &styles.quote, "");
    style("Verse", "Verse", &styles.verse, "");
    style("Caption", "caption", &styles.caption, "");
    style("PageNote", "Page Note", &styles.note, "");
    style("FootnoteText", "footnote text", &styles.note, "");
    let cell = StyleLook { after: 0.0, align: alif_core::Align::Start, ..body.clone() };
    style("TableText", "Table Text", &cell, "");
    style("TableHead", "Table Head", &StyleLook { bold: true, ..cell.clone() }, "");
    let edge = StyleLook { size: 11.0, after: 0.0, align: alif_core::Align::Center, ..body.clone() };
    style("Edge", "Edge", &edge, "");
    let title = StyleLook { size: 30.0, after: 24.0, align: alif_core::Align::Center, ..styles.heading1.clone() };
    style("Title", "Title", &title, "");
    style("Subtitle", "Subtitle", &StyleLook { size: 18.0, bold: false, after: 12.0, ..title }, "");
    x.push_str(r#"<w:style w:type="character" w:styleId="FootnoteReference"><w:name w:val="footnote reference"/><w:rPr><w:vertAlign w:val="superscript"/></w:rPr></w:style>
</w:styles>"#);
    x
}

/// The width between the margins.
fn room(book: &Book) -> u32 {
    let paper = &book.look.paper;
    ((paper.centimetres().0 - 2.0 * paper.margin).max(1.0) * TWIPS) as u32
}
