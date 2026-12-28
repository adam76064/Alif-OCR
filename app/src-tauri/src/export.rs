//! The book as one flowing text, and the files it is saved as.

use crate::settings;
use crate::{text, Answer, App};
use alif_core::flow::{Block, BookLook, Flow};
use alif_core::project::PageInfo;
use alif_core::Project;
use alif_export::{Details, Kind, Options};
use alif_ocr::{book_font, choose_font, redraw_all};
use anyhow::Result;
use serde::Serialize;
use std::path::PathBuf;
use tauri::{AppHandle, State};

/// Everything the book screen and the export screen show.
#[derive(Serialize)]
pub struct BookText {
    flow: Flow,
    /// Whether the person changed the text on the book screen.
    own: bool,
    look: BookLook,
    title: String,
    details: Details,
    options: Options,
    pages: Vec<PageInfo>,
}

#[tauri::command(async)]
pub fn book_text(app: AppHandle, state: State<App>) -> Answer<BookText> {
    let usual = settings::load(&app).export;
    state.with(|b| {
        let p = &mut b.project;
        Ok(BookText {
            flow: p.open_flow()?,
            own: p.has_own_flow()?,
            look: alif_export::look(p)?,
            title: p.title()?,
            details: alif_export::details(p)?,
            options: alif_export::options(p)?.unwrap_or(usual.clone()),
            pages: p.pages()?,
        })
    })
}

/// Keeps the text as the person changed it. Without one, the text of the pages counts again.
/// Tells whether something changed on the pages too.
#[tauri::command(async)]
pub fn save_text(app: State<App>, flow: Option<Flow>) -> Answer<bool> {
    app.with(|b| b.project.set_flow(flow.as_ref()))
}

#[tauri::command(async)]
pub fn set_look(app: State<App>, look: BookLook) -> Answer<()> {
    app.with(|b| alif_export::set_look(&mut b.project, &look))
}

#[tauri::command(async)]
pub fn set_details(app: State<App>, details: Details) -> Answer<()> {
    app.with(|b| alif_export::set_details(&mut b.project, &details))
}

/// Keeps what the person chose for the files of this book.
#[tauri::command(async)]
pub fn set_options(app: State<App>, options: Options) -> Answer<()> {
    app.with(|b| alif_export::set_options(&mut b.project, &options))
}

/// Keeps the font for the files of this book. Without a name, it is the one most like the book.
#[tauri::command]
pub fn set_font(app: State<App>, name: Option<String>) -> Answer<()> {
    app.with(|b| choose_font(&mut b.project, name.as_deref()))
}

/// The beginning of a Word or EPUB file, and whether there is more.
#[tauri::command(async)]
pub fn preview_book(app: State<App>, options: Options) -> Answer<(Vec<Vec<Block>>, bool)> {
    const PAGES: usize = 12;
    app.with(|b| alif_export::beginning(&b.project, &options, PAGES))
}

/// Those of the files that are there already.
#[tauri::command]
pub fn taken(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    paths.into_iter().filter(|p| p.exists()).collect()
}

/// The beginning of a text or JSON file, to look at before saving.
#[tauri::command(async)]
pub fn preview(app: State<App>, json: bool, options: Options) -> Answer<String> {
    const PAGES: usize = 3;
    const LETTERS: usize = 60_000;
    let whole = app.with(|b| match json {
        true => alif_export::json(&b.project, &options, PAGES),
        false => alif_export::text(&b.project, &options),
    })?;
    Ok(match whole.char_indices().nth(LETTERS) {
        Some((end, _)) => format!("{}…", &whole[..end]),
        None => whole,
    })
}

/// Saves the book as every file asked for. Their endings tell the kinds. A path without one of these endings is a
/// folder for the pictures of the pages.
#[tauri::command(async)]
pub fn export(app: State<App>, paths: Vec<PathBuf>, options: Options) -> Answer<()> {
    let book = app.with(|b| {
        redraw_all(&mut b.project, &mut |_, _| true)?;
        Ok(b.path.clone())
    })?;
    // Beside the open book, so that the window can go on using it.
    let save = || -> Result<()> {
        let project = Project::open(&book)?;
        let mut font = None;
        for path in &paths {
            match Kind::of(path) {
                Ok(kind) => {
                    if kind.has_font() && font.is_none() {
                        font = book_font(&project)?;
                    }
                    alif_export::save_book(&project, path, &options, font.as_deref())?;
                }
                Err(_) => alif_export::save_pictures(&project, path, &options)?,
            }
        }
        Ok(())
    };
    save().map_err(text)
}
