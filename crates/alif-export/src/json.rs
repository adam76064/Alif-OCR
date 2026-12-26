use alif_core::table::cell_of;
use alif_core::{Cell, Page, Role};
use anyhow::Result;
use serde::Serialize;

#[derive(Serialize)]
struct Book<'a> {
    title: &'a str,
    pages: Vec<BookPage<'a>>,
}

#[derive(Serialize)]
struct BookPage<'a> {
    number: u32,
    /// The size of the page picture, in pixels.
    width: u32,
    height: u32,
    /// In reading order.
    lines: Vec<BookLine<'a>>,
}

#[derive(Serialize)]
struct BookLine<'a> {
    text: &'a str,
    kind: Role,
    starts_paragraph: bool,
    /// Left, top, right and bottom in the page picture, in pixels.
    r#box: [f32; 4],
    /// How sure the reader was, 0 to 1.
    confidence: f32,
    /// Whether a person has checked the line.
    reviewed: bool,
    /// The place in a table, counted from 0 in reading order.
    #[serde(skip_serializing_if = "Option::is_none")]
    cell: Option<Cell>,
}

pub fn json(title: &str, pages: &[Page]) -> Result<String> {
    let line = |l: &alif_core::Line| {
        let b = &l.bbox;
        // Whole hundredths, so numbers do not carry digits that mean nothing.
        let round = |v: f32| (v * 100.0).round() / 100.0;
        (round(b.x0), round(b.y0), round(b.x1), round(b.y1), round(l.confidence))
    };
    let pages = pages.iter().map(|p| BookPage {
        number: p.index + 1,
        width: p.width,
        height: p.height,
        lines: p
            .lines
            .iter()
            .map(|l| {
                let (x0, y0, x1, y1, confidence) = line(l);
                BookLine {
                    text: &l.text,
                    kind: l.role,
                    starts_paragraph: l.starts_paragraph,
                    r#box: [x0, y0, x1, y1],
                    confidence,
                    reviewed: l.reviewed,
                    cell: cell_of(l),
                }
            })
            .collect(),
    });
    Ok(serde_json::to_string_pretty(&Book { title, pages: pages.collect() })?)
}
