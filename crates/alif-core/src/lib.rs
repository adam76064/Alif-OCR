//! The page model, text order and project file of Alif-OCR.
//! Nothing here knows about OCR engines or screens.

pub mod bidi;
pub mod blocks;
pub mod checks;
pub mod flow;
pub mod geom;
pub mod hadith;
pub mod headers;
pub mod model;
pub mod notes;
pub mod order;
pub mod paragraphs;
pub mod places;
pub mod poems;
pub mod project;
pub mod quran;
pub mod search;
pub mod shape;
pub mod spelling;
pub mod table;
pub mod tongue;
pub mod verse;

pub use flow::Flow;
pub use geom::BBox;
pub use model::{Align, Better, Cell, Description, Line, Page, Role};
pub use notes::{link_notes, Note, PageText};
pub use paragraphs::{paragraphs, Paragraph, Picture};
pub use project::{NewPage, Project};
pub use shape::Shape;
pub use spelling::{Guess, Speller};
pub use tongue::Tongue;
