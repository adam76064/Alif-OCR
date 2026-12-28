use crate::book::{Details, Options};
use alif_core::table::cell_of;
use alif_core::{Cell, Description, Page, Role};
use anyhow::Result;
use serde::Serialize;

#[derive(Serialize)]
struct Book<'a> {
    title: &'a str,
    #[serde(flatten)]
    details: &'a Details,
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
    text: String,
    /// Left and right of every word on the page picture, when they are known.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    words: Vec<BookWord<'a>>,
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
    /// What a picture shows, when a person has said so.
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'a Description>,
}

#[derive(Serialize)]
struct BookWord<'a> {
    text: &'a str,
    left: f32,
    right: f32,
}

/// The words of a line with their places, which are known for the words as they were read.
fn words(line: &alif_core::Line) -> Vec<BookWord<'_>> {
    let texts: Vec<&str> = line.text.split_whitespace().collect();
    if texts.len() != line.words.len() {
        return Vec::new();
    }
    let word = |(text, &(left, right)): (_, &(f32, f32))| BookWord { text, left: round(left), right: round(right) };
    texts.into_iter().zip(&line.words).map(word).collect()
}

/// Whole hundredths, so numbers do not carry digits that mean nothing.
fn round(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

/// The pages with their places in the book, counted from 1.
pub fn json(title: &str, details: &Details, pages: &[(u32, Page)], options: &Options) -> Result<String> {
    let line = |l: &alif_core::Line| {
        let b = &l.bbox;
        (round(b.x0), round(b.y0), round(b.x1), round(b.y1), round(l.confidence))
    };
    let pages = pages.iter().map(|(number, p)| BookPage {
        number: *number,
        width: p.width,
        height: p.height,
        lines: p
            .lines
            .iter()
            .map(|l| {
                let (x0, y0, x1, y1, confidence) = line(l);
                BookLine {
                    text: options.text(&l.text),
                    words: words(l),
                    kind: l.role,
                    starts_paragraph: l.starts_paragraph,
                    r#box: [x0, y0, x1, y1],
                    confidence,
                    reviewed: l.reviewed,
                    cell: cell_of(l),
                    description: l.description.as_ref().filter(|_| l.is_picture()),
                }
            })
            .collect(),
    });
    Ok(serde_json::to_string_pretty(&Book { title, details, pages: pages.collect() })?)
}
