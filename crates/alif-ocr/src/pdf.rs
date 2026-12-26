use crate::fonts::{Missing, StandIn};
use anyhow::{anyhow, Context, Result};
use image::RgbImage;
use pdfium_render::prelude::*;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

/// How finely pages of a PDF are drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Detail {
    pub dpi: f32,
    pub max_side: f32,
}

impl Detail {
    /// Enough for small print and tashkeel, and still quick on a weak computer.
    pub const READING: Detail = Detail { dpi: 200.0, max_side: 2200.0 };
    /// For pages that are kept to look at or print.
    pub const KEEPING: Detail = Detail { dpi: 300.0, max_side: 3600.0 };
}

/// PDFium can only be loaded once in a program.
fn pdfium(folder: &Path) -> Result<&'static Pdfium> {
    static LIBRARY: OnceLock<Pdfium> = OnceLock::new();
    static LOADING: Mutex<()> = Mutex::new(());
    let _guard = LOADING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(p) = LIBRARY.get() {
        return Ok(p);
    }
    let path = Pdfium::pdfium_platform_library_name_at_path(folder);
    let bindings =
        Pdfium::bind_to_library(&path).map_err(|e| anyhow!("cannot load the PDF library {}: {e}", path.display()))?;
    let mut library = Pdfium::new(bindings);
    library.set_custom_font_provider(Box::new(StandIn));
    Ok(LIBRARY.get_or_init(|| library))
}

pub struct PdfFile {
    document: PdfDocument<'static>,
}

impl PdfFile {
    /// `runtime` is the folder that holds the PDFium library.
    pub fn open(path: &Path, runtime: &Path) -> Result<Self> {
        let document = pdfium(runtime)?
            .load_pdf_from_file(path, None)
            .map_err(|e| anyhow!("{}: {}", reason(&e), path.display()))?;
        Ok(Self { document })
    }

    pub fn page_count(&self) -> usize {
        self.document.pages().len() as usize
    }

    /// The page's width and height on paper, in points (1/72 inch).
    pub fn size(&self, index: usize) -> Result<(f32, f32)> {
        let page = self.document.pages().get(index as _).map_err(|e| anyhow!("page {}: {e}", index + 1))?;
        Ok((page.width().value, page.height().value))
    }

    /// Draws a page, counted from 0.
    pub fn render(&self, index: usize, detail: Detail) -> Result<RgbImage> {
        let page = self.document.pages().get(index as _).map_err(|e| anyhow!("page {}: {e}", index + 1))?;
        let long = page.width().value.max(page.height().value).max(1.0);
        let scale = (detail.dpi / 72.0).min(detail.max_side / long);
        let config = PdfRenderConfig::new().scale_page_by_factor(scale);
        // A page without readable text has nothing to replace.
        let missing = Missing::hide(&page, &config, scale).ok();
        let bitmap = page.render_with_config(&config).map_err(|e| anyhow!("page {}: {e}", index + 1))?;
        let (w, h) = (bitmap.width() as u32, bitmap.height() as u32);
        let pixels = bitmap.as_rgba_bytes().chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        let image = RgbImage::from_raw(w, h, pixels);
        let mut image = image.with_context(|| format!("page {}: unexpected image size", index + 1))?;
        if let Some(missing) = missing {
            missing.draw(&mut image);
        }
        Ok(image)
    }
}

fn reason(e: &PdfiumError) -> &'static str {
    match e {
        PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError) => "this PDF needs a password",
        PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::FileError) => "this file cannot be opened",
        _ => "this PDF is damaged",
    }
}
