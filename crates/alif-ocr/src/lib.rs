//! Turns page images into [`alif_core::Page`]s.

mod book;
mod english;
mod image_ops;
mod layout;
mod lines;
mod page;
mod pdf;
mod reader;
mod runtime;

pub use alif_clean::Steps;
pub use book::{add_files, clean_files, draw_pages, read_waiting, PagePicture, Progress};
pub use page::WaraqaEngine;
pub use pdf::{open_image, Detail, PdfFile};
pub use runtime::{find_folder, Runtime};

use alif_core::Page;
use anyhow::Result;
use image::GrayImage;

/// Anything that can read a page: the built-in models, ScreenAI, Google Lens...
pub trait Engine: Send {
    /// Short name stored with every page it reads.
    fn name(&self) -> &str;
    fn read_page(&mut self, image: &GrayImage) -> Result<Page>;
}
