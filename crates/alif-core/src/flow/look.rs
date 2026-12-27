//! How the whole book looks: one look for each kind of text, and the paper.

use crate::Align;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BookLook {
    pub styles: Styles,
    pub paper: Paper,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Styles {
    pub body: StyleLook,
    pub heading1: StyleLook,
    pub heading2: StyleLook,
    pub heading3: StyleLook,
    pub quote: StyleLook,
    pub verse: StyleLook,
    pub note: StyleLook,
    pub caption: StyleLook,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StyleLook {
    /// Without one, the font of the book.
    pub font: Option<String>,
    /// In points.
    pub size: f32,
    /// The height of a line, where 1 is what the font asks for.
    pub gap: f32,
    pub align: Align,
    /// As in `#9c2f22`; without one, black.
    pub color: Option<String>,
    pub bold: bool,
    pub italic: bool,
    /// The space after a paragraph, in points.
    pub after: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Paper {
    /// "A4", "A5" or "B5".
    pub size: String,
    /// In centimetres.
    pub margin: f32,
    /// The title of the book at the top of every page.
    pub running: bool,
    pub numbers: bool,
    /// The notes are counted anew on every page, as is usual in print.
    pub notes_by_page: bool,
}

impl Paper {
    /// Its width and height in centimetres.
    pub fn centimetres(&self) -> (f32, f32) {
        match self.size.as_str() {
            "A5" => (14.8, 21.0),
            "B5" => (17.6, 25.0),
            _ => (21.0, 29.7),
        }
    }
}

impl Default for Paper {
    fn default() -> Self {
        Self { size: "A4".into(), margin: 2.0, running: false, numbers: true, notes_by_page: true }
    }
}

impl Default for StyleLook {
    fn default() -> Self {
        Self {
            font: None,
            size: 15.0,
            gap: 1.25,
            align: Align::Justify,
            color: None,
            bold: false,
            italic: false,
            after: 6.0,
        }
    }
}

impl Default for Styles {
    fn default() -> Self {
        let body = StyleLook::default();
        let heading = |size| StyleLook { size, bold: true, align: Align::Start, after: 8.0, ..StyleLook::default() };
        Self {
            heading1: heading(20.0),
            heading2: heading(18.0),
            heading3: heading(16.0),
            quote: StyleLook { size: 14.0, ..body.clone() },
            verse: StyleLook { align: Align::Center, after: 3.0, ..body.clone() },
            note: StyleLook { size: 12.0, after: 2.0, ..body.clone() },
            caption: StyleLook { size: 13.0, align: Align::Center, ..body.clone() },
            body,
        }
    }
}
