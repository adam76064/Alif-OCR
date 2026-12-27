//! Puts files into a project and reads its pages, one at a time, saving each as it is done.

use crate::lens::Unavailable;
use crate::pdf::{Detail, PdfFile};
use crate::picture::{on_white, open_picture, page_count};
use crate::printed::settle;
use alif_clean::Steps;
use alif_core::project::{PrintedWord, Reader};
use alif_core::quran::correct_sure;
use alif_core::{NewPage, Page, Project};
use alif_export::{write_picture, PicturePdf};
use anyhow::{anyhow, bail, ensure, Context, Result};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{GrayImage, ImageBuffer, Luma, PixelWithColorType, Rgb, RgbImage};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The first and the last page of a part of the files, counted from 1 through all of them.
pub type PageRange = (usize, usize);

/// Told after every page: how many are done, and of how many. Return `false` to stop.
pub type Progress<'a> = &'a mut dyn FnMut(usize, usize) -> bool;

/// One page picture on its way into a book or a cleaned file.
pub struct PagePicture {
    pub image: RgbImage,
    /// Paper size of one pixel, in points (1/72 inch).
    pub points_per_pixel: f32,
    /// The words inside a digital PDF.
    pub printed: Vec<PrintedWord>,
}

/// How many pages the PDFs and pictures have, before facing pages are split.
pub fn count_pages(files: &[PathBuf], runtime: &Path) -> Result<usize> {
    let count = |path: &PathBuf| {
        let pdf = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
        if pdf {
            PdfFile::open(path, runtime).map(|p| p.page_count())
        } else {
            page_count(path)
        }
    };
    files.iter().map(count).sum()
}

