//! A book for phones and e-readers. The text flows from page to page, and footnotes open where they are.

use crate::docx::{escape, right_to_left};
use crate::Cut;
use alif_core::table::shape;
use alif_core::{link_notes, paragraphs, Align, Note, Page, Paragraph, Picture, Role};
use anyhow::Result;
use std::fmt::Write as _;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{Seek, Write};
use std::ops::Range;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const CONTAINER: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#;

const LOOK: &str = "body { line-height: 1.7; }
p { margin: 0 0 0.5em; text-align: justify; }
h2 { font-size: 1.3em; line-height: 1.4; }
.caption, .center { text-align: center; }
.start { text-align: start; }
.end { text-align: end; }
.bold { font-weight: bold; }
.verse { display: table; width: 100%; table-layout: fixed; margin: 0; }
.verse span { display: table-cell; padding: 0 0.5em; text-align: center; }
table { width: 100%; border-collapse: collapse; margin: 0 0 0.7em; }
td { border: 1px solid; padding: 0.2em 0.5em; vertical-align: top; }
td p { margin: 0; text-align: start; }
.note, aside { font-size: 0.85em; }
aside { margin-top: 0.5em; }
sup { line-height: 0; }
";

/// A part of the book is cut at the first heading after this many bytes, since e-readers slow down in
/// long files.
const LONG_PART: usize = 60_000;

struct Part {
    title: String,
    body: String,
    notes: String,
}

