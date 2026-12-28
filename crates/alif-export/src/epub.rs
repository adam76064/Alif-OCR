//! A book for phones and e-readers. The text flows from page to page, and footnotes open where they are.

use crate::book::{Book, Digits};
use crate::docx::{escape, quoted, right_to_left};
use crate::Cut;
use alif_core::flow::{plain, Block, Inline, Kind, List, Mark, PageMark, PictureLook, Row, Style, StyleLook};
use alif_core::{Align, Tongue};
use anyhow::Result;
use std::fmt::Write as _;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{Seek, Write};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const CONTAINER: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#;

const LOOK: &str = "p, h1, h2, h3 { margin-top: 0; }
h1, h2, h3 { line-height: 1.4; }
.verse { display: table; width: 100%; table-layout: fixed; }
.verse span.half { display: table-cell; padding: 0 0.5em; }
table { width: 100%; border-collapse: collapse; margin: 0 0 0.7em; }
td, th { border: 1px solid; padding: 0.2em 0.5em; vertical-align: top; }
td p, th p { margin: 0; text-align: start; }
figure { margin: 0 0 0.7em; text-align: center; }
aside { margin-top: 0.5em; }
sup { line-height: 0; }
.title { text-align: center; margin-top: 20%; }
.title h1 { font-size: 2em; text-align: center; }
.title p { text-align: center; }
.cover { margin: 0; text-align: center; }
.cover img { max-width: 100%; max-height: 100%; }
";

/// A part of the book is cut at the first heading after this many bytes, since e-readers slow down in
/// long files.
const LONG_PART: usize = 60_000;

#[derive(Default)]
struct Part {
    title: String,
    body: String,
    notes: String,
}

#[derive(Default)]
struct Written {
    parts: Vec<Part>,
    pictures: Vec<PictureLook>,
    /// Of each heading: its level, its text and the part it is in.
    headings: Vec<(u8, String, usize)>,
    /// The pages of the scan, with the parts they begin in.
    pages: Vec<(u32, usize)>,
    notes: usize,
    digits: Digits,
    tongue: Tongue,
    /// The size of the plain text, in points.
    size: f32,
}