/// Draws every page of the PDFs and pictures, cleans it if asked, and hands it on in book order.
/// A page that cannot be drawn is handed on as an error. One page can become two, which are handed
/// on together. Of the pages in `only`, or of all when it is empty, the first `skip` are passed over. Returns
/// `false` if it was stopped.
#[allow(clippy::too_many_arguments)]
pub fn draw_pages(
    files: &[PathBuf],
    runtime: &Path,
    detail: Detail,
    steps: Option<&Steps>,
    only: &[PageRange],
    skip: usize,
    progress: Progress,
    take: &mut dyn FnMut(Vec<Result<PagePicture>>) -> Result<()>,
) -> Result<bool> {
    // Open everything first, so a wrong file is reported before any work is done.
    let mut sources = Vec::new();
    for path in files {
        let pdf = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
        let pdf = if pdf { Some(PdfFile::open(path, runtime)?) } else { None };
        let count = pdf.as_ref().map_or_else(|| page_count(path), |p| Ok(p.page_count()))?;
        sources.push((path, pdf, count));
    }
    let pages = sources.iter().flat_map(|s| (0..s.2).map(move |i| (s, i))).enumerate();
    let chosen = |n: usize| only.is_empty() || only.iter().any(|&(from, to)| from <= n && n <= to);
    let pages: Vec<_> = pages.filter(|(n, _)| chosen(n + 1)).map(|(_, page)| page).collect();
    ensure!(!pages.is_empty(), "the files do not have these pages");
    // A few at once, so cleaning uses every core without filling the memory of a small computer.
    let at_once = std::thread::available_parallelism().map_or(1, |n| n.get()).min(4);
    let mut done = skip.min(pages.len());
    for group in pages[done..].chunks(at_once) {
        let mut drawn = Vec::new();
        for ((path, pdf, _), i) in group {
            drawn.push(match pdf {
                Some(pdf) => pdf.render(*i, detail).and_then(|image| {
                    let points_per_pixel = pdf.size(*i)?.0 / image.width() as f32;
                    // Without its words a page is read like any other. Cleaning alone has no use for them.
                    let reading = detail == Detail::READING;
                    let printed = if reading { pdf.words(*i, image.width()).unwrap_or_default() } else { Vec::new() };
                    Ok(PagePicture { image, points_per_pixel, printed })
                }),
                // Pictures rarely know their real size, so their long side becomes that of A4.
                None => open_picture(path, *i).map(|image| {
                    let points_per_pixel = 842.0 / image.width().max(image.height()) as f32;
                    PagePicture { image, points_per_pixel, printed: Vec::new() }
                }),
            });
        }
        let cleaned: Vec<Vec<Result<PagePicture>>> = std::thread::scope(|scope| {
            let work: Vec<_> = drawn.into_iter().map(|page| scope.spawn(move || clean_one(page, steps))).collect();
            work.into_iter().map(|w| w.join().unwrap_or_else(|_| vec![Err(anyhow!("cleaning failed"))])).collect()
        });
        for page in cleaned {
            take(page)?;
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
        // A digital page is straight and clean already, unless two pages of a book stand side by side on it.
        (Ok(page), Some(_)) if !page.printed.is_empty() && page.image.width() <= page.image.height() => vec![Ok(page)],
        (Ok(PagePicture { image, points_per_pixel, .. }), Some(steps)) => alif_clean::clean(image, steps)
            .into_iter()
            .map(|image| Ok(PagePicture { image, points_per_pixel, printed: Vec::new() }))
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
        let done = draw_pages(files, runtime, Detail::KEEPING, Some(steps), &[], 0, progress, &mut |pages| {
            pages.into_iter().try_for_each(|page| {
                let page = page?;
                pdf.add(&page.image, page.points_per_pixel)
            })
        })?;
        if done {
            pdf.finish()?;
        }
        return Ok(done);
    }
    std::fs::create_dir_all(to).with_context(|| format!("cannot make the folder {}", to.display()))?;
    let mut number = 0;
    draw_pages(files, runtime, Detail::KEEPING, Some(steps), &[], 0, progress, &mut |pages| {
        pages.into_iter().try_for_each(|page| {
            number += 1;
            write_picture(&page?.image, to, number)
        })
    })
}

/// The files a book is made from, kept in the book until all their pages are in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub files: Vec<PathBuf>,
    /// What to do to the pages first; `None` takes them as they are.
    pub steps: Option<Steps>,
    pub reader: Reader,
    /// The pages to take; all of them when it is empty.
    #[serde(default)]
    pub only: Vec<PageRange>,
    /// Pages of the files taken in so far, and all of them once they have been counted.
    pub done: usize,
    pub total: usize,
}

const PLAN: &str = "plan";

/// The note in a book that asks for Quran verses to be corrected as pages are read.
pub const CORRECT_VERSES: &str = "correct_verses";

/// Writes down what a new book is made from. [`add_planned`] does the work.
pub fn plan_files(
    project: &mut Project,
    files: &[PathBuf],
    only: &[PageRange],
    steps: Option<Steps>,
    reader: Reader,
) -> Result<()> {
    // Full paths, so the files are still found when the app is started from another folder.
    let files = files.iter().map(|f| std::path::absolute(f).unwrap_or_else(|_| f.clone())).collect();
    let plan = Plan { files, steps, reader, only: only.to_vec(), done: 0, total: 0 };
    project.set_note(PLAN, Some(&serde_json::to_string(&plan)?))
}

/// What is left to take in, or `None` when every page is in the book.
pub fn unopened(project: &Project) -> Result<Option<Plan>> {
    Ok(project.note(PLAN)?.and_then(|p| serde_json::from_str(&p).ok()))
}

/// Gives up on Google or the AI service for every page not read yet, also those still to be taken in.
pub fn read_offline(project: &mut Project) -> Result<()> {
    if let Some(plan) = unopened(project)? {
        project.set_note(PLAN, Some(&serde_json::to_string(&Plan { reader: Reader::Offline, ..plan })?))?;
    }
    project.want_offline_only()
}

