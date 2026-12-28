//! What the review page asks for, apart from plain edits.

use crate::reading::with_readers;
use crate::settings::{read_or_default, write_whole};
use crate::{pages, text, Answer, App};
use alif_core::blocks::{
    blocks, change_block as change_a_block, change_line as change_a_line, BlockChange, LineChange,
};
use alif_core::checks::{look_over, Checks};
use alif_core::places::{bare, doubtful, know, put_right};
use alif_core::project::{Changed, Reader};
use alif_core::search::Search;
use alif_core::{BBox, Line, Project};
use alif_ocr::{differences, put_read, reading_picture, take_lines, Other};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{AppHandle, Manager, State};

const CANNOT: &str = "this cannot be changed that way";

/// Takes back the last change and tells where it was.
#[tauri::command]
pub fn undo(app: AppHandle, state: State<App>) -> Answer<Option<Changed>> {
    let changed = state.with(|b| b.project.undo())?;
    pages::go_on(&app)?;
    Ok(changed)
}

/// Does again what was taken back last.
#[tauri::command]
pub fn redo(app: AppHandle, state: State<App>) -> Answer<Option<Changed>> {
    let changed = state.with(|b| b.project.redo())?;
    pages::go_on(&app)?;
    Ok(changed)
}

/// Notes that the person found a page right, or not yet.
#[tauri::command]
pub fn set_done(app: State<App>, id: i64, done: bool) -> Answer<()> {
    app.with(|b| b.project.set_done(id, done))
}

/// Notes that something found on a page needs no more care.
#[tauri::command]
pub fn settle_finding(app: State<App>, id: i64, name: String) -> Answer<()> {
    app.with(|b| b.project.settle_finding(id, &name))
}

/// The texts a line had before.
#[tauri::command]
pub fn history(app: State<App>, line: i64) -> Answer<Vec<String>> {
    app.with(|b| b.project.history(line))
}

/// What there is to look at on some pages, apart from doubtful words.
#[tauri::command(async)]
pub fn checks(app: State<App>, ids: Vec<i64>) -> Answer<Vec<(i64, Checks)>> {
    // The book is free between two pages, so that nobody has to wait for this.
    let look = |id: i64| {
        let page = app.with(|b| Ok((b.project.page(id)?, b.project.engine(id)?.unwrap_or_default())));
        page.map(|(page, engine)| (id, look_over(&page, &engine)))
    };
    ids.into_iter().map(look).collect()
}

#[tauri::command]
pub fn change_block(app: State<App>, id: i64, block: usize, change: BlockChange) -> Answer<()> {
    app.with(|b| {
        let lines = change_a_block(&b.project.page(id)?.lines, block, change.clone()).context(CANNOT)?;
        b.project.arrange_lines(id, &lines)
    })
}

/// Changes a line, given by its place on the page.
#[tauri::command]
pub fn change_line(app: State<App>, id: i64, line: usize, change: LineChange) -> Answer<()> {
    app.with(|b| {
        let lines = change_a_line(&b.project.page(id)?.lines, line, change.clone()).context(CANNOT)?;
        b.project.arrange_lines(id, &lines)
    })
}

/// A place in the text of the book, with a little of what stands around it.
#[derive(Serialize)]
pub struct Place {
    page: i64,
    line: i64,
    /// The doubtful word, counted in what was read, or the find, counted in the line.
    nth: u32,
    before: String,
    here: String,
    after: String,
    /// Where it stands on the page, with a word on each side, when it was asked for.
    at: Option<BBox>,
}

impl Place {
    fn new(page: i64, line: &Line, nth: u32, at: std::ops::Range<usize>) -> Self {
        let part = |r: &str| r.to_owned();
        Self {
            page,
            line: line.id,
            nth,
            before: part(&line.text[..at.start]),
            here: part(&line.text[at.clone()]),
            after: part(&line.text[at.end..]),
            at: None,
        }
    }
}

/// What the window chose of the places it was given.
#[derive(Deserialize)]
pub struct Chosen {
    page: i64,
    line: i64,
    nth: u32,
}

/// Changes the chosen places, line by line, in one step.
fn change_chosen(project: &mut Project, chosen: &[Chosen], change: impl Fn(&mut Line, &[u32])) -> Result<()> {
    let mut pages: BTreeMap<i64, BTreeMap<i64, Vec<u32>>> = BTreeMap::new();
    for c in chosen {
        pages.entry(c.page).or_default().entry(c.line).or_default().push(c.nth);
    }
    let mut changed = Vec::new();
    for (page, wanted) in pages {
        for mut line in project.page(page)?.lines {
            if let Some(which) = wanted.get(&line.id) {
                change(&mut line, which);
                changed.push(line);
            }
        }
    }
    project.correct_lines(&changed.iter().collect::<Vec<_>>())
}

