use anyhow::{anyhow, Context, Result};
use image::GrayImage;
use pdfium_render::prelude::*;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

// Enough for small print and tashkeel, and still quick on a weak computer.
const DPI: f32 = 200.0;
const MAX_SIDE: f32 = 2200.0;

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

    /// Draws a page, counted from 0, at reading size.
    pub fn render(&self, index: usize) -> Result<GrayImage> {
        let page = self.document.pages().get(index as _).map_err(|e| anyhow!("page {}: {e}", index + 1))?;
        let long = page.width().value.max(page.height().value).max(1.0);
        let scale = (DPI / 72.0).min(MAX_SIDE / long);
        let config = PdfRenderConfig::new().scale_page_by_factor(scale);
        let bitmap = page.render_with_config(&config).map_err(|e| anyhow!("page {}: {e}", index + 1))?;
        let (w, h) = (bitmap.width() as u32, bitmap.height() as u32);
        let gray = bitmap
            .as_rgba_bytes()
            .chunks_exact(4)
            .map(|p| ((p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114 + 500) / 1000) as u8)
            .collect();
        GrayImage::from_raw(w, h, gray).with_context(|| format!("page {}: unexpected image size", index + 1))
    }
}

/// Opens a picture of a page. Clear parts become white paper.
pub fn open_image(path: &Path) -> Result<GrayImage> {
    let image = image::ImageReader::open(path)
        .with_context(|| format!("cannot open {}", path.display()))?
        .with_guessed_format()?
        .decode()
        .with_context(|| format!("cannot read the picture {}", path.display()))?;
    if !image.color().has_alpha() {
        return Ok(image.into_luma8());
    }
    let pixels = image.into_luma_alpha8();
    Ok(GrayImage::from_fn(pixels.width(), pixels.height(), |x, y| {
        let [l, a] = pixels.get_pixel(x, y).0;
        image::Luma([((l as u32 * a as u32 + 255 * (255 - a as u32)) / 255) as u8])
    }))
}
