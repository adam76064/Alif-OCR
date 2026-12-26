//! The page model, text order and project file of Alif-OCR.
//! Nothing here knows about OCR engines or screens.

pub mod bidi;
pub mod geom;
pub mod hadith;
pub mod headers;
pub mod model;
pub mod notes;
pub mod order;
pub mod paragraphs;
pub mod project;
pub mod quran;
pub mod spelling;
pub mod table;
pub mod verse;

pub use geom::BBox;
pub use model::{Align, Better, Cell, Line, Page, Role};
pub use notes::{link_notes, Note, PageText};
pub use paragraphs::{paragraphs, Paragraph, Picture};
pub use project::{NewPage, Project};
pub use spelling::{Guess, Speller};
