//! Writes read pages as files other programs open.

mod docx;
mod epub;
mod json;
mod pictures;
mod text;

pub use pictures::{cut as cut_picture, small as small_picture, write_picture, PicturePdf};

use alif_core::{Picture, Project};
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
    /// Whether the font of the text can be chosen.
    pub fn has_font(self) -> bool {
        matches!(self, Self::Word | Self::Epub)
    }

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

/// Gives a picture of a page, told by the place of the page in the book, as a JPEG.
type Cut<'a> = &'a dyn Fn(usize, &Picture) -> Result<Vec<u8>>;

/// Saves a book. The name of the file says which kind it becomes. `font` is the name of the font for the Arabic
/// text of Word and EPUB files. A failure leaves an older file as it was.
pub fn save_book(book: &Project, path: &Path, font: Option<&str>) -> Result<()> {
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
    let cut = |page: usize, picture: &Picture| match picture.better {
        Some(better) => book.picture(better.id),
        None => pictures::cut(&book.image(ids[page])?, &picture.place),
    };
    match kind {
        Kind::Word => docx::write(&pages, font, &cut, &mut out)?,
        Kind::Epub => epub::write(&title, &pages, font, &cut, &mut out)?,
        Kind::Json => out.write_all(json::json(&title, &pages)?.as_bytes())?,
        Kind::Text | Kind::Pdf => out.write_all(text::text(&pages).as_bytes())?,
    }
    let file = out.into_inner().map_err(|e| e.into_error())?;
    file.persist(path).with_context(|| format!("cannot save {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use alif_core::{project::Reader, BBox, Line, NewPage, Role};

    #[test]
    fn a_better_picture_is_saved_instead_of_the_page_s_own() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = Project::create(&dir.path().join("a.alif"), "t").unwrap();
        let page = book.add_page(b"not needed", 100, 100, Reader::Offline).unwrap();
        let picture = Line { role: Role::Figure, ..Line::new(BBox::new(0., 0., 50., 50.), "") };
        book.set_page_result(page, "test", &[picture]).unwrap();
        let line = book.page(page).unwrap().lines[0].id;
        let new = NewPage { image: b"better".into(), width: 200, height: 100, error: None, printed: vec![], shape: Default::default(), sideways: false };
        book.set_picture(line, Some(&new)).unwrap();
        for (name, inside) in [("a.docx", "word/media/picture1.jpg"), ("a.epub", "OEBPS/picture1.jpg")] {
            let path = dir.path().join(name);
            save_book(&book, &path, None).unwrap();
            let mut zip = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
            assert_eq!(std::io::read_to_string(zip.by_name(inside).unwrap()).unwrap(), "better");
        }
    }
}
