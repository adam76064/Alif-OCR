//! Puts files into a project and reads its pages, one at a time, saving each as it is done.

use crate::flatten::flatten;
use crate::lens::Unavailable;
use crate::pdf::{Detail, PdfFile};
use crate::picture::{on_white, open_picture, page_count};
use crate::printed::settle;
use alif_clean::Steps;
use alif_core::project::{PrintedWord, Reader, Source};
use alif_core::quran::correct_sure;
use alif_core::{NewPage, Page, Project, Shape};
use alif_export::{write_picture, PicturePdf};
use anyhow::{anyhow, bail, ensure, Context, Result};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{GrayImage, ImageBuffer, Luma, PixelWithColorType, Rgb, RgbImage};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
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
    /// How the picture was made from the scan.
    pub shape: Shape,
}

/// The pages made from one scan. A page that cannot be drawn is an error.
pub struct Scanned {
    /// The file it was taken from, counted from 0, and the page in it.
    pub from: (usize, usize),
    /// The scan itself, when a page is not simply that.
    pub scan: Option<RgbImage>,
    pub pages: Vec<Result<PagePicture>>,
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
/// Of the pages in `only`, or of all when it is empty, the first `skip` are passed over. Returns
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
    take: &mut dyn FnMut(Scanned) -> Result<()>,
) -> Result<bool> {
    // Open everything first, so a wrong file is reported before any work is done.
    let mut sources = Vec::new();
    for path in files {
        let pdf = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
        let pdf = if pdf { Some(PdfFile::open(path, runtime)?) } else { None };
        let count = pdf.as_ref().map_or_else(|| page_count(path), |p| Ok(p.page_count()))?;
        sources.push((path, pdf, count));
    }
    let pages = sources.iter().enumerate().flat_map(|(f, s)| (0..s.2).map(move |i| (f, s, i))).enumerate();
    let chosen = |n: usize| only.is_empty() || only.iter().any(|&(from, to)| from <= n && n <= to);
    let pages: Vec<_> = pages.filter(|(n, _)| chosen(n + 1)).map(|(_, page)| page).collect();
    ensure!(!pages.is_empty(), "the files do not have these pages");
    let mut done = skip.min(pages.len());
    for group in pages[done..].chunks(at_once()) {
        let mut drawn = Vec::new();
        for (_, (path, pdf, _), i) in group {
            drawn.push(match pdf {
                Some(pdf) => pdf.render(*i, detail).and_then(|image| {
                    let points_per_pixel = pdf.size(*i)?.0 / image.width() as f32;
                    // Without its words a page is read like any other. Cleaning alone has no use for them.
                    let reading = detail == Detail::READING;
                    let printed = if reading { pdf.words(*i, image.width()).unwrap_or_default() } else { Vec::new() };
                    Ok(PagePicture { image, points_per_pixel, printed, shape: Shape::default() })
                }),
                // Pictures rarely know their real size, so their long side becomes that of A4.
                None => open_picture(path, *i).map(|image| {
                    let points_per_pixel = 842.0 / image.width().max(image.height()) as f32;
                    PagePicture { image, points_per_pixel, printed: Vec::new(), shape: Shape::default() }
                }),
            });
        }
        let cleaned: Vec<Scanned> = std::thread::scope(|scope| {
            let work: Vec<_> = drawn.into_iter().map(|page| scope.spawn(move || clean_one(page, steps))).collect();
            let failed = || (None, vec![Err(anyhow!("cleaning failed"))]);
            let made = work.into_iter().map(|w| w.join().unwrap_or_else(|_| failed()));
            made.zip(group).map(|((scan, pages), (file, _, i))| Scanned { from: (*file, *i), scan, pages }).collect()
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

/// How many pages are cleaned at once: enough to use every core without filling the memory of a small computer.
fn at_once() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get()).min(4)
}

/// The scan, when a page is not simply that, and the pages made from it.
fn clean_one(page: Result<PagePicture>, steps: Option<&Steps>) -> (Option<RgbImage>, Vec<Result<PagePicture>>) {
    let (page, steps) = match (page, steps) {
        // A digital page is straight and clean already, unless two pages of a book stand side by side on it.
        (Ok(page), Some(steps)) if page.printed.is_empty() || page.image.width() > page.image.height() => (page, steps),
        (page, _) => return (None, vec![page]),
    };
    let points_per_pixel = page.points_per_pixel;
    let made = match alif_clean::clean(&page.image, steps, &flatten) {
        Ok(made) => made,
        Err(e) => return (None, vec![Err(e)]),
    };
    let same = made.iter().all(|(_, shape)| *shape == Shape::default());
    let new = |(image, shape)| Ok(PagePicture { image, points_per_pixel, printed: Vec::new(), shape });
    ((!same).then_some(page.image), made.into_iter().map(new).collect())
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
        let done = draw_pages(files, runtime, Detail::KEEPING, Some(steps), &[], 0, progress, &mut |made| {
            made.pages.into_iter().try_for_each(|page| {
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
    draw_pages(files, runtime, Detail::KEEPING, Some(steps), &[], 0, progress, &mut |made| {
        made.pages.into_iter().try_for_each(|page| {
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
    let marks = files.iter().map(|f| fingerprint(f)).collect::<Result<Vec<_>>>()?;
    let total = std::cell::Cell::new(plan.total);
    let mut tell = |done, all| {
        total.set(all);
        progress(done, all)
    };
    let mut take = |made: Scanned| {
        let scan = made.scan.map(|s| as_page(&s)).transpose()?;
        let pages = made.pages.into_iter().map(new_page).collect::<Result<Vec<_>>>()?;
        let (file, page) = made.from;
        let source = Source { file: marks[file].clone(), name: name_of(&files[file]), page };
        plan.done += 1;
        plan.total = total.get();
        // Saved together, so closing the app at any moment neither loses nor repeats a page.
        project.add_pages(&pages, scan.as_ref(), Some(&source), plan.reader, PLAN, &serde_json::to_string(&plan)?)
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

/// What tells a file from every other one: the SHA-256 of all of it.
pub fn fingerprint(path: &Path) -> Result<String> {
    let mut file = std::fs::File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
    let mut hash = Sha256::new();
    std::io::copy(&mut file, &mut hash).with_context(|| format!("cannot open {}", path.display()))?;
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

pub(crate) fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn new_page(page: Result<PagePicture>) -> Result<NewPage> {
    match page {
        Ok(page) => {
            let sideways = alif_clean::is_sideways(&page.image);
            Ok(NewPage { printed: page.printed, shape: page.shape, sideways, ..as_page(&page.image)? })
        }
        Err(e) => {
            let empty = encode(&GrayImage::from_pixel(827, 1169, Luma([255])))?;
            Ok(NewPage { error: Some(format!("{e:#}")), ..empty })
        }
    }
}

/// Packs a page picture for the book, without colour where there is hardly any.
pub(crate) fn as_page(image: &RgbImage) -> Result<NewPage> {
    if is_coloured(image) {
        encode(image)
    } else {
        encode(&image::imageops::grayscale(image))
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
    let (width, height) = image.dimensions();
    Ok(NewPage {
        image: jpeg,
        width,
        height,
        error: None,
        printed: Vec::new(),
        shape: Shape::default(),
        sideways: false,
    })
}

/// What is told where a person has not given the file of a shared book yet.
pub const NO_PICTURE: &str = "this page has no picture until the file of the book is given";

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

pub(crate) fn opened(picture: &[u8]) -> Result<image::DynamicImage> {
    image::load_from_memory(picture).context("a saved page image is damaged")
}

/// Turns pages to the right by some quarters. They are read again on this computer.
pub fn turn_pages(project: &mut Project, ids: &[i64], quarters: u8) -> Result<()> {
    let turned = |shape| (0..quarters % 4).fold(shape, |s: Shape, _| s.turned());
    let new = ids.iter().map(|&id| Ok((id, turned(project.shape(id)?)))).collect::<Result<Vec<_>>>()?;
    project.set_shapes(&new)
}

/// Makes the picture of a page anew where its shape was changed. Everything that shows a page picture asks for
/// this first.
pub fn redraw(project: &mut Project, id: i64) -> Result<()> {
    // Another shape may be chosen meanwhile.
    ensure!(!project.image(id)?.is_empty(), NO_PICTURE);
    while project.is_stale(id)? {
        let (scan, shape) = (project.scan(id)?, project.shape(id)?);
        let new = draw_page(&scan, &shape)?;
        project.set_drawn(id, &shape, &new)?;
    }
    Ok(())
}

/// The picture a page gets from its scan, with everything its shape left open found out.
pub fn draw_page(scan: &[u8], shape: &Shape) -> Result<NewPage> {
    let picture = opened(scan)?.into_rgb8();
    if *shape == Shape::default() {
        // The scan itself, which loses nothing by being packed twice.
        let (width, height) = picture.dimensions();
        let sideways = alif_clean::is_sideways(&picture);
        return Ok(NewPage {
            image: scan.into(),
            width,
            height,
            error: None,
            printed: Vec::new(),
            shape: *shape,
            sideways,
        });
    }
    let (page, shape) = alif_clean::draw(&picture, shape, &flatten)?;
    let sideways = alif_clean::is_sideways(&page);
    Ok(NewPage { shape, sideways, ..as_page(&page)? })
}

/// Makes the pictures of all pages anew whose shape was changed. Returns `false` if it was stopped.
pub fn redraw_all(project: &mut Project, progress: Progress) -> Result<bool> {
    let stale: Vec<i64> = project.pages()?.iter().filter(|p| p.stale).map(|p| p.id).collect();
    let mut done = 0;
    for group in stale.chunks(at_once()) {
        let mut work = Vec::new();
        for id in group {
            // The window may have made it, as somebody looked at it.
            if project.is_stale(*id)? {
                work.push((*id, project.scan(*id)?, project.shape(*id)?));
            }
        }
        let made: Vec<Result<NewPage>> = std::thread::scope(|scope| {
            let work: Vec<_> =
                work.iter().map(|(_, scan, shape)| scope.spawn(move || draw_page(scan, shape))).collect();
            work.into_iter().map(|w| w.join().unwrap_or_else(|_| Err(anyhow!("cleaning failed")))).collect()
        });
        for ((id, _, shape), new) in work.iter().zip(made) {
            project.set_drawn(*id, shape, &new?)?;
        }
        done += group.len();
        if !progress(done, stale.len()) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The picture a page is read from. Whitened paper makes the reading models miss more letters, so they get the page
/// without that.
pub fn reading_picture(project: &mut Project, id: i64) -> Result<GrayImage> {
    redraw(project, id)?;
    let shape = project.shape(id)?;
    if shape == shape.untouched_paper() {
        return Ok(opened(&project.image(id)?)?.into_luma8());
    }
    let scan = opened(&project.scan(id)?)?.into_rgb8();
    Ok(image::imageops::grayscale(&alif_clean::draw(&scan, &shape.untouched_paper(), &flatten)?.0))
}

/// Where a scan would be cut into two facing pages once it is turned, as a share of its width.
pub fn find_fold(scan: &[u8], turn: u8) -> Result<Option<f32>> {
    Ok(alif_clean::fold(&opened(scan)?.into_rgb8(), turn))
}

/// Good pages are read with a confidence of 0.95 and more, manuscripts and pages upside down with about 0.6.
const UNSURE: f32 = 0.8;

/// How sure the reader is of all letters of a page together, and how many there are.
fn sureness(page: &Page) -> (f32, usize) {
    let letters = |l: &alif_core::Line| l.text.chars().count();
    let count: usize = page.lines.iter().map(letters).sum();
    let sum: f32 = page.lines.iter().map(|l| l.confidence * letters(l) as f32).sum();
    (sum / count.max(1) as f32, count)
}

/// The quarters to the right by which a page has to be turned because it lies upside down or on its side, or 0.
/// Only pages that were read badly are tried, by the middle of them, and never one that was turned before.
fn better_turn(
    project: &Project,
    id: i64,
    reader: Reader,
    image: &GrayImage,
    page: &Page,
    read: &mut dyn FnMut(Reader, &GrayImage) -> Result<(String, Page)>,
) -> Result<u8> {
    let (sure, letters) = sureness(page);
    let shape = project.shape(id)?;
    // A service is not asked twice, and only the leader of a team changes pages.
    let own = matches!(reader, Reader::Offline | Reader::ScreenAi) && project.team()?.is_none();
    // Pages on their side often give nothing, or a few stray signs the reader can be sure of.
    let few = letters < 40;
    if (sure > UNSURE && !few) || !own || (shape.turn, shape.part_turn) != (0, 0) {
        return Ok(0);
    }
    let sideways = project.pages()?.iter().any(|p| p.id == id && p.sideways);
    let turns: &[u8] = match (sideways, few) {
        (true, _) => &[1, 3],
        (false, true) => &[1, 3, 2],
        (false, false) => &[2],
    };
    let mut best = (if few { UNSURE } else { sure + 0.15 }, 0);
    for &turn in turns {
        let turned = match turn {
            1 => image::imageops::rotate90(image),
            2 => image::imageops::rotate180(image),
            _ => image::imageops::rotate270(image),
        };
        let (width, height) = turned.dimensions();
        let middle = image::imageops::crop_imm(&turned, 0, height / 4, width, height / 2).to_image();
        let (sure, letters) = sureness(&read(reader, &middle)?.1);
        if letters >= 40 && sure > best.0.max(UNSURE) {
            best = (sure, turn);
        }
    }
    Ok(best.1)
}

/// Reads every waiting page with `read`, which is usually [`Readers::read`]. A page that fails is
/// marked and the rest go on, but if a service cannot be reached the work stops with that error and
/// the pages keep waiting. A page that lies upside down or on its side is turned. Returns `false` if it was stopped; calling it again carries on.
pub fn read_waiting(
    project: &mut Project,
    read: &mut dyn FnMut(Reader, &GrayImage) -> Result<(String, Page)>,
    progress: Progress,
) -> Result<bool> {
    let mut told = false;
    loop {
        // Asked for anew each time, as the person can add, move and change pages meanwhile.
        let pages = project.pages()?;
        let left = pages.iter().filter(|p| p.wanted.is_some()).count();
        let (done, total) = (pages.len() - left, pages.len());
        // Told before the first page too, which can take long with an online service.
        if (told || left > 0) && !progress(done, total) {
            return Ok(false);
        }
        told = true;
        let Some((id, reader)) = pages.iter().find_map(|p| Some((p.id, p.wanted?))) else { break };
        let image = reading_picture(project, id);
        let shape = project.shape(id)?;
        let result = image.and_then(|image| {
            let found = read(reader, &image)?;
            let turn = better_turn(project, id, reader, &image, &found.1, read)?;
            Ok((found, turn))
        });
        // The page got another shape while it was read, so this is not about it any more.
        if !project.shape(id)?.same_place(&shape) {
            continue;
        }
        match result {
            // It is still waiting, and is read properly once it is drawn the right way up.
            Ok((_, turn)) if turn > 0 => turn_pages(project, &[id], turn)?,
            Ok(((engine, mut page), _)) => {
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
    }
    project.settle_headers()?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alif_core::{BBox, Line};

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
        turn_pages(&mut project, &[1], 1).unwrap();
        redraw(&mut project, 1).unwrap();
        let first = project.pages().unwrap().remove(0);
        assert_eq!((first.width, first.height, first.wanted), (20, 10, Some(Reader::Offline)));
    }

    #[test]
    fn a_page_whose_shape_changes_is_drawn_and_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut project = Project::create(&dir.path().join("a.alif"), "x").unwrap();
        let page = encode(&GrayImage::from_pixel(100, 200, Luma([200]))).unwrap();
        let id = project.add_page(&page.image, page.width, page.height, Reader::Offline).unwrap();
        let half = Shape { crop: Some([0.0, 0.0, 1.0, 0.5]), whiten: true, ..Shape::default() };
        // The person cuts the page while it is being read, so it is read once more.
        let mut other = Project::open(&dir.path().join("a.alif")).unwrap();
        let mut seen = Vec::new();
        let mut read = |reader, image: &GrayImage| {
            if seen.is_empty() {
                other.set_shapes(&[(id, half)]).unwrap();
            }
            seen.push((image.height(), image.get_pixel(5, 5).0[0]));
            // Enough text that the page is not tried the other way up.
            let (name, mut page) = fake(reader, image)?;
            page.lines.push(Line::new(BBox { x0: 0., y0: 0., x1: 90., y1: 20. }, "ك".repeat(50)));
            Ok((name, page))
        };
        assert!(read_waiting(&mut project, &mut read, &mut |_, _| true).unwrap());
        // The reader sees the paper as it is, and the book has it white.
        assert!(seen.len() == 2 && seen[1].0 == 100 && seen[1].1.abs_diff(200) < 3, "{seen:?}");
        assert!(opened(&project.image(id).unwrap()).unwrap().into_luma8().get_pixel(5, 5).0[0] > 250);
        project.undo().unwrap();
        assert!(redraw_all(&mut project, &mut |done, all| (done, all) == (1, 1)).unwrap());
        assert_eq!(project.image(id).unwrap(), page.image);
    }

    #[test]
    fn a_page_upside_down_is_turned() {
        let dir = tempfile::tempdir().unwrap();
        let mut project = Project::create(&dir.path().join("a.alif"), "x").unwrap();
        // Black at the end that belongs at the top.
        let picture = |black_below: bool| {
            GrayImage::from_fn(100, 200, |_, y| Luma([if (y >= 100) == black_below { 0 } else { 255 }]))
        };
        for black_below in [true, false] {
            let page = encode(&picture(black_below)).unwrap();
            project.add_page(&page.image, page.width, page.height, Reader::Offline).unwrap();
        }
        let mut reads = 0;
        let mut read = |_: Reader, image: &GrayImage| {
            reads += 1;
            let right = image.get_pixel(50, 2).0[0] < 128;
            let mut line = Line::new(BBox { x0: 0., y0: 0., x1: 90., y1: 20. }, "ك".repeat(50));
            line.confidence = if right { 0.98 } else { 0.6 };
            let (width, height) = image.dimensions();
            Ok(("fake".into(), Page { index: 0, width, height, lines: vec![line] }))
        };
        assert!(read_waiting(&mut project, &mut read, &mut |_, _| true).unwrap());
        let ids: Vec<i64> = project.pages().unwrap().iter().map(|p| p.id).collect();
        assert_eq!(ids.iter().map(|&id| project.shape(id).unwrap().turn).collect::<Vec<_>>(), [2, 0]);
        assert!(ids.iter().all(|&id| project.page(id).unwrap().lines[0].confidence > 0.9));
        // The first page as it was, its middle turned, and the turned page; the second page once.
        assert_eq!(reads, 4);
    }

    #[test]
    fn a_page_on_its_side_is_turned_when_hardly_a_sign_is_found() {
        let dir = tempfile::tempdir().unwrap();
        let mut project = Project::create(&dir.path().join("a.alif"), "x").unwrap();
        // The first page lies on its side, the second has only a short title and lies right.
        for (width, height) in [(200, 100), (100, 300)] {
            let page = encode(&GrayImage::from_pixel(width, height, Luma([255]))).unwrap();
            project.add_page(&page.image, page.width, page.height, Reader::Offline).unwrap();
        }
        let mut read = |_: Reader, image: &GrayImage| {
            let (width, height) = image.dimensions();
            let text = match (width, height) {
                (100, 100 | 200) => "ك".repeat(50),
                (100, 300) => "باب".into(),
                _ => "۞".into(),
            };
            let mut line = Line::new(BBox { x0: 0., y0: 0., x1: 90., y1: 20. }, text);
            line.confidence = 0.98;
            Ok(("fake".into(), Page { index: 0, width, height, lines: vec![line] }))
        };
        assert!(read_waiting(&mut project, &mut read, &mut |_, _| true).unwrap());
        let ids: Vec<i64> = project.pages().unwrap().iter().map(|p| p.id).collect();
        assert_eq!(ids.iter().map(|&id| project.shape(id).unwrap().turn).collect::<Vec<_>>(), [1, 0]);
        assert_eq!(project.page(ids[0]).unwrap().lines[0].text.chars().count(), 50);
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
