//! Puts files into a project and reads its pages, one at a time, saving each as it is done.

use crate::pdf::{open_image, PdfFile};
use crate::Engine;
use alif_core::Project;
use anyhow::{Context, Result};
use image::codecs::jpeg::JpegEncoder;
use image::{GrayImage, Luma};
use std::path::{Path, PathBuf};

/// Told after every page: how many are done, and of how many. Return `false` to stop.
pub type Progress<'a> = &'a mut dyn FnMut(usize, usize) -> bool;

/// Adds every page of the PDFs and pictures to the project. A page that cannot be drawn is added
/// empty with its error, so the page numbers stay right. Returns `false` if it was stopped.
pub fn add_files(project: &mut Project, files: &[PathBuf], runtime: &Path, progress: Progress) -> Result<bool> {
    // Open everything first, so a wrong file is reported before any work is done.
    let mut sources = Vec::new();
    for path in files {
        let pdf = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
        sources.push((path, if pdf { Some(PdfFile::open(path, runtime)?) } else { None }));
    }
    let total = sources.iter().map(|(_, pdf)| pdf.as_ref().map_or(1, PdfFile::page_count)).sum();
    let mut done = 0;
    for (path, pdf) in &sources {
        for i in 0..pdf.as_ref().map_or(1, PdfFile::page_count) {
            let image = match pdf {
                Some(pdf) => pdf.render(i),
                None => open_image(path),
            };
            match image {
                Ok(image) => drop(add_page(project, &image)?),
                Err(e) => {
                    let id = add_page(project, &GrayImage::from_pixel(827, 1169, Luma([255])))?;
                    project.set_page_error(id, &format!("{e:#}"))?;
                }
            }
            done += 1;
            if !progress(done, total) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn add_page(project: &mut Project, image: &GrayImage) -> Result<i64> {
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 90).encode_image(image)?;
    project.add_page(&jpeg, image.width(), image.height())
}

/// Reads every page that has not been read yet. A page that fails is marked and the rest go on.
/// Returns `false` if it was stopped; calling it again carries on from there.
pub fn read_waiting(project: &mut Project, engine: &mut dyn Engine, progress: Progress) -> Result<bool> {
    let pages = project.pages()?;
    let total = pages.len();
    let waiting: Vec<i64> = pages.iter().filter(|p| p.engine.is_none() && p.error.is_none()).map(|p| p.id).collect();
    let mut done = total - waiting.len();
    for id in waiting {
        let image = image::load_from_memory(&project.image(id)?).context("a saved page image is damaged");
        match image.and_then(|i| engine.read_page(&i.into_luma8())) {
            Ok(page) => project.set_page_result(id, engine.name(), &page.lines)?,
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
    use alif_core::Page;

    /// Fails on pages 30 pixels wide.
    struct Fake;
    impl Engine for Fake {
        fn name(&self) -> &str {
            "fake"
        }
        fn read_page(&mut self, image: &GrayImage) -> Result<Page> {
            anyhow::ensure!(image.width() != 30, "cannot read this");
            Ok(Page { index: 0, width: image.width(), height: image.height(), lines: Vec::new() })
        }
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
        assert!(add_files(&mut project, &files, dir.path(), &mut |_, _| true).unwrap());
        assert!(!read_waiting(&mut project, &mut Fake, &mut |_, _| false).unwrap());
        drop(project);

        let mut project = Project::open(&path).unwrap();
        let mut seen = Vec::new();
        assert!(read_waiting(&mut project, &mut Fake, &mut |a, b| {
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
