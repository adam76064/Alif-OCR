//! The whole book as one flowing text, as the book screen shows it and as it is saved for other programs.
//! In JSON it has the form that ProseMirror, the editor in the window, uses for its documents.

mod build;
mod look;
mod merge;

pub use build::build;
pub use look::{BookLook, Paper, StyleLook, Styles};
pub use merge::merge;

use crate::{Align, BBox, Description, Picture};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename = "doc")]
pub struct Flow {
    #[serde(default)]
    pub content: Vec<Block>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Block {
    Paragraph {
        #[serde(default)]
        attrs: Kind,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        content: Vec<Inline>,
    },
    Verse {
        #[serde(default)]
        attrs: Place,
        /// The two halves.
        #[serde(default)]
        content: Vec<Half>,
    },
    Table {
        attrs: TableLook,
        #[serde(default)]
        content: Vec<Row>,
    },
    Picture {
        attrs: PictureLook,
    },
    PageBreak,
}

/// What kind of paragraph it is, and what the person set for it alone.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kind {
    pub style: Style,
    pub align: Option<Align>,
    pub list: Option<List>,
    /// The page of the scan that begins with it.
    pub starts: Option<PageMark>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    pub starts: Option<PageMark>,
}

/// Where a page of the scan begins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageMark {
    pub id: i64,
    /// Its place in the book, counted from 1.
    pub number: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    #[default]
    Body,
    Heading1,
    Heading2,
    Heading3,
    Quote,
    Caption,
    /// A footnote that belongs to no certain place in the text.
    Note,
}

impl Style {
    /// 1 to 3 for headings.
    pub fn level(self) -> Option<u8> {
        match self {
            Self::Heading1 => Some(1),
            Self::Heading2 => Some(2),
            Self::Heading3 => Some(3),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum List {
    Bullet,
    Number,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename = "half")]
pub struct Half {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub content: Vec<Inline>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TableLook {
    /// The first column is on the right.
    pub rtl: bool,
    /// The part of the whole width each column takes. Without them, all are the same.
    pub widths: Vec<f32>,
    /// The first row says what is in the columns.
    pub header: bool,
    pub starts: Option<PageMark>,
}

impl Default for TableLook {
    fn default() -> Self {
        Self { rtl: true, widths: Vec::new(), header: false, starts: None }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename = "table_row")]
pub struct Row {
    #[serde(default)]
    pub content: Vec<TableCell>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename = "table_cell")]
pub struct TableCell {
    #[serde(default)]
    pub attrs: Span,
    /// Only paragraphs.
    #[serde(default)]
    pub content: Vec<Block>,
}

/// How many rows and columns a cell takes up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Span {
    pub rowspan: u16,
    pub colspan: u16,
}

impl Default for Span {
    fn default() -> Self {
        Self { rowspan: 1, colspan: 1 }
    }
}

/// A part of a page, or the picture a person put in its place.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PictureLook {
    /// The page it is on, by its number in the project file.
    pub page: i64,
    pub place: BBox,
    #[serde(default)]
    pub better: Option<i64>,
    /// Its line on that page.
    #[serde(default)]
    pub line: Option<i64>,
    #[serde(default)]
    pub description: Option<Description>,
    /// The part of the width of the paper it takes.
    pub width: f32,
    /// Its height for a width of 1.
    pub shape: f32,
    #[serde(default)]
    pub starts: Option<PageMark>,
}