pub fn write(title: &str, pages: &[Page], font: Option<&str>, cut: Cut, out: impl Write + Seek) -> Result<()> {
    let (parts, pictures) = parts(title, pages);
    let mut zip = ZipWriter::new(out);
    // E-readers look for this file first, and not compressed.
    zip.start_file("mimetype", SimpleFileOptions::default().compression_method(CompressionMethod::Stored))?;
    zip.write_all(b"application/epub+zip")?;
    let mut put = |name: &str, content: &str| -> Result<()> {
        zip.start_file(name, SimpleFileOptions::default())?;
        Ok(zip.write_all(content.as_bytes())?)
    };
    put("META-INF/container.xml", CONTAINER)?;
    // Only devices that have the font show it.
    let named = font.map(|f| f.replace(['"', '\\'], ""));
    let font = named.map_or(String::new(), |f| format!("body {{ font-family: \"{f}\", serif; }}\n"));
    put("OEBPS/look.css", &format!("{LOOK}{font}"))?;
    let rtl = parts.iter().filter(|p| right_to_left(&p.body_text())).count() * 2 >= parts.len();
    let (direction, language) = if rtl { ("rtl", "ar") } else { ("ltr", "en") };
    let (mut files, mut order, mut contents) = (String::new(), String::new(), String::new());
    for (n, part) in parts.iter().enumerate() {
        let n = n + 1;
        let notes = &part.notes;
        let body = format!("{}{notes}", part.body);
        put(&format!("OEBPS/part{n}.xhtml"), &page(&part.title, &body, direction, language))?;
        let _ = write!(files, r#"<item id="p{n}" href="part{n}.xhtml" media-type="application/xhtml+xml"/>"#);
        let _ = write!(order, r#"<itemref idref="p{n}"/>"#);
        let _ = write!(contents, r#"<li><a href="part{n}.xhtml">{}</a></li>"#, escape(&part.title));
    }
    for n in 1..=pictures.len() {
        let _ = write!(files, r#"<item id="picture{n}" href="picture{n}.jpg" media-type="image/jpeg"/>"#);
    }
    let contents = format!(r#"<nav epub:type="toc"><h2>{}</h2><ol>{contents}</ol></nav>"#, escape(title));
    put("OEBPS/contents.xhtml", &page(title, &contents, direction, language))?;
    let mut mark = DefaultHasher::new();
    (title, parts.iter().map(|p| &p.body).collect::<Vec<_>>()).hash(&mut mark);
    put(
        "OEBPS/book.opf",
        &format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">urn:alif-ocr:{:016x}</dc:identifier><dc:title>{}</dc:title><dc:language>{language}</dc:language><meta property="dcterms:modified">{}</meta></metadata><manifest><item id="contents" href="contents.xhtml" media-type="application/xhtml+xml" properties="nav"/><item id="look" href="look.css" media-type="text/css"/>{files}</manifest><spine page-progression-direction="{direction}">{order}</spine></package>"#,
            mark.finish(),
            escape(title),
            now()
        ),
    )?;
    for (n, (page, picture)) in pictures.iter().enumerate() {
        let packed = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        zip.start_file(format!("OEBPS/picture{}.jpg", n + 1), packed)?;
        zip.write_all(&cut(*page, picture)?)?;
    }
    zip.finish()?.flush()?;
    Ok(())
}

impl Part {
    fn body_text(&self) -> String {
        let mut inside = false;
        let text = self.body.chars().filter(|&c| {
            inside = (inside || c == '<') && c != '>';
            !inside && c != '>'
        });
        text.collect()
    }
}

fn page(title: &str, body: &str, direction: &str, language: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE html>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops" xml:lang="{language}" lang="{language}" dir="{direction}"><head><title>{}</title><link rel="stylesheet" href="look.css"/></head><body>{body}</body></html>"#,
        escape(title)
    )
}

/// The parts of the book, and its pictures with the page of each.
fn parts(title: &str, pages: &[Page]) -> (Vec<Part>, Vec<(usize, Picture)>) {
    let new = |title: &str| Part { title: title.into(), body: String::new(), notes: String::new() };
    let mut parts = vec![new(title)];
    let mut pictures = Vec::new();
    let mut count = 0;
    // Set while the last paragraph of a page may go on on the next one.
    let mut open = false;
    for (number, page) in pages.iter().enumerate() {
        let text = link_notes(paragraphs(page));
        let last_body = text.paragraphs.iter().rposition(|p| p.role == Role::Body);
        for (i, p) in text.paragraphs.iter().enumerate() {
            let notes: Vec<&Note> = text.notes.iter().filter(|n| n.paragraph == i).collect();
            let mut part = parts.last_mut().expect("there is always a part");
            if let Some(picture) = p.picture {
                close(part, &mut open);
                pictures.push((number, picture));
                let width = (100.0 * picture.place.width() / page.width as f32).clamp(1.0, 100.0);
                let _ = writeln!(
                    part.body,
                    r#"<p class="center"><img src="picture{}.jpg" alt="" style="width: {width:.0}%"/></p>"#,
                    pictures.len()
                );
                continue;
            }
            if let Some(cell) = p.cell {
                close(part, &mut open);
                let before = i.checked_sub(1).and_then(|i| text.paragraphs[i].cell).filter(|c| c.table == cell.table);
                let after = text.paragraphs.get(i + 1).and_then(|p| p.cell).filter(|c| c.table == cell.table);
                if before.is_none() {
                    let rtl = shape(&page.lines, cell.table).rtl;
                    let _ = write!(part.body, r#"<table dir="{}"><tr>"#, if rtl { "rtl" } else { "ltr" });
                } else if let Some(b) = before.filter(|b| b.row < cell.row) {
                    // A row can be made of nothing but cells from above.
                    (b.row..cell.row).for_each(|_| part.body.push_str("</tr><tr>"));
                }
                if before != Some(cell) {
                    let _ = write!(part.body, r#"<td rowspan="{}" colspan="{}">"#, cell.rows, cell.cols);
                }
                if !p.text.is_empty() {
                    part.body.push_str(&opening(p));
                    pieces(part, p, 0..p.text.len(), &notes, &mut count);
                    part.body.push_str("</p>");
                }
                if after != Some(cell) {
                    part.body.push_str("</td>");
                }
                if after.is_none() {
                    part.body.push_str("</tr></table>\n");
                }
                continue;
            }
            if p.role == Role::Heading {
                close(part, &mut open);
                if part.body.is_empty() {
                    part.title = p.text.clone();
                } else if part.body.len() > LONG_PART {
                    parts.push(new(&p.text));
                    part = parts.last_mut().expect("just added");
                }
            }
            if i == 0 && open && p.role == Role::Body && p.align.is_none() {
                part.body.push(' ');
            } else {
                close(part, &mut open);
                part.body.push_str(&opening(p));
                open = true;
            }
            match p.text.split_once('\t').filter(|_| p.role == Role::Verse) {
                Some((first, _)) => {
                    let half = first.len();
                    for range in [0..half, half + 1..p.text.len()] {
                        part.body.push_str("<span>");
                        pieces(part, p, range, &notes, &mut count);
                        part.body.push_str("</span>");
                    }
                }
                None => pieces(part, p, 0..p.text.len(), &notes, &mut count),
            }
            if p.role == Role::Heading {
                part.body.push_str("</h2>");
                open = false;
            } else if !(Some(i) == last_body && i + 1 == text.paragraphs.len() && goes_on(&p.text)) {
                close(part, &mut open);
            }
        }
    }
    close(parts.last_mut().expect("there is always a part"), &mut open);
    (parts, pictures)
}

fn close(part: &mut Part, open: &mut bool) {
    if std::mem::take(open) {
        part.body.push_str("</p>\n");
    }
}

/// Whether a paragraph stops in the middle of a sentence.
fn goes_on(text: &str) -> bool {
    text.chars()
        .next_back()
        .is_some_and(|c| c.is_alphabetic() || "،,؛;-ـ".contains(c) || ('\u{64B}'..='\u{652}').contains(&c))
}

fn opening(p: &Paragraph) -> String {
    let mut class = match p.role {
        Role::Caption => vec!["caption"],
        Role::Footnote => vec!["note"],
        Role::Verse if p.text.contains('\t') => vec!["verse"],
        _ => vec![],
    };
    match p.align {
        Some(Align::Start) => class.push("start"),
        Some(Align::Center) => class.push("center"),
        Some(Align::End) => class.push("end"),
        Some(Align::Justify) | None => {}
    }
    if p.bold && p.role != Role::Heading {
        class.push("bold");
    }
    let class = if class.is_empty() { String::new() } else { format!(r#" class="{}""#, class.join(" ")) };
    let direction = if right_to_left(&p.text) { "rtl" } else { "ltr" };
    format!(r#"<{}{class} dir="{direction}">"#, if p.role == Role::Heading { "h2" } else { "p" })
}

/// Writes a part of a paragraph. The marks of its notes become links to them.
fn pieces(part: &mut Part, p: &Paragraph, range: Range<usize>, notes: &[&Note], count: &mut usize) {
    let mut from = range.start;
    for note in notes.iter().filter(|n| range.start <= n.place.start && n.place.end <= range.end) {
        *count += 1;
        let (n, mark) = (*count, escape(&note.mark));
        let _ = write!(
            part.body,
            r##"{}<sup><a epub:type="noteref" id="r{n}" href="#n{n}">{mark}</a></sup>"##,
            escape(&p.text[from..note.place.start])
        );
        let _ = write!(part.notes, r#"<aside epub:type="footnote" id="n{n}">"#);
        for (k, text) in note.text.iter().enumerate() {
            let link = if k == 0 { format!(r##"<a href="#r{n}">{mark}</a> "##) } else { String::new() };
            let _ = write!(part.notes, "{}{link}{}</p>", opening(text), escape(&text.text));
        }
        part.notes.push_str("</aside>\n");
        from = note.place.end;
    }
    part.body.push_str(&escape(&p.text[from..range.end]));
}

/// The time as EPUB wants it, such as `2026-12-26T12:00:00Z`.
fn now() -> String {
    let seconds = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (year, month, day) = date(seconds / 86_400);
    let time = seconds % 86_400;
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", time / 3600, time / 60 % 60, time % 60)
}

/// Year, month and day of a day counted from 1 January 1970.
fn date(mut day: u64) -> (u64, u64, u64) {
    let leap = |y: u64| y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let mut year = 1970;
    while day >= 365 + leap(year) as u64 {
        day -= 365 + leap(year) as u64;
        year += 1;
    }
    let mut month = 1;
    for days in [31, 28 + leap(year) as u64, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if day < days {
            break;
        }
        day -= days;
        month += 1;
    }
    (year, month, day + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docx::tests::page;

    #[test]
    fn dates() {
        assert_eq!(
            [date(0), date(59), date(11_016), date(20_813)],
            [(1970, 1, 1), (1970, 3, 1), (2000, 2, 29), (2026, 12, 26)]
        );
    }

    #[test]
    fn a_sentence_goes_on_over_the_page() {
        let first = page(&[(Role::Heading, true, "باب"), (Role::Body, true, "قال الرجل"), (Role::Header, true, "رأس")]);
        let second = page(&[(Role::Body, true, "لصاحبه (١) نعم."), (Role::Footnote, true, "(١) هو زيد & عمرو")]);
        let parts = parts("x", &[first, second.clone(), second]).0;
        assert_eq!((parts.len(), parts[0].title.as_str()), (1, "باب"));
        let body = &parts[0].body;
        assert!(body.starts_with(r##"<h2 dir="rtl">باب</h2><p dir="rtl">قال الرجل لصاحبه <sup><a epub:type="noteref" id="r1" href="#n1">(١)</a></sup> نعم.</p>"##), "{body}");
        assert_eq!((body.matches("<p").count(), body.matches("</p>").count()), (2, 2));
        assert!(parts[0].notes.contains("هو زيد &amp; عمرو") && parts[0].notes.contains(r#"id="n2""#));
    }
}
