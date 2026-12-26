use alif_core::{Page, Role};
use anyhow::Result;
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub struct Paragraph {
    pub role: Role,
    pub text: String,
}

/// Joins the lines of a page into paragraphs. Running headers and page numbers are left out.
pub fn paragraphs(page: &Page) -> Vec<Paragraph> {
    let mut out: Vec<Paragraph> = Vec::new();
    let mut open = false;
    for line in &page.lines {
        let text = line.text.trim();
        if text.is_empty() || matches!(line.role, Role::Header | Role::PageNumber) {
            // A paragraph that started on an emptied line starts on the next one instead.
            open &= !line.starts_paragraph;
            continue;
        }
        match out.last_mut() {
            Some(p) if open && !line.starts_paragraph && p.role == line.role => join(&mut p.text, text),
            _ => out.push(Paragraph { role: line.role, text: text.to_owned() }),
        }
        open = true;
    }
    out
}

fn join(text: &mut String, next: &str) {
    let split_word = text.strip_suffix('-').is_some_and(|t| t.ends_with(|c: char| c.is_ascii_lowercase()))
        && next.starts_with(|c: char| c.is_ascii_lowercase());
    if split_word {
        text.pop();
    } else {
        text.push(' ');
    }
    text.push_str(next);
}

pub fn write_text(pages: &[Page], path: &Path) -> Result<()> {
    let pages: Vec<String> =
        pages.iter().map(|p| paragraphs(p).into_iter().map(|p| p.text).collect::<Vec<_>>().join("\n")).collect();
    std::fs::write(path, pages.join("\n\n") + "\n")?;
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use alif_core::{BBox, Line};

    pub fn page(lines: &[(Role, bool, &str)]) -> Page {
        let lines = lines
            .iter()
            .map(|&(role, starts_paragraph, text)| Line {
                id: 0,
                bbox: BBox::new(0., 0., 1., 1.),
                ocr_text: text.into(),
                text: text.into(),
                confidence: 1.0,
                doubts: Vec::new(),
                role,
                starts_paragraph,
                reviewed: false,
            })
            .collect();
        Page { index: 0, width: 1, height: 1, lines }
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
        let t: Vec<_> = paragraphs(&p).into_iter().map(|p| p.text).collect();
        assert_eq!(t, ["أول تتمة", "reading", "ثالث"]);
    }
}
