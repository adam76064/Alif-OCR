//! A small Word file writer. Arabic is stored the way Word itself does it: right-to-left
//! paragraphs, with every run marked by its direction.

use crate::text::paragraphs;
use alif_core::bidi::is_rtl;
use alif_core::{Page, Role};
use anyhow::{Context, Result};
use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

const TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/></Types>"#;

const RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;

const DOCUMENT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#;

const STYLES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:cs="Times New Roman"/><w:sz w:val="26"/><w:szCs w:val="30"/><w:lang w:val="en-US" w:bidi="ar-SA"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="120" w:line="300" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>
<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>
<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:pPr><w:keepNext/><w:spacing w:before="240"/><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:bCs/><w:sz w:val="32"/><w:szCs w:val="36"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="PageNote"><w:name w:val="Page Note"/><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:after="40"/></w:pPr><w:rPr><w:sz w:val="20"/><w:szCs w:val="24"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Caption"><w:name w:val="caption"/><w:basedOn w:val="Normal"/><w:pPr><w:jc w:val="center"/></w:pPr><w:rPr><w:sz w:val="22"/><w:szCs w:val="26"/></w:rPr></w:style>
</w:styles>"#;

/// Writes a Word file with one Word page for each book page.
pub fn write_docx(pages: &[Page], path: &Path) -> Result<()> {
    // Written beside the target first, so a failure never leaves a broken file behind.
    let part = path.with_extension("docx.part");
    let write = || -> Result<()> {
        let mut zip = ZipWriter::new(BufWriter::new(File::create(&part)?));
        let files = [
            ("[Content_Types].xml", TYPES),
            ("_rels/.rels", RELS),
            ("word/_rels/document.xml.rels", DOCUMENT_RELS),
            ("word/styles.xml", STYLES),
            ("word/document.xml", &document(pages)),
        ];
        for (name, content) in files {
            zip.start_file(name, SimpleFileOptions::default())?;
            zip.write_all(content.as_bytes())?;
        }
        zip.finish()?.flush()?;
        std::fs::rename(&part, path)?;
        Ok(())
    };
    write()
        .inspect_err(|_| drop(std::fs::remove_file(&part)))
        .with_context(|| format!("cannot save {}", path.display()))
}

fn document(pages: &[Page]) -> String {
    let mut x = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>"#,
    );
    for (n, page) in pages.iter().enumerate() {
        let mut new_page = n > 0;
        let mut in_notes = false;
        let list = paragraphs(page);
        if list.is_empty() {
            let _ = write!(x, "<w:p>{}</w:p>", if new_page { "<w:pPr><w:pageBreakBefore/></w:pPr>" } else { "" });
        }
        for p in list {
            let rtl = is_rtl(&p.text) || !p.text.contains(|c: char| c.is_alphabetic());
            x.push_str("<w:p><w:pPr>");
            match p.role {
                Role::Heading => x.push_str(r#"<w:pStyle w:val="Heading1"/>"#),
                Role::Footnote => x.push_str(r#"<w:pStyle w:val="PageNote"/>"#),
                Role::Caption => x.push_str(r#"<w:pStyle w:val="Caption"/>"#),
                _ => {}
            }
            if std::mem::take(&mut new_page) {
                x.push_str("<w:pageBreakBefore/>");
            }
            if p.role == Role::Footnote && !std::mem::replace(&mut in_notes, true) {
                x.push_str(r#"<w:pBdr><w:top w:val="single" w:sz="4" w:space="4" w:color="auto"/></w:pBdr>"#);
            }
            if rtl {
                x.push_str("<w:bidi/>");
            }
            x.push_str("</w:pPr>");
            for (run_rtl, text) in runs(&p.text, rtl) {
                let mark = if run_rtl { "<w:rPr><w:rtl/></w:rPr>" } else { "" };
                let _ = write!(x, r#"<w:r>{mark}<w:t xml:space="preserve">{}</w:t></w:r>"#, escape(&text));
            }
            x.push_str("</w:p>");
        }
    }
    x.push_str(r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1134" w:right="1134" w:bottom="1134" w:left="1134" w:header="567" w:footer="567" w:gutter="0"/><w:bidi/></w:sectPr></w:body></w:document>"#);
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

fn escape(text: &str) -> String {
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
mod tests {
    use super::*;
    use crate::text::tests::page;

    #[test]
    fn directions_are_marked() {
        let x =
            document(&[page(&[(Role::Body, true, "قال word ثم <قام> & جلس"), (Role::Body, true, "English only 12")])]);
        assert!(x.contains(r#"<w:bidi/></w:pPr><w:r><w:rPr><w:rtl/></w:rPr><w:t xml:space="preserve">قال </w:t></w:r><w:r><w:t xml:space="preserve">word</w:t></w:r>"#), "{x}");
        assert!(x.contains("&lt;قام&gt; &amp; جلس"));
        assert!(x.contains(r#"<w:p><w:pPr></w:pPr><w:r><w:t xml:space="preserve">English only 12</w:t></w:r></w:p>"#));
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
        let x = document(&[page(&[]), page(&[(Role::Body, true, "a\u{1}b")])]);
        assert!(x.contains("ab") && x.contains("pageBreakBefore"));
    }
}