/// Where a word that was read stands on the page, with its neighbours.
fn around(line: &Line, word: u32) -> BBox {
    let word = word as usize;
    let near = line.words.get(word.saturating_sub(1)..(word + 2).min(line.words.len())).unwrap_or_default();
    let ends = |b: BBox, w: &(f32, f32)| BBox { x0: b.x0.min(w.0), x1: b.x1.max(w.1), ..b };
    match near.first() {
        Some(first) => near.iter().fold(BBox { x0: first.0, x1: first.1, ..line.bbox }, ends),
        None => line.bbox,
    }
}

/// Every place in the book where the same word is in doubt as here.
#[tauri::command(async)]
pub fn same_doubts(app: State<App>, line: i64, word: u32) -> Answer<Vec<Place>> {
    app.with(|b| {
        let page = b.project.page(b.project.page_of(line)?)?;
        let here = page.lines.iter().find(|l| l.id == line).context("the page has changed")?;
        let Some(wanted) = doubtful(here).into_iter().find(|d| d.word == word) else { return Ok(Vec::new()) };
        let wanted = &here.text[wanted.at];
        let mut out = Vec::new();
        for page in b.project.pages()?.iter().filter(|p| p.doubts > 0) {
            for line in b.project.page(page.id)?.lines {
                let same = doubtful(&line).into_iter().filter(|d| line.text[d.at.clone()] == *wanted);
                out.extend(
                    same.map(|d| Place { at: Some(around(&line, d.word)), ..Place::new(page.id, &line, d.word, d.at) }),
                );
            }
        }
        Ok(out)
    })
}

/// Leaves only the places on pages this person can change now. Returns on how many pages others work.
fn within_reach(app: &App, places: &mut Vec<Chosen>) -> Answer<usize> {
    let pages: BTreeSet<i64> = places.iter().map(|p| p.page).collect();
    let (all, given) = (pages.len(), reach(app, pages)?);
    places.retain(|p| given.contains(&p.page));
    Ok(all - given.len())
}

fn reach(app: &App, pages: BTreeSet<i64>) -> Answer<BTreeSet<i64>> {
    let (path, shared) = app.with(|b| Ok((b.path.clone(), b.project.team()?.is_some())))?;
    app.teams.reach(&path, shared, pages).map_err(text)
}

/// Lets others have pages again that were taken for one change.
fn give_back(app: &App, pages: impl IntoIterator<Item = i64>) {
    let pages: Vec<i64> = pages.into_iter().collect();
    if let Ok(path) = app.with(|b| Ok(b.path.clone())) {
        app.teams.done_with(&path, &pages);
    }
}

/// Puts one word in the place of many doubtful ones. Returns how many pages were left out, as others work on them.
#[tauri::command(async)]
pub fn fix_words(app: State<App>, mut places: Vec<Chosen>, to: String) -> Answer<usize> {
    let left = within_reach(&app, &mut places)?;
    let done = app.with(|b| change_chosen(&mut b.project, &places, |line, words| put_right(line, words, &to)));
    give_back(&app, places.iter().map(|p| p.page));
    done.map(|()| left)
}

/// Finds text in the whole book.
#[tauri::command(async)]
pub fn find(app: State<App>, search: Search) -> Answer<Vec<Place>> {
    app.with(|b| {
        let mut out = Vec::new();
        for page in b.project.pages()? {
            for line in b.project.page(page.id)?.lines.iter().filter(|l| !l.is_picture()) {
                let found = search.find(&line.text).into_iter().enumerate();
                out.extend(found.map(|(n, at)| Place::new(page.id, line, n as u32, at)));
            }
        }
        Ok(out)
    })
}

#[tauri::command(async)]
pub fn replace(app: State<App>, search: Search, mut places: Vec<Chosen>, to: String) -> Answer<usize> {
    let left = within_reach(&app, &mut places)?;
    let done = app.with(|b| {
        change_chosen(&mut b.project, &places, |line, finds| {
            let finds: Vec<usize> = finds.iter().map(|&n| n as usize).collect();
            search.replace(line, &finds, &to);
        })
    });
    give_back(&app, places.iter().map(|p| p.page));
    done.map(|()| left)
}

/// The words the person taught the app. They are never in doubt.
#[derive(Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Dictionary(BTreeSet<String>);

/// So that two changes never write over each other.
static WRITING: Mutex<()> = Mutex::new(());

impl Dictionary {
    fn file(app: &AppHandle) -> Result<PathBuf> {
        Ok(app.path().app_config_dir()?.join("dictionary.json"))
    }

    pub fn load(app: &AppHandle) -> Self {
        Self::file(app).map(|f| read_or_default(&f)).unwrap_or_default()
    }

    fn change(app: &AppHandle, how: impl FnOnce(&mut BTreeSet<String>)) -> Result<()> {
        let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        let mut all = Self::load(app);
        how(&mut all.0);
        write_whole(&Self::file(app)?, &all)
    }

    pub fn has(&self, word: &str) -> bool {
        !self.0.is_empty() && self.0.contains(&bare(word))
    }
}

#[tauri::command]
pub fn dictionary(app: AppHandle) -> Dictionary {
    Dictionary::load(&app)
}