impl PictureLook {
    pub fn new(page: i64, picture: &Picture, width: f32) -> Self {
        let better = picture.better.map(|b| b.id);
        let description = picture.description.clone();
        let (line, shape) = (Some(picture.line), picture.shape());
        Self { page, place: picture.place, better, line, description, width, shape, starts: None }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Inline {
    Text {
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        marks: Vec<Mark>,
    },
    Break,
    /// A page of the scan begins in the middle of a paragraph.
    Page {
        attrs: PageMark,
    },
    /// A footnote, at the place of its number.
    Note {
        #[serde(default)]
        attrs: NoteMark,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        content: Vec<Inline>,
    },
}

impl Inline {
    pub fn plain(text: impl Into<String>) -> Self {
        Self::Text { text: text.into(), marks: Vec::new() }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NoteMark {
    /// The number or star as printed. Without it, the notes are counted.
    pub mark: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Mark {
    Bold,
    Italic,
    Underline,
    Color {
        attrs: Color,
    },
    /// A size of its own, in points.
    Size {
        attrs: Size,
    },
    Font {
        attrs: Font,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Color {
    /// As in `#9c2f22`.
    pub color: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Size {
    pub size: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Font {
    pub font: String,
}

impl Block {
    pub fn starts(&self) -> Option<PageMark> {
        match self {
            Self::Paragraph { attrs, .. } => attrs.starts,
            Self::Verse { attrs, .. } => attrs.starts,
            Self::Table { attrs, .. } => attrs.starts,
            Self::Picture { attrs } => attrs.starts,
            Self::PageBreak => None,
        }
    }

    pub fn set_starts(&mut self, mark: Option<PageMark>) {
        match self {
            Self::Paragraph { attrs, .. } => attrs.starts = mark,
            Self::Verse { attrs, .. } => attrs.starts = mark,
            Self::Table { attrs, .. } => attrs.starts = mark,
            Self::Picture { attrs } => attrs.starts = mark,
            Self::PageBreak => {}
        }
    }

    /// Does something to every text in it, that of its notes too.
    pub fn each_text(&mut self, work: &mut dyn FnMut(&mut String)) {
        match self {
            Self::Paragraph { content, .. } => each_text(content, work),
            Self::Verse { content, .. } => content.iter_mut().for_each(|h| each_text(&mut h.content, work)),
            Self::Table { content, .. } => {
                let cells = content.iter_mut().flat_map(|r| &mut r.content);
                cells.flat_map(|c| &mut c.content).for_each(|b| b.each_text(work));
            }
            Self::Picture { .. } | Self::PageBreak => {}
        }
    }
}

fn each_text(content: &mut [Inline], work: &mut dyn FnMut(&mut String)) {
    for inline in content {
        match inline {
            Inline::Text { text, .. } => work(text),
            Inline::Note { content, .. } => each_text(content, work),
            Inline::Break | Inline::Page { .. } => {}
        }
    }
}

/// The text of a paragraph without its notes.
pub fn plain(content: &[Inline]) -> String {
    let mut out = String::new();
    for inline in content {
        match inline {
            Inline::Text { text, .. } => out.push_str(text),
            Inline::Break => out.push('\n'),
            Inline::Page { .. } | Inline::Note { .. } => {}
        }
    }
    out
}

impl Flow {
    /// Cuts it where the pages of the scan begin, so that every page can keep its own text. A paragraph that goes
    /// on over a page becomes two.
    pub fn by_pages(self) -> Vec<(Option<PageMark>, Vec<Block>)> {
        let mut pages: Vec<(Option<PageMark>, Vec<Block>)> = vec![(None, Vec::new())];
        for mut block in self.content {
            if let Some(mark) = block.starts() {
                pages.push((Some(mark), Vec::new()));
            }
            block.set_starts(None);
            let (attrs, content) = match block {
                Block::Paragraph { attrs, content } => (attrs, content),
                other => {
                    pages.last_mut().expect("there is always a page").1.push(other);
                    continue;
                }
            };
            let mut part = Vec::new();
            for inline in content {
                if let Inline::Page { attrs: mark } = inline {
                    let before = Block::Paragraph { attrs: attrs.clone(), content: std::mem::take(&mut part) };
                    pages.last_mut().expect("there is always a page").1.push(before);
                    pages.push((Some(mark), Vec::new()));
                } else {
                    part.push(inline);
                }
            }
            pages.last_mut().expect("there is always a page").1.push(Block::Paragraph { attrs, content: part });
        }
        pages.retain(|(mark, blocks)| mark.is_some() || !blocks.is_empty());
        pages
    }

    /// Only what stands on some pages, told by their places in the book, counted from 1.
    pub fn only(self, wanted: impl Fn(u32) -> bool) -> Self {
        let mut content = Vec::new();
        for (mark, mut blocks) in self.by_pages() {
            // What a person wrote before the first page belongs to it.
            if !wanted(mark.map_or(1, |m| m.number)) {
                continue;
            }
            if let Some(first) = blocks.first_mut() {
                first.set_starts(mark);
            }
            content.append(&mut blocks);
        }
        Self { content }
    }

    /// The headings with their levels and the places of their blocks.
    pub fn headings(&self) -> impl Iterator<Item = (usize, u8, String)> + '_ {
        self.content.iter().enumerate().filter_map(|(i, block)| match block {
            Block::Paragraph { attrs, content } => {
                let text = plain(content).split_whitespace().collect::<Vec<_>>().join(" ");
                Some((i, attrs.style.level()?, text)).filter(|h| !h.2.is_empty())
            }
            _ => None,
        })
    }
}
