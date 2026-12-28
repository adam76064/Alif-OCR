use crate::spelling::Guess;
use crate::BBox;
use serde::{Deserialize, Serialize};

/// What a line is on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Body,
    Heading,
    Header,
    PageNumber,
    Footnote,
    Caption,
    Table,
    Figure,
    Matn,
    Sharh,
    Marginalia,
    /// Half of a verse. The first half starts a paragraph and the second half continues it.
    Verse,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Body => "body",
            Role::Heading => "heading",
            Role::Header => "header",
            Role::PageNumber => "page_number",
            Role::Footnote => "footnote",
            Role::Caption => "caption",
            Role::Table => "table",
            Role::Figure => "figure",
            Role::Matn => "matn",
            Role::Sharh => "sharh",
            Role::Marginalia => "marginalia",
            Role::Verse => "verse",
        }
    }

    pub fn parse(s: &str) -> Option<Role> {
        serde_json::from_value(serde_json::Value::String(s.to_owned())).ok()
    }
}

/// Where a paragraph sits between the margins. `Start` is the right side for Arabic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    Start,
    Center,
    End,
    Justify,
}

impl Align {
    pub fn as_str(self) -> &'static str {
        match self {
            Align::Start => "start",
            Align::Center => "center",
            Align::End => "end",
            Align::Justify => "justify",
        }
    }

    pub fn parse(s: &str) -> Option<Align> {
        serde_json::from_value(serde_json::Value::String(s.to_owned())).ok()
    }
}

/// A place in a table. Rows and columns are counted from 0 in reading order, so in an Arabic table the
/// first column is the one on the right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell {
    /// Tells the tables of a page apart.
    pub table: u16,
    pub row: u16,
    pub col: u16,
    /// How many rows and columns it takes up.
    pub rows: u16,
    pub cols: u16,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Line {
    /// Set by the project file; 0 before the line is saved.
    pub id: i64,
    pub bbox: BBox,
    /// What the engine read. Never changed by an edit.
    pub ocr_text: String,
    /// The current text, after any edits.
    pub text: String,
    pub confidence: f32,
    /// Words of `ocr_text` the engine was unsure of, counted from 0.
    #[serde(default)]
    pub doubts: Vec<u32>,
    /// What the doubtful words may be instead.
    #[serde(default)]
    pub guesses: Vec<Guess>,
    pub role: Role,
    pub starts_paragraph: bool,
    /// `None` leaves it to the kind of text. The first line decides for its paragraph.
    #[serde(default)]
    pub align: Option<Align>,
    #[serde(default)]
    pub bold: bool,
    pub reviewed: bool,
    /// The app added tashkeel that is not on the page.
    #[serde(default)]
    pub vowelled: bool,
    /// Its cell, when the role is [`Role::Table`]. Every cell has a line, if only an empty one.
    #[serde(default)]
    pub cell: Option<Cell>,
    /// What stands in the place of this picture instead of its part of the page.
    #[serde(default)]
    pub better: Option<Better>,
    /// What this picture shows, for people who cannot see it. `None` until a person said so.
    #[serde(default)]
    pub description: Option<Description>,
    /// Where each word of `ocr_text` begins and ends across the page. Empty when nobody knows.
    #[serde(default)]
    pub words: Vec<(f32, f32)>,
}

/// A picture that a person put in the place of one on the page. The book keeps it under its number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Better {
    pub id: i64,
    pub width: u32,
    pub height: u32,
}

/// What a picture shows, in the words of a person.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Description {
    pub text: String,
    /// It only decorates the page, so that nobody misses anything without it.
    pub decoration: bool,
}

impl Description {
    /// Without empty ones, which say nothing.
    pub fn checked(self) -> Option<Self> {
        let text =
            if self.decoration { String::new() } else { self.text.split_whitespace().collect::<Vec<_>>().join(" ") };
        (self.decoration || !text.is_empty()).then_some(Self { text, decoration: self.decoration })
    }
}

impl Line {
    /// A plain line of text that nobody has looked at yet.
    pub fn new(bbox: BBox, text: impl Into<String>) -> Self {
        let text = text.into();
        Self {
            id: 0,
            bbox,
            ocr_text: text.clone(),
            text,
            confidence: 1.0,
            doubts: Vec::new(),
            guesses: Vec::new(),
            role: Role::Body,
            starts_paragraph: false,
            align: None,
            bold: false,
            reviewed: false,
            vowelled: false,
            cell: None,
            better: None,
            description: None,
            words: Vec::new(),
        }
    }
}

impl Line {
    /// Takes words of `ocr_text` as right. Once none is in doubt any more, the line counts as reviewed.
    pub fn settle(&mut self, words: &[u32]) {
        let before = self.doubts.len();
        self.doubts.retain(|d| !words.contains(d));
        self.reviewed |= self.doubts.is_empty() && before > 0;
    }

    /// Whether this is a picture in the page and not text.
    pub fn is_picture(&self) -> bool {
        self.role == Role::Figure && self.text.is_empty() && self.ocr_text.is_empty()
    }
}

/// One page, with its lines in reading order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub index: u32,
    pub width: u32,
    pub height: u32,
    pub lines: Vec<Line>,
}
