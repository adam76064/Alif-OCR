//! Writes read pages as files other programs open.

mod book;
mod docx;
mod epub;
mod json;
mod pictures;
mod text;

pub use book::{details, look, options, set_details, set_look, set_options, Details, Digits, Options};
pub use pictures::{cut as cut_picture, small as small_picture, write_picture, PicturePdf};

use alif_core::flow::{Block, PictureLook};
use alif_core::{Page, Project};
use anyhow::{bail, Context, Result};
use book::Book;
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

/// Gives a picture of the text, as a JPEG.
type Cut<'a> = &'a dyn Fn(&PictureLook) -> Result<Vec<u8>>;

/// Saves a book. The name of the file says which kind it becomes. `font` is the name of the font for the Arabic
/// text of Word and EPUB files. A failure leaves an older file as it was.
pub fn save_book(book: &Project, path: &Path, options: &Options, font: Option<&str>) -> Result<()> {
    let kind = Kind::of(path)?;
    if kind == Kind::Pdf {
        let mut pdf = PicturePdf::create(path)?;
        for (_, id) in wanted(book, options)? {
            let page = book.page(id)?;
            // The size of the paper is not known, so the long side becomes that of A4.
            pdf.add_read(&book.image(id)?, &page, 842.0 / page.width.max(page.height) as f32)?;
        }
        return pdf.finish();
    }
    let mut out = BufWriter::new(pictures::beside(path)?);
    let cut = |look: &PictureLook| book::picture(book, look);
    match kind {
        Kind::Word => docx::write(&Book::load(book, options, font)?, &cut, &mut out)?,
        Kind::Epub => {
            let first = wanted(book, options)?.first().map(|p| p.1).filter(|_| options.cover);
            let cover = first.map(|id| book.image(id)).transpose()?;
            epub::write(&Book::load(book, options, font)?, cover, &cut, &mut out)?;
        }
        Kind::Json => out.write_all(json(book, options, usize::MAX)?.as_bytes())?,
        Kind::Text | Kind::Pdf => out.write_all(text(book, options)?.as_bytes())?,
    }
    let file = out.into_inner().map_err(|e| e.into_error())?;
    file.persist(path).with_context(|| format!("cannot save {}", path.display()))?;
    Ok(())
}

/// The beginning of a Word or EPUB file, to look at before saving: the text of as many pages of the scan as `most`,
/// one for each page when they are kept apart, and whether there is more.
pub fn beginning(book: &Project, options: &Options, most: usize) -> Result<(Vec<Vec<Block>>, bool)> {
    let all = wanted(book, options)?;
    let last = all.get(most.saturating_sub(1)).or(all.last());
    let range = all.first().zip(last).map(|(first, last)| (first.0, last.0));
    let flow = book::ready(book.flow()?, &Options { range, ..options.clone() });
    let parts = match options.same_pages {
        true => flow.by_pages().into_iter().map(|p| p.1).collect(),
        false => vec![flow.content],
    };
    Ok((parts, all.len() > most))
}

/// What a text file of the book holds.
pub fn text(book: &Project, options: &Options) -> Result<String> {
    Ok(text::text(book::ready(book.flow()?, options), options.same_pages))
}

/// What a JSON file of the book holds, with no more pages than `most`.
pub fn json(book: &Project, options: &Options, most: usize) -> Result<String> {
    let pages = wanted(book, options)?.into_iter().take(most).map(|(n, id)| Ok((n, book.page(id)?)));
    json::json(&book.title()?, &details(book)?, &pages.collect::<Result<Vec<(u32, Page)>>>()?, options)
}

/// Saves the pictures of the pages into a folder, named by their places in the book.
pub fn save_pictures(book: &Project, folder: &Path, options: &Options) -> Result<()> {
    std::fs::create_dir_all(folder).with_context(|| format!("cannot make the folder {}", folder.display()))?;
    for (n, id) in wanted(book, options)? {
        let path = folder.join(format!("{n:04}.jpg"));
        std::fs::write(&path, book.image(id)?).with_context(|| format!("cannot save {}", path.display()))?;
    }
    Ok(())
}

/// The places in the book, counted from 1, and the numbers of the pages the person wants in the file.
fn wanted(book: &Project, options: &Options) -> Result<Vec<(u32, i64)>> {
    let all = book.pages()?.into_iter().enumerate().map(|(i, p)| (i as u32 + 1, p.id));
    Ok(all.filter(|p| options.has(p.0)).collect())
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
        let new = NewPage {
            image: b"better".into(),
            width: 200,
            height: 100,
            error: None,
            printed: vec![],
            shape: Default::default(),
            sideways: false,
        };
        book.set_picture(line, Some(&new)).unwrap();
        for (name, inside) in [("a.docx", "word/media/picture1.jpg"), ("a.epub", "OEBPS/picture1.jpg")] {
            let path = dir.path().join(name);
            save_book(&book, &path, &Options::default(), None).unwrap();
            let mut zip = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
            assert_eq!(std::io::read_to_string(zip.by_name(inside).unwrap()).unwrap(), "better");
        }
    }
}
