//! Turns page images into [`alif_core::Page`]s.

mod book;
mod combine;
mod english;
mod gutters;
mod image_ops;
mod layout;
mod lens;
mod lines;
mod page;
mod pdf;
mod reader;
mod readers;
mod runtime;

pub use alif_clean::Steps;
pub use alif_core::project::Reader;
pub use book::{add_files, clean_files, draw_pages, read_waiting, PagePicture, Progress};
pub use lens::Unavailable;
pub use pdf::{open_image, Detail, PdfFile};
pub use readers::Readers;
pub use runtime::{find_folder, Runtime};
