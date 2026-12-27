//! What the pages screen asks for: arranging the pages of a book and correcting how they were cut and cleaned.

use crate::{reading, text, unopened, Answer, App, Book};
use alif_core::project::Reader;
use alif_core::Shape;
use alif_ocr::{draw_page, plan_files, turn_pages, PageRange, Steps, CORRECT_VERSES};
use anyhow::{ensure, Result};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::ipc::Response;
use tauri::{AppHandle, Manager, State};

/// Changes pages of the open book and has the queue draw and read what needs it.
fn change(app: &AppHandle, how: impl FnOnce(&mut Book) -> Result<()>) -> Answer<()> {
    app.state::<App>().with(how)?;
    go_on(app)
}

/// Has the queue look after pages that wait. Those that wait for a service are left until the person says so.
pub fn go_on(app: &AppHandle) -> Answer<()> {
    let state = app.state::<App>();
    let (path, work, sent) = state.with(|b| {
        let pages = b.project.pages()?;
        let work = pages.iter().any(|p| p.stale || p.wanted.is_some());
        Ok((b.path.clone(), work, crate::waits_for(&b.project)?.iter().any(|r| *r != Reader::ScreenAi)))
    })?;
    if work {
        reading::change(app, |q| {
            if q.is_now(&path) || !sent {
                q.once_more(&path);
            }
        });
    }
    Ok(())
}

/// Puts the pages in another order and takes some of them out.
#[tauri::command]
pub fn set_order(app: State<App>, pages: Vec<i64>, out: Vec<i64>) -> Answer<()> {
    app.with(|b| b.project.set_order(&pages, &out))
}

/// Gives pages another shape. Those whose text no longer fits are read again.
#[tauri::command]
pub fn set_shapes(app: AppHandle, shapes: Vec<(i64, Shape)>) -> Answer<()> {
    change(&app, |b| b.project.set_shapes(&shapes))
}

/// Cuts scans of facing pages in two, or makes one page of them again.
#[tauri::command]
pub fn split_pages(app: AppHandle, ids: Vec<i64>, cut: Option<f32>, steps: Steps) -> Answer<()> {
    change(&app, |b| b.project.split(&ids, cut, steps.shape()))
}

/// Turns pages to the right by some quarters.
#[tauri::command]
pub fn turn(app: AppHandle, ids: Vec<i64>, quarters: u8) -> Answer<()> {
    change(&app, |b| turn_pages(&mut b.project, &ids, quarters))
}

/// Makes the picture of a page anew if its shape was changed, while the window can go on with the book.
pub fn draw(app: &App, id: i64) -> Answer<()> {
    // One after another: the window asks for many small pictures at once.
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        let stale = app.with(|b| {
            let p = &b.project;
            Ok(if p.is_stale(id)? { Some((b.path.clone(), p.scan(id)?, p.shape(id)?)) } else { None })
        })?;
        let Some((path, scan, shape)) = stale else { return Ok(()) };
        let new = draw_page(&scan, &shape).map_err(text)?;
        app.with(|b| {
            // Another book may be open by now.
            if b.path == path {
                b.project.set_drawn(id, &shape, &new)?;
            }
            Ok(())
        })?;
    }
}

/// Where the scan of a page shows its fold, as a share of its width.
#[tauri::command(async)]
pub fn find_fold(app: State<App>, id: i64) -> Answer<Option<f32>> {
    let (scan, turn) = app.with(|b| Ok((b.project.scan(id)?, b.project.shape(id)?.turn)))?;
    alif_ocr::find_fold(&scan, turn).map_err(text)
}

/// Finds out what a shape leaves open for a page, such as its tilt.
#[tauri::command(async)]
pub fn find_shape(app: State<App>, id: i64, shape: Shape) -> Answer<Shape> {
    let scan = app.with(|b| b.project.scan(id))?;
    draw_page(&scan, &shape).map(|p| p.shape).map_err(text)
}

/// The picture a page would have with a shape.
#[tauri::command(async)]
pub fn try_shape(app: State<App>, id: i64, shape: Shape) -> Answer<Response> {
    let scan = app.with(|b| b.project.scan(id))?;
    draw_page(&scan, &shape).map(|p| Response::new(p.image)).map_err(text)
}

/// Adds the pages of more files at the end of the open book.
#[tauri::command]
pub fn add_pages(
    app: AppHandle,
    files: Vec<PathBuf>,
    only: Vec<PageRange>,
    steps: Option<Steps>,
    reader: Reader,
    verses: bool,
) -> Answer<()> {
    App::read_now(&app, |project| {
        ensure!(unopened(project)?.is_none(), "wait until all pages are opened");
        project.set_note(CORRECT_VERSES, verses.then_some("yes"))?;
        plan_files(project, &files, &only, steps, reader)
    })
}
