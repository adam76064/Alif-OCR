//! Writes read pages as files other programs open.

mod docx;
mod epub;
mod json;
mod pictures;
mod text;

pub use pictures::{write_picture, PicturePdf};

use alif_core::{BBox, Project};
use anyhow::{bail, Context, Result};
use std::io::{BufWriter, Write};
use std::path::Path;

/// The kinds of files a book can be saved as.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Word,
    /// The page pictures with their text hidden behind them.
    Pdf,
    Epub,
    Text,
    /// Every line with its place on the page, for other programs.
    Json,
}

impl Kind {
    /// The kind a file name ends with.
    pub fn of(path: &Path) -> Result<Self> {
        Ok(match path.extension().and_then(|e| e.to_str()).map(str::to_lowercase).as_deref() {
            Some("docx") => Self::Word,
            Some("pdf") => Self::Pdf,
            Some("epub") => Self::Epub,
            Some("txt") => Self::Text,
            Some("json") => Self::Json,
            _ => bail!("the file name must end in .docx, .pdf, .epub, .txt or .json"),
        })
    }
}

/// Cuts a picture out of a page, given by its place in the book, as a JPEG.
type Cut<'a> = &'a dyn Fn(usize, &BBox) -> Result<Vec<u8>>;

/// Saves a book. The name of the file says which kind it becomes. A failure leaves an older file as it was.
pub fn save_book(book: &Project, path: &Path) -> Result<()> {
    let kind = Kind::of(path)?;
    let ids: Vec<i64> = book.pages()?.iter().map(|p| p.id).collect();
    if kind == Kind::Pdf {
        let mut pdf = PicturePdf::create(path)?;
        for id in ids {
            let page = book.page(id)?;
            // The size of the paper is not known, so the long side becomes that of A4.
            pdf.add_read(&book.image(id)?, &page, 842.0 / page.width.max(page.height) as f32)?;
        }
        return pdf.finish();
    }
    let (title, pages) = (book.title()?, ids.iter().map(|&id| book.page(id)).collect::<Result<Vec<_>>>()?);
    let mut out = BufWriter::new(pictures::beside(path)?);
    let cut = |page: usize, place: &BBox| pictures::cut(&book.image(ids[page])?, place);
    match kind {
        Kind::Word => docx::write(&pages, &cut, &mut out)?,
        Kind::Epub => epub::write(&title, &pages, &cut, &mut out)?,
        Kind::Json => out.write_all(json::json(&title, &pages)?.as_bytes())?,
        Kind::Text | Kind::Pdf => out.write_all(text::text(&pages).as_bytes())?,
    }
    let file = out.into_inner().map_err(|e| e.into_error())?;
    file.persist(path).with_context(|| format!("cannot save {}", path.display()))?;
    Ok(())
}