/// `cover` is the picture for the first page, as a JPEG.
pub(crate) fn write(book: &Book, cover: Option<Vec<u8>>, cut: Cut, out: impl Write + Seek) -> Result<()> {
    let title = book.title.trim();
    let written = write_parts(book);
    let mut zip = ZipWriter::new(out);
    let packed = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    // E-readers look for this file first, and not compressed.
    zip.start_file("mimetype", packed)?;
    zip.write_all(b"application/epub+zip")?;
    let mut put = |name: &str, content: &str| -> Result<()> {
        zip.start_file(name, SimpleFileOptions::default())?;
        Ok(zip.write_all(content.as_bytes())?)
    };
    put("META-INF/container.xml", CONTAINER)?;
    put("OEBPS/look.css", &(styles(book) + LOOK))?;
    let rtl = written.parts.iter().filter(|p| right_to_left(&p.text())).count() * 2 >= written.parts.len();
    let (direction, language) = match (rtl, book.tongue) {
        (true, Tongue::French) => ("rtl", "ar"),
        (true, tongue) => ("rtl", tongue.code()),
        (false, Tongue::French) => ("ltr", "fr"),
        (false, _) => ("ltr", "en"),
    };
    let page = |title: &str, body: &str| page(title, body, direction, language);
    let (mut files, mut order) = (String::new(), String::new());
    let mut add = |id: &str, spine: bool| {
        let _ = write!(files, r#"<item id="{id}" href="{id}.xhtml" media-type="application/xhtml+xml"/>"#);
        if spine {
            let _ = write!(order, r#"<itemref idref="{id}"/>"#);
        }
    };
    if cover.is_some() {
        add("cover", true);
        put("OEBPS/cover.xhtml", &page(title, r#"<p class="cover"><img src="cover.jpg" alt=""/></p>"#))?;
    }
    if book.options.title_page {
        add("title", true);
        let lines: String = book.details.lines().map(|l| format!("<p>{}</p>", escape(l))).collect();
        put(
            "OEBPS/title.xhtml",
            &page(title, &format!(r#"<div class="title"><h1>{}</h1>{lines}</div>"#, escape(title))),
        )?;
    }
    for (n, part) in written.parts.iter().enumerate() {
        add(&format!("part{}", n + 1), true);
        put(&format!("OEBPS/part{}.xhtml", n + 1), &page(&part.title, &format!("{}{}", part.body, part.notes)))?;
    }
    put("OEBPS/contents.xhtml", &page(title, &written.contents(title)))?;
    // With a contents page asked for, it is also one of the pages, before the text.
    if book.has_contents() {
        let at = order.find(r#"<itemref idref="part1"/>"#).unwrap_or(0);
        order.insert_str(at, r#"<itemref idref="contents"/>"#);
    }
    for n in 1..=written.pictures.len() {
        let _ = write!(files, r#"<item id="picture{n}" href="picture{n}.jpg" media-type="image/jpeg"/>"#);
    }
    if cover.is_some() {
        files
            .push_str(r#"<item id="coverpicture" href="cover.jpg" media-type="image/jpeg" properties="cover-image"/>"#);
    }
    let mut mark = DefaultHasher::new();
    (title, written.parts.iter().map(|p| &p.body).collect::<Vec<_>>()).hash(&mut mark);
    let named = |tag: &str, text: &str| match text.trim() {
        "" => String::new(),
        text => format!("<dc:{tag}>{}</dc:{tag}>", escape(text)),
    };
    let d = &book.details;
    let more = named("creator", &d.author) + &named("contributor", &d.editor) + &named("publisher", &d.publisher);
    put(
        "OEBPS/book.opf",
        &format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">urn:alif-ocr:{:016x}</dc:identifier><dc:title>{}</dc:title><dc:language>{language}</dc:language>{more}<meta property="dcterms:modified">{}</meta></metadata><manifest><item id="contents" href="contents.xhtml" media-type="application/xhtml+xml" properties="nav"/><item id="look" href="look.css" media-type="text/css"/>{files}</manifest><spine page-progression-direction="{direction}">{order}</spine></package>"#,
            mark.finish(),
            escape(title),
            now()
        ),
    )?;
    let pictures = written.pictures.iter().enumerate().map(|(n, p)| (format!("picture{}", n + 1), cut(p)));
    for (name, picture) in pictures.chain(cover.map(|c| ("cover".to_owned(), Ok(c)))) {
        zip.start_file(format!("OEBPS/{name}.jpg"), packed)?;
        zip.write_all(&picture?)?;
    }
    zip.finish()?.flush()?;
    Ok(())
}

impl Part {
    fn text(&self) -> String {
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

/// How each kind of text looks. Sizes are told by that of the plain text, which the reader can change.
fn styles(book: &Book) -> String {
    let styles = &book.look.styles;
    let body = &styles.body;
    let mut css = String::new();
    let font = |name: &Option<String>| match name {
        // Only devices that have the font show it.
        Some(name) => format!(" font-family: \"{}\", serif;", name.replace(['"', '\\', '<'], "")),
        None => String::new(),
    };
    let mut add = |names: &str, look: &StyleLook| {
        let color = look.color.as_deref().filter(|c| c.len() == 7 && c[1..].chars().all(|c| c.is_ascii_hexdigit()));
        let _ = writeln!(
            css,
            "{names} {{ font-size: {:.2}em; text-align: {}; font-weight: {}; font-style: {}; margin-bottom: {:.2}em;{}{} }}",
            look.size / body.size.max(1.0),
            look.align.as_str(),
            if look.bold { "bold" } else { "normal" },
            if look.italic { "italic" } else { "normal" },
            look.after / look.size.max(1.0),
            color.map_or(String::new(), |c| format!(" color: {c};")),
            font(&look.font)
        );
    };
    add("p, li", body);
    add("h1", &styles.heading1);
    add("h2", &styles.heading2);
    add("h3", &styles.heading3);
    add("p.quote", &styles.quote);
    add("p.verse", &styles.verse);
    add("p.caption", &styles.caption);
    add("p.note, aside p", &styles.note);
    let _ = writeln!(css, "p.quote {{ margin-left: 2em; margin-right: 2em; }}");
    let book_font = font(if body.font.is_some() { &body.font } else { &book.font });
    // A line of 1 is what the font asks for, which is much for Arabic.
    format!("body {{ line-height: {:.2};{book_font} }}\n{css}", 1.36 * body.gap)
}

fn write_parts(book: &Book) -> Written {
    let first = Part { title: book.title.trim().to_owned(), ..Part::default() };
    let mut out = Written {
        parts: vec![first],
        digits: book.options.digits,
        tongue: book.tongue,
        size: book.look.styles.body.size.max(1.0),
        ..Written::default()
    };
    let blocks = &book.flow.content;
    for (i, block) in blocks.iter().enumerate() {
        let list = |block: Option<&Block>| match block {
            Some(Block::Paragraph { attrs, .. }) => attrs.list,
            _ => None,
        };
        let here = list(Some(block));
        let before = i.checked_sub(1).and_then(|i| list(blocks.get(i)));
        let tag = |list| if list == List::Number { "ol" } else { "ul" };
        if let Some(new) = here.filter(|_| here != before) {
            let _ = writeln!(out.body(), "<{}>", tag(new));
        }
        out.block(block);
        if let Some(old) = here.filter(|_| here != list(blocks.get(i + 1))) {
            let _ = writeln!(out.body(), "</{}>", tag(old));
        }
    }
    out
}

impl Written {
    fn part(&mut self) -> &mut Part {
        self.parts.last_mut().expect("there is always a part")
    }

    fn body(&mut self) -> &mut String {
        &mut self.part().body
    }

    fn block(&mut self, block: &Block) {
        let level = match block {
            Block::Paragraph { attrs, .. } => attrs.style.level(),
            _ => None,
        };
        if let (Some(level), Block::Paragraph { content, .. }) = (level, block) {
            let text = plain(content).split_whitespace().collect::<Vec<_>>().join(" ");
            if self.part().body.is_empty() && !text.is_empty() {
                self.part().title = text.clone();
            } else if self.part().body.len() > LONG_PART {
                self.parts.push(Part { title: text.clone(), ..Part::default() });
            }
            if !text.is_empty() {
                self.headings.push((level, text, self.parts.len()));
            }
        }
        // Before the block and not in it, so that it also has a place before tables and pictures.
        let mark = block.starts().map_or(String::new(), |mark| self.page_mark(mark));
        match block {
            Block::Paragraph { attrs, content } => {
                let tag = match (attrs.style.level(), attrs.list) {
                    (Some(level), _) => format!("h{level}"),
                    (None, Some(_)) => "li".into(),
                    (None, None) => "p".into(),
                };
                let anchor = match level {
                    Some(_) if !plain(content).trim().is_empty() => format!(r#" id="h{}""#, self.headings.len()),
                    _ => String::new(),
                };
                let _ = write!(self.body(), "<{tag}{anchor}{}>{mark}", opening(attrs, content));
                self.line(content);
                let _ = writeln!(self.body(), "</{tag}>");
            }
            Block::Verse { content, .. } => {
                let text: String = content.iter().map(|h| plain(&h.content)).collect();
                let _ = write!(self.body(), r#"<p class="verse" dir="{}">{mark}"#, direction(&text));
                for half in content {
                    self.body().push_str(r#"<span class="half">"#);
                    self.line(&half.content);
                    self.body().push_str("</span>");
                }
                self.body().push_str("</p>\n");
            }
            Block::Table { attrs, content } => {
                let _ =
                    write!(self.body(), r#"{}<table dir="{}">"#, boxed(&mark), if attrs.rtl { "rtl" } else { "ltr" });
                self.rows(content, attrs.header);
                self.body().push_str("</table>\n");
            }
            Block::Picture { attrs } => {
                self.pictures.push(attrs.clone());
                let (n, width) = (self.pictures.len(), (100.0 * attrs.width).clamp(1.0, 100.0));
                let about = attrs.description.clone().unwrap_or_default();
                let (alt, role) = (quoted(&about.text), if about.decoration { r#" role="presentation""# } else { "" });
                // Screen readers would read English words with an Arabic voice.
                let foreign = self.tongue != Tongue::French && !right_to_left(&about.text);
                let language = if foreign { r#" xml:lang="en" lang="en""# } else { "" };
                let _ = writeln!(
                    self.body(),
                    r#"{}<figure><img src="picture{n}.jpg" alt="{alt}"{language}{role} style="width: {width:.0}%"/></figure>"#,
                    boxed(&mark)
                );
            }
            Block::PageBreak => {
                self.body().push_str(r#"<div style="page-break-before: always; break-before: page"></div>"#)
            }
        }
    }

    fn rows(&mut self, rows: &[Row], header: bool) {
        for (r, row) in rows.iter().enumerate() {
            let (tag, scope) = if header && r == 0 { ("th", r#" scope="col""#) } else { ("td", "") };
            self.body().push_str("<tr>");
            for cell in &row.content {
                let span = &cell.attrs;
                let _ = write!(
                    self.body(),
                    r#"<{tag}{scope} rowspan="{}" colspan="{}">"#,
                    span.rowspan.max(1),
                    span.colspan.max(1)
                );
                for block in &cell.content {
                    let Block::Paragraph { attrs, content } = block else { continue };
                    if !content.is_empty() {
                        let _ = write!(self.body(), "<p{}>", opening(attrs, content));
                        self.line(content);
                        self.body().push_str("</p>");
                    }
                }
                let _ = write!(self.body(), "</{tag}>");
            }
            self.body().push_str("</tr>");
        }
    }

    fn page_mark(&mut self, mark: PageMark) -> String {
        let part = self.parts.len();
        // A page that was cut in two by a person is marked once.
        if self.pages.iter().any(|p| p.0 == mark.number) {
            return String::new();
        }
        self.pages.push((mark.number, part));
        let n = mark.number;
        format!(r#"<span epub:type="pagebreak" id="page{n}" title="{n}"></span>"#)
    }

    fn line(&mut self, content: &[Inline]) {
        for inline in content {
            match inline {
                Inline::Text { text, marks } => {
                    let text = words(text, marks, self.size);
                    self.body().push_str(&text);
                }
                Inline::Break => self.body().push_str("<br/>"),
                Inline::Page { attrs } => {
                    let mark = self.page_mark(*attrs);
                    self.body().push_str(&mark);
                }
                Inline::Note { attrs, content } => {
                    self.notes += 1;
                    let n = self.notes;
                    let rtl = right_to_left(&plain(content));
                    let count = match self.digits {
                        Digits::Latin => n.to_string(),
                        _ if !rtl => n.to_string(),
                        _ => arabic(n),
                    };
                    let mark = escape(attrs.mark.as_deref().unwrap_or(&format!("({count})")));
                    let _ =
                        write!(self.body(), r##"<sup><a epub:type="noteref" id="r{n}" href="#n{n}">{mark}</a></sup>"##);
                    // The text of the note is written like any other, but into the notes.
                    let body = std::mem::take(self.body());
                    self.line(content);
                    let text = std::mem::replace(self.body(), body);
                    let _ = writeln!(
                        self.part().notes,
                        r##"<aside epub:type="footnote" id="n{n}"><p dir="{}"><a href="#r{n}">{mark}</a> {text}</p></aside>"##,
                        if rtl { "rtl" } else { "ltr" }
                    );
                }
            }
        }
    }

    /// The headings with links, and where the pages of the scan begin.
    fn contents(&self, title: &str) -> String {
        let mut x = format!(r#"<nav epub:type="toc"><h2>{}</h2><ol>"#, escape(title));
        if self.headings.is_empty() {
            let _ = write!(x, r#"<li><a href="part1.xhtml">{}</a>"#, escape(title));
        }
        // The levels that are open. A list inside another belongs to the last thing of it.
        let mut open: Vec<u8> = Vec::new();
        for (n, (level, text, part)) in self.headings.iter().enumerate() {
            if open.last().is_some_and(|l| l < level) {
                x.push_str("<ol>");
                open.push(*level);
            } else {
                while open.len() > 1 && open.last().is_some_and(|l| l > level) {
                    x.push_str("</li></ol>");
                    open.pop();
                }
                match open.last_mut() {
                    Some(last) => {
                        x.push_str("</li>");
                        *last = *level;
                    }
                    None => open.push(*level),
                }
            }
            let _ = write!(x, r#"<li><a href="part{part}.xhtml#h{}">{}</a>"#, n + 1, escape(text));
        }
        for _ in 1..open.len() {
            x.push_str("</li></ol>");
        }
        x.push_str("</li></ol></nav>");
        if !self.pages.is_empty() {
            x.push_str(r#"<nav epub:type="page-list" hidden="hidden"><ol>"#);
            for (n, part) in &self.pages {
                let _ = write!(x, r#"<li><a href="part{part}.xhtml#page{n}">{n}</a></li>"#);
            }
            x.push_str("</ol></nav>");
        }
        x
    }
}

/// A mark that stands between blocks.
fn boxed(mark: &str) -> String {
    if mark.is_empty() {
        String::new()
    } else {
        format!("<div>{mark}</div>")
    }
}

fn direction(text: &str) -> &'static str {
    if right_to_left(text) {
        "rtl"
    } else {
        "ltr"
    }
}

/// What stands in the tag of a paragraph after its name.
fn opening(kind: &Kind, content: &[Inline]) -> String {
    let class = match kind.style {
        Style::Quote => r#" class="quote""#,
        Style::Caption => r#" class="caption""#,
        Style::Note => r#" class="note""#,
        _ => "",
    };
    let align = kind.align.map_or(String::new(), |a: Align| format!(r#" style="text-align: {}""#, a.as_str()));
    format!(r#"{class}{align} dir="{}""#, direction(&plain(content)))
}

fn words(text: &str, marks: &[Mark], size: f32) -> String {
    let mut out = escape(text);
    for mark in marks {
        let quoted = |t: &str| escape(t).replace(['"', '\''], "");
        out = match mark {
            Mark::Bold => format!("<b>{out}</b>"),
            Mark::Italic => format!("<i>{out}</i>"),
            Mark::Underline => format!("<u>{out}</u>"),
            Mark::Color { attrs } => format!(r#"<span style="color: {}">{out}</span>"#, quoted(&attrs.color)),
            Mark::Size { attrs } => format!(r#"<span style="font-size: {:.2}em">{out}</span>"#, attrs.size / size),
            Mark::Font { attrs } => format!(r#"<span style="font-family: '{}'">{out}</span>"#, quoted(&attrs.font)),
        };
    }
    out
}

fn arabic(n: usize) -> String {
    n.to_string().chars().map(|c| char::from_u32(c as u32 - '0' as u32 + '٠' as u32).unwrap_or(c)).collect()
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
    use crate::book::tests::book;
    use crate::docx::tests::{page, table_page};
    use alif_core::{BBox, Description, Line, Role};

    #[test]
    fn blind_readers_are_told_of_pictures_and_header_rows() {
        let mut p = table_page();
        for (text, decoration) in [("امرأة \"تغسل\" & طفل", false), ("", true), ("a man, a book", false)] {
            let description = Some(Description { text: text.into(), decoration });
            p.lines.push(Line { role: Role::Figure, description, ..Line::new(BBox::new(0., 20., 50., 40.), "") });
        }
        let mut book = book(&[p]);
        let Block::Table { attrs, .. } = &mut book.flow.content[1] else { panic!() };
        attrs.header = true;
        let body = &write_parts(&book).parts[0].body;
        assert!(body.contains(r#"alt="امرأة &quot;تغسل&quot; &amp; طفل" style"#), "{body}");
        assert!(body.contains(r#"alt="" role="presentation" style"#), "{body}");
        assert!(body.contains(r#"alt="a man, a book" xml:lang="en" lang="en" style"#), "{body}");
        assert_eq!((body.matches(r#"<th scope="col""#).count(), body.matches("</th>").count()), (1, 1));
        assert_eq!((body.matches("<td ").count(), body.matches("</td>").count()), (3, 3));
    }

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
        let written = write_parts(&book(&[first, second.clone(), second]));
        assert_eq!((written.parts.len(), written.parts[0].title.as_str()), (1, "باب"));
        let body = &written.parts[0].body;
        assert!(
            body.starts_with(
                r##"<h1 id="h1" dir="rtl"><span epub:type="pagebreak" id="page1" title="1"></span>باب</h1>"##
            ),
            "{body}"
        );
        assert!(body.contains(r##"<p dir="rtl">قال الرجل <span epub:type="pagebreak" id="page2" title="2"></span>لصاحبه <sup><a epub:type="noteref" id="r1" href="#n1">(١)</a></sup> نعم.</p>"##), "{body}");
        assert_eq!((body.matches("<p").count(), body.matches("</p>").count()), (2, 2));
        assert!(written.parts[0].notes.contains("هو زيد &amp; عمرو") && written.parts[0].notes.contains(r#"id="n2""#));
    }

    #[test]
    fn headings_stand_under_each_other_in_the_contents() {
        let heading = |level: u8, text: &str| (level, text.to_owned(), 1);
        let written = Written {
            headings: vec![heading(1, "a"), heading(2, "b"), heading(3, "c"), heading(2, "d"), heading(1, "e")],
            ..Written::default()
        };
        let x = written.contents("t");
        let shape = x.replace(r##"<a href="part1.xhtml#h"##, "").replace("</a>", "");
        assert!(
            shape.ends_with(
                r#"<ol><li>1">a<ol><li>2">b<ol><li>3">c</li></ol></li><li>4">d</li></ol></li><li>5">e</li></ol></nav>"#
            ),
            "{shape}"
        );
    }
}