/// Adds a word to the person's own dictionary and takes the doubt off it in the open book.
#[tauri::command(async)]
pub fn learn(app: AppHandle, state: State<App>, word: String) -> Answer<()> {
    let known = bare(&word);
    let learn = || -> Result<()> {
        ensure!(known.chars().any(char::is_alphabetic), "this is not a word");
        Dictionary::change(&app, |all| {
            all.insert(known.clone());
        })
    };
    learn().map_err(text)?;
    if state.lock().is_none() {
        return Ok(());
    }
    let changed = state.with(|b| {
        let mut changed = BTreeMap::new();
        for page in b.project.pages()?.iter().filter(|p| p.doubts > 0) {
            let lines = b.project.page(page.id)?.lines;
            let mine = lines.into_iter().filter_map(|mut l| know(&mut l, |w| bare(w) == known).then_some(l));
            let mine: Vec<Line> = mine.collect();
            if !mine.is_empty() {
                changed.insert(page.id, mine);
            }
        }
        Ok(changed)
    })?;
    // Those who work on the other pages can teach their own app.
    let pages = reach(&state, changed.keys().copied().collect())?;
    let lines: Vec<&Line> = pages.iter().flat_map(|p| &changed[p]).collect();
    let done = state.with(|b| b.project.correct_lines(&lines));
    give_back(&state, pages);
    done
}

#[tauri::command]
pub fn forget_word(app: AppHandle, word: String) -> Answer<()> {
    Dictionary::change(&app, |all| {
        all.remove(&word);
    })
    .map_err(text)
}

/// Reads one part of a page, given by its corners. It takes the place of a block, or comes where it belongs.
/// Tells whether any text was found. The window has asked the person if the reader sends the page away.
#[tauri::command(async)]
pub fn read_area(
    app: AppHandle,
    state: State<App>,
    id: i64,
    corners: [f32; 4],
    block: Option<usize>,
    reader: Reader,
) -> Answer<bool> {
    let [x0, y0, x1, y1] = corners;
    let (before, image) = state.with(|b| Ok((b.project.page(id)?.lines, reading_picture(&mut b.project, id)?)))?;
    let area = BBox::new(x0, y0, x1, y1);
    let own = Dictionary::load(&app);
    let read = with_readers(&app, |readers| readers.read_part(reader, &image, &area));
    let mut read = read.map_err(text)?;
    if read.iter().all(|l| l.text.trim().is_empty()) {
        return Ok(false);
    }
    for line in &mut read {
        know(line, |w| own.has(w));
    }
    state.with(|b| {
        ensure!(b.project.page(id)?.lines == before, "the page has changed");
        if let Some(block) = block {
            ensure!(block < blocks(&before).len(), "the page has changed");
        }
        b.project.arrange_lines(id, &put_read(&before, block, read.clone(), area))
    })?;
    Ok(true)
}

/// The lines another reader reads differently on a page. The page stays as it is.
#[tauri::command(async)]
pub fn compare(app: AppHandle, state: State<App>, id: i64, reader: Reader) -> Answer<Vec<Other>> {
    let image = state.with(|b| reading_picture(&mut b.project, id))?;
    let other = with_readers(&app, |readers| Ok(readers.read(reader, &image)?.1.lines));
    let other = other.map_err(text)?;
    state.with(|b| Ok(differences(&b.project.page(id)?.lines, &other)))
}

/// Takes some of the lines the other reader gave.
#[tauri::command]
pub fn take(app: State<App>, id: i64, lines: Vec<Other>) -> Answer<()> {
    app.with(|b| {
        let changed = take_lines(&b.project.page(id)?.lines, lines.clone());
        b.project.arrange_lines(id, &changed)
    })
}

/// A part of a page, asked for as "3-10-20-300-60": the number of the page and the corners.
pub fn part(app: &App, what: &str) -> Answer<Vec<u8>> {
    let numbers: Vec<f32> = what.split('-').filter_map(|n| n.parse().ok()).collect();
    let [_, x0, y0, x1, y1] = numbers[..] else { return Err("no such part".into()) };
    let id = what.split('-').next().and_then(|n| n.parse().ok()).unwrap_or(-1);
    let image = app.with(|b| b.project.image(id))?;
    alif_export::cut_picture(&image, &BBox::new(x0, y0, x1, y1)).map_err(text)
}

/// A small picture of a page, made once and kept in the book.
pub fn thumb(app: &App, id: i64) -> Answer<Vec<u8>> {
    /// One at a time, so that a long book does not take the whole computer.
    static MAKING: Mutex<()> = Mutex::new(());
    let kept = |b: &mut crate::Book| b.project.thumb(id);
    if let Some(thumb) = app.with(kept)? {
        return Ok(thumb);
    }
    let _one = MAKING.lock().unwrap_or_else(|e| e.into_inner());
    pages::draw(app, id)?;
    let image = app.with(|b| b.project.image(id))?;
    let made = alif_export::small_picture(&image, 240).map_err(text)?;
    app.with(|b| {
        // Another book may be open by now.
        if b.project.image(id)? == image {
            b.project.set_thumb(id, &made)?;
        }
        Ok(())
    })?;
    Ok(made)
}
