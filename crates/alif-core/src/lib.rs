//! The page model, text order and project file of Alif-OCR.
//! Nothing here knows about OCR engines or screens.

pub mod bidi;
pub mod geom;
pub mod model;
pub mod order;
pub mod project;

pub use geom::BBox;
pub use model::{Line, Page, Role};
pub use project::Project;
