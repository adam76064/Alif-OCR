//! Writes read pages as files other programs open.

mod docx;
mod pictures;
mod text;

pub use docx::write_docx;
pub use pictures::{write_picture, PicturePdf};
pub use text::{paragraphs, write_text, Paragraph};