/// Takes the planned files into the book, going on from where it was stopped. A page that cannot be drawn is
/// added empty with its error, so the page numbers stay right. Returns `false` if it was stopped.
pub fn add_planned(project: &mut Project, runtime: &Path, progress: Progress) -> Result<bool> {
    let Some(mut plan) = unopened(project)? else { return Ok(true) };
    let (files, only, steps, skip) = (plan.files.clone(), plan.only.clone(), plan.steps, plan.done);
    let total = std::cell::Cell::new(plan.total);
    let mut tell = |done, all| {
        total.set(all);
        progress(done, all)
    };
    let mut take = |pages: Vec<Result<PagePicture>>| {
        let pages = pages.into_iter().map(new_page).collect::<Result<Vec<_>>>()?;
        plan.done += 1;
        plan.total = total.get();
        // Saved together, so closing the app at any moment neither loses nor repeats a page.
        project.add_pages(&pages, plan.reader, PLAN, &serde_json::to_string(&plan)?)
    };
    let finished = draw_pages(&files, runtime, Detail::READING, steps.as_ref(), &only, skip, &mut tell, &mut take)?;
    if finished {
        project.set_note(PLAN, None)?;
    }
    Ok(finished)
}

/// Adds every page of the PDFs and pictures to the project, in one go.
pub fn add_files(
    project: &mut Project,
    files: &[PathBuf],
    runtime: &Path,
    steps: Option<Steps>,
    reader: Reader,
    progress: Progress,
) -> Result<bool> {
    plan_files(project, files, &[], steps, reader)?;
    add_planned(project, runtime, progress)
}

fn new_page(page: Result<PagePicture>) -> Result<NewPage> {
    match page {
        Ok(page) => {
            let new = if is_coloured(&page.image) {
                encode(&page.image)?
            } else {
                encode(&image::imageops::grayscale(&page.image))?
            };
            Ok(NewPage { printed: page.printed, ..new })
        }
        Err(e) => {
            let empty = encode(&GrayImage::from_pixel(827, 1169, Luma([255])))?;
            Ok(NewPage { error: Some(format!("{e:#}")), ..empty })
        }
    }
}

/// Whether a page has more colour than old paper has. Only then is the colour worth its place in the book.
fn is_coloured(image: &RgbImage) -> bool {
    let strong = |p: &&Rgb<u8>| {
        let [r, g, b] = p.0.map(i32::from);
        // Paper turns yellow or brown: from red over green to blue.
        let paper = r >= g && g >= b;
        r.max(g).max(b) - r.min(g).min(b) > if paper { 90 } else { 40 }
    };
    let seen = image.pixels().step_by(7);
    seen.clone().filter(strong).count() * 200 > seen.len()
}

fn encode<P: PixelWithColorType<Subpixel = u8>>(image: &ImageBuffer<P, Vec<u8>>) -> Result<NewPage> {
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 90).encode_image(image)?;
    Ok(NewPage { image: jpeg, width: image.width(), height: image.height(), error: None, printed: Vec::new() })
}

/// The long side of a picture in a book. A sheet of A4 printed finely has no use for more.
const FINEST: u32 = 2400;

/// Makes a picture file ready to stand in the place of one on a page.
pub fn better_picture(path: &Path) -> Result<NewPage> {
    kept_picture(open_picture(path, 0)?)
}

/// The same for a copied picture, given as red, green, blue and opacity of every pixel.
pub fn better_copied(width: u32, height: u32, pixels: Vec<u8>) -> Result<NewPage> {
    let picture = image::RgbaImage::from_raw(width, height, pixels).filter(|p| !p.is_empty());
    kept_picture(on_white(&picture.context("there is no copied picture")?))
}

fn kept_picture(picture: RgbImage) -> Result<NewPage> {
    let (w, h) = picture.dimensions();
    let long = w.max(h);
    if long <= FINEST {
        return encode(&picture);
    }
    let size = |side: u32| (side * FINEST / long).max(1);
    encode(&image::imageops::resize(&picture, size(w), size(h), FilterType::Triangle))
}

