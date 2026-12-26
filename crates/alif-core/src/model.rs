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
        }
    }

    pub fn parse(s: &str) -> Option<Role> {
        serde_json::from_value(serde_json::Value::String(s.to_owned())).ok()
    }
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
    pub role: Role,
    pub starts_paragraph: bool,
    pub reviewed: bool,
}

/// One page, with its lines in reading order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub index: u32,
    pub width: u32,
    pub height: u32,
    pub lines: Vec<Line>,
}
