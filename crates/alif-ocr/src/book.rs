//! Puts files into a project and reads its pages, one at a time, saving each as it is done.

use crate::lens::Unavailable;
use crate::pdf::{open_image, Detail, PdfFile};
use alif_clean::Steps;
use alif_core::project::Reader;
use alif_core::{Page, Project};
use alif_export::{write_picture, PicturePdf};
use anyhow::{anyhow, bail, Context, Result};
use image::codecs::jpeg::JpegEncoder;
use image::{GrayImage, Luma, RgbImage};
use std::path::{Path, PathBuf};

/// Told after every page: how many are done, and of how many. Return `false` to stop.
pub type Progress<'a> = &'a mut dyn FnMut(usize, usize) -> bool;

/// One page picture on its way into a book or a cleaned file.
pub struct PagePicture {
    pub image: RgbImage,
    /// Paper size of one pixel, in points (1/72 inch).
    pub points_per_pixel: f32,
}

/// Draws every page of the PDFs and pictures, cleans it if asked, and hands it on in book order.
/// A page that cannot be drawn is handed on as an error. Returns `false` if it was stopped.
pub fn draw_pages(
    files: &[PathBuf],
    runtime: &Path,
    detail: Detail,
    steps: Option<&Steps>,
    progress: Progress,
    take: &mut dyn FnMut(Result<PagePicture>) -> Result<()>,
) -> Result<bool> {
    // Open everything first, so a wrong file is reported before any work is done.
    let mut sources = Vec::new();
    for path in files {
        let pdf = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
        sources.push((path, if pdf { Some(PdfFile::open(path, runtime)?) } else { None }));
    }
    let pages: Vec<_> =
        sources.iter().flat_map(|s| (0..s.1.as_ref().map_or(1, PdfFile::page_count)).map(move |i| (s, i))).collect();
    // A few at once, so cleaning uses every core without filling the memory of a small computer.
    let at_once = std::thread::available_parallelism().map_or(1, |n| n.get()).min(4);
    let mut done = 0;
    for group in pages.chunks(at_once) {
        let mut drawn = Vec::new();
        for ((path, pdf), i) in group {
            drawn.push(match pdf {
                Some(pdf) => pdf.render(*i, detail).and_then(|image| {
                    let points_per_pixel = pdf.size(*i)?.0 / image.width() as f32;
                    Ok(PagePicture { image, points_per_pixel })
                }),
                // Pictures rarely know their real size, so their long side becomes that of A4.
                None => open_image(path).map(|image| {
                    let points_per_pixel = 842.0 / image.width().max(image.height()) as f32;
                    PagePicture { image, points_per_pixel }
                }),
            });
        }
        let cleaned: Vec<Vec<Result<PagePicture>>> = std::thread::scope(|scope| {
            let work: Vec<_> = drawn.into_iter().map(|page| scope.spawn(move || clean_one(page, steps))).collect();
            work.into_iter().map(|w| w.join().unwrap_or_else(|_| vec![Err(anyhow!("cleaning failed"))])).collect()
        });
        for page in cleaned {
            page.into_iter().try_for_each(&mut *take)?;
            done += 1;
            if !progress(done, pages.len()) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn clean_one(page: Result<PagePicture>, steps: Option<&Steps>) -> Vec<Result<PagePicture>> {
    match (page, steps) {
        (Ok(PagePicture { image, points_per_pixel }), Some(steps)) => alif_clean::clean(image, steps)
            .into_iter()
            .map(|image| Ok(PagePicture { image, points_per_pixel }))
            .collect(),
        (page, _) => vec![page],
    }
}

/// Cleans PDFs and pictures without reading them. `to` is a PDF, or a folder that gets one picture
/// a page. Returns `false` if it was stopped.
pub fn clean_files(files: &[PathBuf], to: &Path, runtime: &Path, steps: &Steps, progress: Progress) -> Result<bool> {
    let same = |file: &PathBuf| to.canonicalize().is_ok_and(|to| file.canonicalize().is_ok_and(|f| f == to));
    if files.iter().any(same) {
        bail!("choose another name, so the original file is kept");
    }
    if to.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
        let mut pdf = PicturePdf::create(to)?;
        let done = draw_pages(files, runtime, Detail::KEEPING, Some(steps), progress, &mut |page| {
            let page = page?;
            pdf.add(&page.image, page.points_per_pixel)
        })?;
        if done {
            pdf.finish()?;
        }
        return Ok(done);
    }
    std::fs::create_dir_all(to).with_context(|| format!("cannot make the folder {}", to.display()))?;
    let mut number = 0;
    draw_pages(files, runtime, Detail::KEEPING, Some(steps), progress, &mut |page| {
        number += 1;
        write_picture(&page?.image, to, number)
    })
}

/// Adds every page of the PDFs and pictures to the project. A page that cannot be drawn is added
/// empty with its error, so the page numbers stay right. Returns `false` if it was stopped.
pub fn add_files(
    project: &mut Project,
    files: &[PathBuf],
    runtime: &Path,
    steps: Option<&Steps>,
    reader: Reader,
    progress: Progress,
) -> Result<bool> {
    draw_pages(files, runtime, Detail::READING, steps, progress, &mut |page| {
        match page {
            Ok(page) => drop(add_page(project, &image::imageops::grayscale(&page.image), reader)?),
            Err(e) => {
                let id = add_page(project, &GrayImage::from_pixel(827, 1169, Luma([255])), reader)?;
                project.set_page_error(id, &format!("{e:#}"))?;
            }
        }
        Ok(())
    })
}

fn add_page(project: &mut Project, image: &GrayImage, reader: Reader) -> Result<i64> {
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 90).encode_image(image)?;
    project.add_page(&jpeg, image.width(), image.height(), reader)
}

/// Reads every waiting page with `read`, which is usually [`Readers::read`]. A page that fails is
/// marked and the rest go on, but if Google cannot be reached the work stops with that error and
/// the pages keep waiting. Returns `false` if it was stopped; calling it again carries on.
pub fn read_waiting(
    project: &mut Project,
    read: &mut dyn FnMut(Reader, &GrayImage) -> Result<(&'static str, Page)>,
    progress: Progress,
) -> Result<bool> {
    let pages = project.pages()?;
    let total = pages.len();
    let waiting: Vec<(i64, Reader)> = pages.iter().filter_map(|p| Some((p.id, p.wanted?))).collect();
    let mut done = total - waiting.len();
    for (id, reader) in waiting {
        let image = image::load_from_memory(&project.image(id)?).context("a saved page image is damaged");
        match image.and_then(|i| read(reader, &i.into_luma8())) {
            Ok((engine, page)) => project.set_page_result(id, engine, &page.lines)?,
            Err(e) if e.is::<Unavailable>() => return Err(e),
            Err(e) => project.set_page_error(id, &format!("{e:#}"))?,
        }
        done += 1;
        if !progress(done, total) {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fails on pages 30 pixels wide.
    fn fake(_: Reader, image: &GrayImage) -> Result<(&'static str, Page)> {
        anyhow::ensure!(image.width() != 30, "cannot read this");
        Ok(("fake", Page { index: 0, width: image.width(), height: image.height(), lines: Vec::new() }))
    }

    #[test]
    fn pages_keep_waiting_when_google_cannot_be_reached() {
        let dir = tempfile::tempdir().unwrap();
        let mut project = Project::create(&dir.path().join("a.alif"), "x").unwrap();
        for reader in [Reader::Offline, Reader::Lens, Reader::Lens] {
            add_page(&mut project, &GrayImage::from_pixel(20, 20, Luma([255])), reader).unwrap();
        }
        let mut read = |reader, image: &GrayImage| match reader {
            Reader::Lens => Err(anyhow!(Unavailable("no network".into()))),
            Reader::Offline => fake(reader, image),
        };
        assert!(read_waiting(&mut project, &mut read, &mut |_, _| true).is_err());
        let wanted: Vec<_> = project.pages().unwrap().into_iter().map(|p| (p.wanted, p.error)).collect();
        assert_eq!(wanted, [(None, None), (Some(Reader::Lens), None), (Some(Reader::Lens), None)]);
        project.want_offline_only().unwrap();
        assert!(read_waiting(&mut project, &mut read, &mut |_, _| true).unwrap());
    }

    #[test]
    fn cleaning_never_replaces_the_original_and_can_be_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.png");
        GrayImage::from_pixel(80, 90, Luma([255])).save(&file).unwrap();
        let (files, steps, pdf) = ([file.clone(), file.clone()], Steps::default(), dir.path().join("b.pdf"));
        assert!(clean_files(&files, &file, dir.path(), &steps, &mut |_, _| true).is_err());
        assert!(!clean_files(&files, &pdf, dir.path(), &steps, &mut |_, _| false).unwrap());
        assert!(!pdf.exists());
        assert!(clean_files(&files, &pdf, dir.path(), &steps, &mut |_, _| true).unwrap());
        assert!(pdf.exists());
    }

    #[test]
    fn stopping_and_failing_pages_do_not_lose_the_others() {
        let dir = tempfile::tempdir().unwrap();
        let files: Vec<PathBuf> = [20u32, 30, 40]
            .iter()
            .map(|w| {
                let path = dir.path().join(format!("صفحة {w}.png"));
                GrayImage::from_pixel(*w, 20, Luma([255])).save(&path).unwrap();
                path
            })
            .collect();
        let path = dir.path().join("كتاب.alif");
        let mut project = Project::create(&path, "x").unwrap();
        assert!(add_files(&mut project, &files, dir.path(), None, Reader::Offline, &mut |_, _| true).unwrap());
        assert!(!read_waiting(&mut project, &mut fake, &mut |_, _| false).unwrap());
        drop(project);

        let mut project = Project::open(&path).unwrap();
        let mut seen = Vec::new();
        assert!(read_waiting(&mut project, &mut fake, &mut |a, b| {
            seen.push((a, b));
            true
        })
        .unwrap());
        assert_eq!(seen, [(2, 3), (3, 3)]);
        let pages = project.pages().unwrap();
        assert!(pages[0].engine.is_some() && pages[2].engine.is_some());
        assert_eq!(pages[1].error.as_deref(), Some("cannot read this"));
    }
}