/// Turns a page a quarter to the right and asks for it to be read again on this computer.
pub fn turn_page(project: &mut Project, page_id: i64) -> Result<()> {
    let image = image::load_from_memory(&project.image(page_id)?).context("a saved page image is damaged")?;
    let turned = if image.color().has_color() {
        encode(&image::imageops::rotate90(&image.into_rgb8()))?
    } else {
        encode(&image::imageops::rotate90(&image.into_luma8()))?
    };
    project.replace_picture(page_id, &turned, Reader::Offline)
}

/// Reads every waiting page with `read`, which is usually [`Readers::read`]. A page that fails is
/// marked and the rest go on, but if a service cannot be reached the work stops with that error and
/// the pages keep waiting. Returns `false` if it was stopped; calling it again carries on.
pub fn read_waiting(
    project: &mut Project,
    read: &mut dyn FnMut(Reader, &GrayImage) -> Result<(String, Page)>,
    progress: Progress,
) -> Result<bool> {
    let pages = project.pages()?;
    let total = pages.len();
    let waiting: Vec<(i64, Reader)> = pages.iter().filter_map(|p| Some((p.id, p.wanted?))).collect();
    let mut done = total - waiting.len();
    // Told before the first page too, which can take long with an online service.
    if !waiting.is_empty() && !progress(done, total) {
        return Ok(false);
    }
    for (id, reader) in waiting {
        let image = image::load_from_memory(&project.image(id)?).context("a saved page image is damaged");
        match image.and_then(|i| read(reader, &i.into_luma8())) {
            Ok((engine, mut page)) => {
                settle(&mut page.lines, &project.printed_words(id)?);
                if project.note(CORRECT_VERSES)?.is_some() {
                    correct_sure(&mut page.lines);
                }
                project.set_page_result(id, &engine, &page.lines)?
            }
            Err(e) if e.is::<Unavailable>() => return Err(e),
            Err(e) => {
                // An app that is closing can break off a page. That page is not at fault, and waits.
                if !progress(done, total) {
                    return Ok(false);
                }
                project.set_page_error(id, &format!("reading failed: {e:#}"))?;
            }
        }
        done += 1;
        if !progress(done, total) {
            return Ok(false);
        }
    }
    project.settle_headers()?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fails on pages 30 pixels wide.
    fn fake(_: Reader, image: &GrayImage) -> Result<(String, Page)> {
        anyhow::ensure!(image.width() != 30, "cannot read this");
        Ok(("fake".into(), Page { index: 0, width: image.width(), height: image.height(), lines: Vec::new() }))
    }

    #[test]
    fn pages_keep_waiting_when_google_cannot_be_reached() {
        let dir = tempfile::tempdir().unwrap();
        let mut project = Project::create(&dir.path().join("a.alif"), "x").unwrap();
        for reader in [Reader::Offline, Reader::Lens, Reader::Lens] {
            let page = encode(&GrayImage::from_pixel(20, 20, Luma([255]))).unwrap();
            project.add_page(&page.image, page.width, page.height, reader).unwrap();
        }
        let mut read = |reader, image: &GrayImage| match reader {
            Reader::Lens => Err(anyhow!(Unavailable("no network".into()))),
            _ => fake(reader, image),
        };
        assert!(read_waiting(&mut project, &mut read, &mut |_, _| true).is_err());
        let wanted: Vec<_> = project.pages().unwrap().into_iter().map(|p| (p.wanted, p.error)).collect();
        assert_eq!(wanted, [(None, None), (Some(Reader::Lens), None), (Some(Reader::Lens), None)]);
        project.want_offline_only().unwrap();
        assert!(read_waiting(&mut project, &mut read, &mut |_, _| true).unwrap());
    }

    #[test]
    fn a_page_broken_off_by_closing_keeps_waiting() {
        let dir = tempfile::tempdir().unwrap();
        let mut project = Project::create(&dir.path().join("a.alif"), "x").unwrap();
        let page = encode(&GrayImage::from_pixel(30, 20, Luma([255]))).unwrap();
        project.add_page(&page.image, page.width, page.height, Reader::Offline).unwrap();
        let mut told = 0;
        let mut closing = |_, _| {
            told += 1;
            told == 1
        };
        assert!(!read_waiting(&mut project, &mut fake, &mut closing).unwrap());
        let page = project.pages().unwrap().remove(0);
        assert_eq!((page.wanted, page.error), (Some(Reader::Offline), None));
        assert!(read_waiting(&mut project, &mut fake, &mut |_, _| true).unwrap());
        assert!(project.pages().unwrap()[0].error.as_ref().is_some_and(|e| e.starts_with("reading failed")));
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
    fn a_book_closed_while_opening_goes_on_from_the_next_page() {
        let dir = tempfile::tempdir().unwrap();
        let files: Vec<PathBuf> = (1..=9)
            .map(|k| {
                let path = dir.path().join(format!("{k}.png"));
                GrayImage::from_pixel(10 * k, 20, Luma([255])).save(&path).unwrap();
                path
            })
            .collect();
        let path = dir.path().join("a.alif");
        let mut project = Project::create(&path, "x").unwrap();
        assert!(!add_files(&mut project, &files, dir.path(), None, Reader::Offline, &mut |n, _| n < 5).unwrap());
        drop(project);
        let mut project = Project::open(&path).unwrap();
        assert_eq!(unopened(&project).unwrap().map(|p| (p.done, p.total)), Some((5, 9)));
        assert!(add_planned(&mut project, dir.path(), &mut |_, _| true).unwrap());
        let widths: Vec<u32> = project.pages().unwrap().iter().map(|p| p.width).collect();
        assert_eq!(widths, (1..=9).map(|k| 10 * k).collect::<Vec<_>>());
        assert_eq!(unopened(&project).unwrap(), None);
        turn_page(&mut project, 1).unwrap();
        let first = project.pages().unwrap().remove(0);
        assert_eq!((first.width, first.height, first.wanted), (20, 10, Some(Reader::Offline)));
    }

    #[test]
    fn only_the_chosen_pages_are_taken() {
        let dir = tempfile::tempdir().unwrap();
        let files: Vec<PathBuf> = (1..=6)
            .map(|k| {
                let path = dir.path().join(format!("{k}.png"));
                GrayImage::from_pixel(10 * k, 20, Luma([255])).save(&path).unwrap();
                path
            })
            .collect();
        let mut project = Project::create(&dir.path().join("a.alif"), "x").unwrap();
        plan_files(&mut project, &files, &[(2, 3), (6, 9)], None, Reader::Offline).unwrap();
        // Stopped after the first page, it goes on with the second of the chosen ones.
        assert!(!add_planned(&mut project, dir.path(), &mut |_, _| false).unwrap());
        assert!(add_planned(&mut project, dir.path(), &mut |_, all| all == 3).unwrap());
        let widths: Vec<u32> = project.pages().unwrap().iter().map(|p| p.width).collect();
        assert_eq!(widths, [20, 30, 60]);
        plan_files(&mut project, &files, &[(7, 8)], None, Reader::Offline).unwrap();
        assert!(add_planned(&mut project, dir.path(), &mut |_, _| true).is_err());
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
        assert!(!read_waiting(&mut project, &mut fake, &mut |done, _| done == 0).unwrap());
        drop(project);

        let mut project = Project::open(&path).unwrap();
        let mut seen = Vec::new();
        assert!(read_waiting(&mut project, &mut fake, &mut |a, b| {
            seen.push((a, b));
            true
        })
        .unwrap());
        assert_eq!(seen, [(1, 3), (1, 3), (2, 3), (3, 3)]);
        let pages = project.pages().unwrap();
        assert!(pages[0].engine.is_some() && pages[2].engine.is_some());
        assert_eq!(pages[1].error.as_deref(), Some("reading failed: cannot read this"));
    }
}
