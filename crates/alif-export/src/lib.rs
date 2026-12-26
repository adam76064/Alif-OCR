//! Writes read pages as files other programs open.

mod docx;
mod text;

pub use docx::write_docx;
pub use text::{paragraphs, write_text, Paragraph};
