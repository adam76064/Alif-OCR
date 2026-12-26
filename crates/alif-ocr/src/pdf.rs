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
    Ok(LIBRARY.get_or_init(|| Pdfium::new(bindings)))
}

pub struct PdfFile {
    document: PdfDocument<'static>,
}

impl PdfFile {
    /// `runtime` is the folder that holds the PDFium library.
    pub fn open(path: &Path, runtime: &Path) -> Result<Self> {
        let document = pdfium(runtime)?
            .load_pdf_from_file(path, None)
            .map_err(|e| anyhow!("cannot open {}: {e}", path.display()))?;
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
        let bitmap = page.render_with_config(&config).map_err(|e| anyhow!("page {}: {e}", index + 1))?;
        let (w, h) = (bitmap.width() as u32, bitmap.height() as u32);
        let pixels = bitmap.as_rgba_bytes().chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        RgbImage::from_raw(w, h, pixels).with_context(|| format!("page {}: unexpected image size", index + 1))
    }
}

/// Opens a picture of a page. Clear parts become white paper.
pub fn open_image(path: &Path) -> Result<RgbImage> {
    let image = image::ImageReader::open(path)
        .with_context(|| format!("cannot open {}", path.display()))?
        .with_guessed_format()?
        .decode()
        .with_context(|| format!("cannot read the picture {}", path.display()))?;
    if !image.color().has_alpha() {
        return Ok(image.into_rgb8());
    }
    let pixels = image.into_rgba8();
    Ok(RgbImage::from_fn(pixels.width(), pixels.height(), |x, y| {
        let [r, g, b, a] = pixels.get_pixel(x, y).0;
        image::Rgb([r, g, b].map(|v| ((v as u32 * a as u32 + 255 * (255 - a as u32)) / 255) as u8))
    }))
}
