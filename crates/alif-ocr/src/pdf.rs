use crate::fonts::{Missing, StandIn};
use alif_core::project::PrintedWord;
use alif_core::BBox;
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

    /// The words written on a page that is not a scan, for a picture of it `width` pixels wide.
    pub fn words(&self, index: usize, width: u32) -> Result<Vec<PrintedWord>, PdfiumError> {
        let page = self.document.pages().get(index as _)?;
        if is_picture(&page) {
            return Ok(Vec::new());
        }
        let config = PdfRenderConfig::new().scale_page_by_factor(width as f32 / page.width().value);
        let text = page.text()?;
        let mut words: Vec<PrintedWord> = Vec::new();
        // The last letter's sides and line, while its word can still go on.
        let mut open: Option<(f32, f32, f32)> = None;
        for c in text.chars().iter() {
            let letter = c.unicode_char().filter(|c| !c.is_whitespace() && !c.is_control());
            let shown = c.text_object().is_ok_and(|o| o.is_visible());
            let (Some(letter), true, Ok(area), Ok((_, line))) = (letter, shown, c.loose_bounds(), c.origin()) else {
                open = None;
                continue;
            };
            let a = page.points_to_pixels(area.left(), area.bottom(), &config)?;
            let b = page.points_to_pixels(area.right(), area.top(), &config)?;
            let bbox = BBox::new(a.0.min(b.0) as f32, a.1.min(b.1) as f32, a.0.max(b.0) as f32, a.1.max(b.1) as f32);
            let gap = 0.2 * c.scaled_font_size().value;
            let near = open.is_some_and(|(left, right, y)| {
                (y - line.value).abs() < gap && area.left().value < right + gap && area.right().value > left - gap
            });
            match words.last_mut() {
                Some(word) if near => {
                    word.text.push(letter);
                    word.bbox = word.bbox.union(&bbox);
                }
                _ => words.push(PrintedWord { text: letter.into(), bbox }),
            }
            open = Some((area.left().value, area.right().value, line.value));
        }
        Ok(words)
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

/// Whether a picture fills most of the page, as in a scan.
fn is_picture(page: &PdfPage) -> bool {
    let all = page.width().value * page.height().value;
    page.objects()
        .iter()
        .filter(|o| o.as_image_object().is_some())
        .any(|o| o.bounds().is_ok_and(|b| b.width().value * b.height().value > 0.5 * all))
}

fn reason(e: &PdfiumError) -> &'static str {
    match e {
        PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError) => "this PDF needs a password",
        PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::FileError) => "this file cannot be opened",
        _ => "this PDF is damaged",
    }
}
