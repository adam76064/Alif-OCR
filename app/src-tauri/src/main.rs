#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! The Alif-OCR window. Screens are in `app/ui`; the work is done by the crates.

use alif_core::project::PageInfo;
use alif_core::{Page, Project};
use alif_ocr::{add_files, find_folder, read_waiting, Runtime, WaraqaEngine};
use anyhow::{bail, Context, Result};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Default)]
struct App {
    book: Mutex<Option<Book>>,
}

struct Book {
    project: Project,
    path: PathBuf,
    /// Set to stop the work going on for this book.
    stop: Arc<AtomicBool>,
}

impl Drop for Book {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl App {
    fn lock(&self) -> MutexGuard<'_, Option<Book>> {
        self.book.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn with<T>(&self, work: impl FnOnce(&mut Book) -> Result<T>) -> Answer<T> {
        self.lock().as_mut().context("no book is open").and_then(work).map_err(text)
    }
}

type Answer<T> = std::result::Result<T, String>;

fn text(e: anyhow::Error) -> String {
    format!("{e:#}")
}

#[derive(Serialize)]
struct BookInfo {
    title: String,
    path: PathBuf,
    pages: Vec<PageInfo>,
}

#[derive(Clone, Serialize)]
#[serde(tag = "step", rename_all = "snake_case")]
enum Work {
    Opening { done: usize, total: usize },
    Preparing,
    Reading { done: usize, total: usize },
    Finished { saved: Option<PathBuf> },
    Failed { message: String },
}

/// Starts a new book from PDFs and pictures. With `save_to`, the Word file is written by itself
/// once every page is read.
#[tauri::command]
fn new_book(app: AppHandle, files: Vec<PathBuf>, save_to: Option<PathBuf>) -> Answer<()> {
    let start = || -> Result<()> {
        let title = files.first().context("no files were chosen")?.file_stem().unwrap_or_default().to_string_lossy();
        let folder = app.path().document_dir().or_else(|_| app.path().home_dir())?.join("Alif-OCR");
        std::fs::create_dir_all(&folder)?;
        let path = free_name(&folder, &title);
        let project = Project::create(&path, &title)?;
        begin(&app, Book { project, path, stop: Default::default() }, files.clone(), save_to.clone());
        Ok(())
    };
    start().map_err(text)
}

/// Opens a saved book and carries on reading any pages still waiting.
#[tauri::command]
fn open_book(app: AppHandle, path: PathBuf) -> Answer<()> {
    let project = Project::open(&path).map_err(text)?;
    begin(&app, Book { project, path, stop: Default::default() }, Vec::new(), None);
    Ok(())
}

fn free_name(folder: &Path, title: &str) -> PathBuf {
    let first = folder.join(format!("{title}.alif"));
    let numbered = (2..).map(|n| folder.join(format!("{title} ({n}).alif")));
    std::iter::once(first).chain(numbered).find(|p| !p.exists()).expect("some name is free")
}

fn begin(app: &AppHandle, book: Book, files: Vec<PathBuf>, save_to: Option<PathBuf>) {
    let (path, stop) = (book.path.clone(), book.stop.clone());
    *app.state::<App>().lock() = Some(book);
    let app = app.clone();
    std::thread::spawn(move || {
        let tell = |work: Work| {
            if !stop.load(Ordering::Relaxed) {
                let _ = app.emit("work", work);
            }
        };
        match work(&path, &files, save_to.as_deref(), &stop, &tell) {
            Ok(true) => tell(Work::Finished { saved: save_to }),
            Ok(false) => {}
            Err(e) => tell(Work::Failed { message: text(e) }),
        }
    });
}

/// Runs beside the window on its own connection to the project file, so editing never waits.
fn work(
    path: &Path,
    files: &[PathBuf],
    save_to: Option<&Path>,
    stop: &AtomicBool,
    tell: &dyn Fn(Work),
) -> Result<bool> {
    let mut project = Project::open(path)?;
    let runtime = find_folder("runtime", "ALIF_RUNTIME")?;
    let going = || !stop.load(Ordering::Relaxed);
    let added = add_files(&mut project, files, &runtime, &mut |done, total| {
        tell(Work::Opening { done, total });
        going()
    })?;
    if !added {
        return Ok(false);
    }
    if project.pages()?.iter().any(|p| p.engine.is_none() && p.error.is_none()) {
        tell(Work::Preparing);
        let models = find_folder("models", "ALIF_MODELS")?;
        let mut engine = WaraqaEngine::load(&Runtime::load(&runtime, 0)?, &models)?;
        let read = read_waiting(&mut project, &mut engine, &mut |done, total| {
            tell(Work::Reading { done, total });
            going()
        })?;
        if !read {
            return Ok(false);
        }
    }
    if let Some(to) = save_to {
        save(&project, to)?;
    }
    Ok(true)
}

fn save(project: &Project, to: &Path) -> Result<()> {
    let pages = project.pages()?.iter().map(|p| project.page(p.id)).collect::<Result<Vec<_>>>()?;
    match to.extension().and_then(|e| e.to_str()).map(str::to_lowercase).as_deref() {
        Some("docx") => alif_export::write_docx(&pages, to),
        Some("txt") => alif_export::write_text(&pages, to),
        _ => bail!("the file name must end in .docx or .txt"),
    }
}

#[tauri::command]
fn book(app: State<App>) -> Answer<BookInfo> {
    app.with(|b| Ok(BookInfo { title: b.project.title()?, path: b.path.clone(), pages: b.project.pages()? }))
}

#[tauri::command]
fn page(app: State<App>, id: i64) -> Answer<Page> {
    app.with(|b| b.project.page(id))
}

#[tauri::command]
fn edit_line(app: State<App>, id: i64, text: String) -> Answer<()> {
    app.with(|b| b.project.edit_line(id, &text))
}

/// Takes back the last edit and returns the page and line it was on.
#[tauri::command]
fn undo(app: State<App>) -> Answer<Option<(i64, i64)>> {
    app.with(|b| match b.project.undo()? {
        Some(line) => Ok(Some((b.project.page_of(line)?, line))),
        None => Ok(None),
    })
}

#[tauri::command]
fn export(app: State<App>, path: PathBuf) -> Answer<()> {
    app.with(|b| save(&b.project, &path))
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(App::default())
        .register_uri_scheme_protocol("page", |context, request| {
            let id = request.uri().path().trim_start_matches('/').parse().unwrap_or(-1);
            let answer = tauri::http::Response::builder();
            match context.app_handle().state::<App>().with(|b| b.project.image(id)) {
                Ok(image) => answer.header("Content-Type", "image/jpeg").body(image),
                Err(_) => answer.status(404).body(Vec::new()),
            }
            .expect("a plain answer")
        })
        .setup(|app| {
            // Files given on the command line, or dropped on the program's icon.
            let files: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).filter(|p| p.is_file()).collect();
            let app = app.handle().clone();
            let opened = match files.first() {
                Some(f) if f.extension().is_some_and(|e| e == "alif") => open_book(app, f.clone()),
                Some(_) => new_book(app, files, None),
                None => Ok(()),
            };
            if let Err(e) = opened {
                eprintln!("{e}");
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![new_book, open_book, book, page, edit_line, undo, export])
        .run(tauri::generate_context!())
        .expect("the window could not be opened");
}
