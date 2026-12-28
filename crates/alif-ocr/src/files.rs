//! The files a shared book is made from. Only text is shared, so each person gives the same file and the pictures of
//! the pages are drawn from it on their own computer.

use crate::book::{as_page, draw_pages, fingerprint, name_of, opened, Progress, Scanned};
use crate::flatten::flatten;
use crate::pdf::Detail;
use alif_core::project::{Blank, Source};
use alif_core::{NewPage, Project, Shape};
use anyhow::{Context, Result};
use image::imageops::FilterType;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A file that pages of a shared book still need.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Needed {
    pub name: String,
    pub pages: usize,
}

/// The files a person has to give before every page has its picture.
pub fn needed_files(project: &Project) -> Result<Vec<Needed>> {
    let given = given(project)?;
    let mut files: BTreeMap<String, Needed> = BTreeMap::new();
    for blank in project.blanks()? {
        let source = blank.source;
        // Its pages are being drawn.
        if given.iter().any(|(path, mark)| *mark == source.file && path.is_file()) {
            continue;
        }
        files.entry(source.file).or_insert(Needed { name: source.name, pages: 0 }).pages += 1;
    }
    Ok(files.into_values().collect())
}

/// The files given for a book, kept in it as pages can be added later.
const GIVEN: &str = "own_files";

/// Notes files that belong to a book. [`use_given`] does the work. Returns those that do not belong to it.
pub fn give_files(project: &mut Project, files: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut given = given(project)?;
    let blanks = project.blanks()?;
    // Pages of a book from an earlier version do not know their file. It is found by its pictures.
    let any = !project.without_source()?.is_empty();
    let mut strange = Vec::new();
    for file in files {
        let mark = fingerprint(file)?;
        if any || blanks.iter().any(|b| b.source.file == mark) {
            let file = std::path::absolute(file).unwrap_or_else(|_| file.clone());
            given.retain(|(_, f)| *f != mark);
            given.push((file, mark));
        } else {
            strange.push(file.clone());
        }
    }
    project.set_note(GIVEN, Some(&serde_json::to_string(&given)?))?;
    Ok(strange)
}

fn given(project: &Project) -> Result<Vec<(PathBuf, String)>> {
    Ok(project.note(GIVEN)?.and_then(|n| serde_json::from_str(&n).ok()).unwrap_or_default())
}

/// Whether [`use_given`] has something to do.
pub fn has_work(project: &Project) -> Result<bool> {
    let given = given(project)?;
    if given.is_empty() {
        return Ok(false);
    }
    Ok(!project.without_source()?.is_empty()
        || project.blanks()?.iter().any(|b| given.iter().any(|(path, mark)| *mark == b.source.file && path.is_file())))
}

/// Draws the missing pictures from the files that were given, and finds out which page of them each page of an older
/// book is. Returns `false` if it was stopped.
pub fn use_given(project: &mut Project, runtime: &Path, progress: Progress) -> Result<bool> {
    for (path, mark) in given(project)? {
        // Files that were moved or changed are asked for again.
        if !path.is_file() {
            continue;
        }
        if fingerprint(&path)? != mark {
            let rest: Vec<_> = given(project)?.into_iter().filter(|(_, m)| *m != mark).collect();
            project.set_note(GIVEN, Some(&serde_json::to_string(&rest)?))?;
            continue;
        }
        if !fill(project, &path, &mark, runtime, progress)? || !recognize(project, &path, &mark, runtime, progress)? {
            return Ok(false);
        }
    }
    // What is not in the files by now is not going to be. The person can give others.
    if !project.without_source()?.is_empty() {
        project.set_note(GIVEN, None)?;
    }
    Ok(true)
}

fn fill(project: &mut Project, path: &Path, mark: &str, runtime: &Path, progress: Progress) -> Result<bool> {
    let mut wanted: BTreeMap<usize, Vec<Blank>> = BTreeMap::new();
    for blank in project.blanks()?.into_iter().filter(|b| b.source.file == mark) {
        wanted.entry(blank.source.page).or_default().push(blank);
    }
    if wanted.is_empty() {
        return Ok(true);
    }
    let only: Vec<_> = wanted.keys().map(|p| (p + 1, p + 1)).collect();
    let mut take = |made: Scanned| {
        let page = made.pages.into_iter().next().context("a page is missing")??;
        let printed = page.printed;
        let scan = as_page(&page.image)?;
        let blanks = &wanted[&made.from.1];
        let plain = blanks.iter().all(|b| b.shape == Shape::default());
        let pages = blanks.iter().map(|b| {
            if b.shape == Shape::default() {
                let same = NewPage { image: scan.image.clone(), printed: printed.clone(), error: None, ..scan };
                return Ok((b.page, same));
            }
            // From the page itself, as the leader's app did, not from its packed picture.
            Ok((b.page, as_page(&alif_clean::draw(&page.image, &b.shape, &flatten)?.0)?))
        });
        let pages = pages.collect::<Result<Vec<_>>>()?;
        project.fill((!plain).then_some(&scan), &pages)
    };
    draw_pages(&[path.into()], runtime, Detail::READING, None, &only, 0, progress, &mut take)
}

/// A page made so small that only the spread of its ink is left.
type Look = Vec<u8>;

fn look(picture: &image::RgbImage) -> Look {
    let grey = image::imageops::grayscale(picture);
    image::imageops::resize(&grey, 24, 32, FilterType::Triangle).into_raw()
}

/// The mean difference between two pages, in shades of grey.
fn difference(a: &Look, b: &Look) -> f32 {
    a.iter().zip(b).map(|(a, b)| f32::from(a.abs_diff(*b))).sum::<f32>() / a.len().max(1) as f32
}

/// The same page drawn twice differs by less than this, two pages of a book by more.
const SAME: f32 = 1.5;

fn recognize(project: &mut Project, path: &Path, mark: &str, runtime: &Path, progress: Progress) -> Result<bool> {
    let mut left = project.without_source()?;
    if left.is_empty() {
        return Ok(true);
    }
    left.reverse();
    let small = |project: &Project, id: i64| Ok::<_, anyhow::Error>(look(&opened(&project.scan(id)?)?.into_rgb8()));
    let mut looks = Vec::new();
    let mut take = |made: Scanned| {
        if let Some(Ok(page)) = made.pages.into_iter().next() {
            looks.push((made.from.1, look(&page.image)));
        }
        Ok(())
    };
    if !draw_pages(&[path.into()], runtime, Detail::READING, None, &[], 0, progress, &mut take)? {
        return Ok(false);
    }
    // Pages came into the book in the order of the file, so of two that look alike the next one is meant.
    let mut next = 0;
    while let Some(id) = left.pop() {
        let mine = small(project, id)?;
        let same = |(_, other): &&(usize, Look)| difference(&mine, other) < SAME;
        let found = looks.iter().filter(|l| l.0 >= next).find(same).or_else(|| looks.iter().find(same));
        if let Some((page, _)) = found {
            next = page + 1;
            project.set_source(id, &Source { file: mark.into(), name: name_of(path), page: *page })?;
        }
    }
    Ok(true)
}
