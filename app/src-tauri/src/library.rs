//! The books on this computer, as the library shows them.

use crate::reading::{self, QueueView};
use crate::settings::{books_folder, read_or_default, write_whole};
use crate::{hadith_file, teams, text, waits_for, Answer, App};
use alif_core::project::Summary;
use alif_core::Project;
use alif_ocr::{unopened, Reader};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_opener::OpenerExt;

/// Deleted books wait here, beside the others, until the person empties it.
const DELETED: &str = "Deleted";

/// What the app remembers about the books, apart from the books themselves.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    queue: Vec<PathBuf>,
    paused: bool,
    /// Books outside the folder.
    elsewhere: Vec<PathBuf>,
    last: Option<PathBuf>,
}

fn change_kept(app: &AppHandle, change: impl FnOnce(&mut Kept)) -> Result<Kept> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let path = app.path().app_config_dir()?.join("library.json");
    let mut kept: Kept = read_or_default(&path);
    let before = serde_json::to_string(&kept)?;
    change(&mut kept);
    if serde_json::to_string(&kept)? != before {
        write_whole(&path, &kept)?;
    }
    Ok(kept)
}

pub fn keep_queue(app: &AppHandle, queue: Vec<PathBuf>, paused: bool) {
    // Without this only the order after the next start is lost.
    let _ = change_kept(app, |k| (k.queue, k.paused) = (queue, paused));
}

/// Goes on with the reading of the last time. Books that wait for a service are left until the person says so.
pub fn go_on(app: &AppHandle) {
    let Ok(kept) = change_kept(app, |_| {}) else { return };
    let quiet = |path: &PathBuf| {
        let waits = Project::look(path).and_then(|p| waits_for(&p));
        waits.is_ok_and(|w| w.iter().all(|r| *r == Reader::ScreenAi))
    };
    let queue: Vec<PathBuf> = kept.queue.into_iter().filter(quiet).collect();
    reading::change(app, |q| *q = crate::queue::Queue::new(queue, kept.paused));
}

/// Remembers a book that was opened, so the library shows it wherever it is.
pub fn opened(app: &AppHandle, path: &Path) -> Result<()> {
    let inside = path.parent() == Some(&books_folder(app)?);
    change_kept(app, |k| {
        k.last = Some(path.into());
        if !inside && !k.elsewhere.iter().any(|p| p == path) {
            k.elsewhere.push(path.into());
        }
    })?;
    Ok(())
}

/// Deletes a new book that never got a page, unless it is open in the window.
pub fn drop_empty(app: &AppHandle, path: &Path) {
    let open = app.state::<App>().lock().as_ref().is_some_and(|b| b.path == path);
    if !open && Project::look(path).and_then(|p| p.summary()).is_ok_and(|s| s.pages == 0) {
        let _ = std::fs::remove_file(path);
    }
}

#[derive(Serialize)]
struct Entry {
    path: PathBuf,
    /// When it was changed last, in seconds since 1970.
    changed: u64,
    /// `None` when the book cannot be opened; `trouble` tells why.
    book: Option<Summary>,
    /// Pages of the chosen files that are not in the book yet.
    unopened: usize,
    /// The readers other than the built-in one that pages wait for.
    online: Vec<Reader>,
    trouble: Option<String>,
    /// Outside the folder of the books.
    elsewhere: bool,
    /// Several people work on it.
    shared: bool,
}

#[derive(Serialize)]
pub struct Library {
    folder: PathBuf,
    books: Vec<Entry>,
    queue: QueueView,
    last: Option<PathBuf>,
}

fn books_in(folder: &Path) -> Vec<PathBuf> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|f| f.path());
    files.filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("alif"))).collect()
}

fn entry(app: &AppHandle, path: PathBuf, elsewhere: bool) -> Entry {
    let look = || {
        let project = Project::look(&path)?;
        let plan = unopened(&project)?;
        Ok((
            project.summary()?,
            plan.map_or(0, |p| p.total.saturating_sub(p.done).max(1)),
            waits_for(&project)?,
            teams::is_shared(&project),
        ))
    };
    let changed = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
    let changed = changed.and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |t| t.as_secs());
    let trouble = app.state::<App>().reading.trouble(&path);
    match look() {
        Ok((book, unopened, online, shared)) => {
            Entry { path, changed, book: Some(book), unopened, online, trouble, elsewhere, shared }
        }
        Err(e) => {
            let trouble = Some(text(e));
            Entry { path, changed, book: None, unopened: 0, online: Vec::new(), trouble, elsewhere, shared: false }
        }
    }
}

#[tauri::command(async)]
pub fn library(app: AppHandle) -> Answer<Library> {
    let look = || -> Result<Library> {
        let folder = books_folder(&app)?;
        // Books that were moved or deleted by hand are forgotten.
        let kept = change_kept(&app, |k| {
            k.elsewhere.retain(|p| p.is_file() && p.parent() != Some(&folder));
            k.last = k.last.take().filter(|p| p.is_file());
        })?;
        let inside = books_in(&folder).into_iter().map(|p| (p, false));
        let all = inside.chain(kept.elsewhere.into_iter().map(|p| (p, true)));
        let mut books: Vec<Entry> = all.map(|(p, elsewhere)| entry(&app, p, elsewhere)).collect();
        books.sort_by(|a, b| b.changed.cmp(&a.changed).then_with(|| a.path.cmp(&b.path)));
        Ok(Library { folder, books, queue: app.state::<App>().reading.view(), last: kept.last })
    };
    look().map_err(text)
}

#[tauri::command]
pub fn pause(app: AppHandle, paused: bool) {
    reading::change(&app, |q| {
        q.paused = paused;
        if paused {
            q.break_off();
        }
    });
}

#[tauri::command]
pub fn rename_book(app: State<App>, path: PathBuf, title: String) -> Answer<()> {
    let rename = || -> Result<()> {
        let title = title.trim();
        anyhow::ensure!(!title.is_empty(), "a book needs a name");
        if let Some(open) = app.lock().as_mut().filter(|b| b.path == path) {
            return open.project.set_title(title);
        }
        Project::open(&path)?.set_title(title)
    };
    rename().map_err(text)
}

/// Puts a book among the deleted ones and returns where it is now. A book outside the folder stays where it is and
/// is only taken off the list.
#[tauri::command(async)]
pub fn delete_book(app: AppHandle, path: PathBuf) -> Answer<Option<PathBuf>> {
    let delete = || -> Result<Option<PathBuf>> {
        {
            let state = app.state::<App>();
            let mut open = state.lock();
            if open.as_ref().is_some_and(|b| b.path == path) {
                *open = None;
            }
        }
        reading::let_go(&app, &path);
        teams::stop(&app, &path);
        let folder = books_folder(&app)?;
        if path.parent() != Some(&folder) {
            change_kept(&app, |k| k.elsewhere.retain(|p| *p != path))?;
            return Ok(None);
        }
        move_to(&path, &folder.join(DELETED)).map(Some)
    };
    delete().map_err(text)
}

/// Puts a deleted book back.
#[tauri::command(async)]
pub fn restore_book(app: AppHandle, path: PathBuf) -> Answer<()> {
    let restore = || -> Result<()> {
        let folder = books_folder(&app)?;
        anyhow::ensure!(path.parent() == Some(&folder.join(DELETED)), "this book was not deleted");
        move_to(&path, &folder).map(drop)
    };
    restore().map_err(text)
}

fn move_to(path: &Path, folder: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    let to = crate::free_name(folder, &path.file_stem().unwrap_or_default().to_string_lossy());
    std::fs::rename(path, &to).with_context(|| format!("cannot move {}", path.display()))?;
    Ok(to)
}

/// Shows a file in the system's own window for files, or opens the folder of the books when none is given.
#[tauri::command]
pub fn show_in_folder(app: AppHandle, path: Option<PathBuf>) -> Answer<()> {
    let show = || -> Result<()> {
        match path {
            Some(path) => app.opener().reveal_item_in_dir(path)?,
            None => {
                let folder = books_folder(&app)?;
                std::fs::create_dir_all(&folder)?;
                app.opener().open_path(folder.to_string_lossy(), None::<&str>)?;
            }
        }
        Ok(())
    };
    show().map_err(text)
}

/// How much place the app's files take, in bytes.
#[derive(Serialize)]
pub struct Storage {
    folder: PathBuf,
    books: (usize, u64),
    deleted: (usize, u64),
    hadiths: u64,
    /// The models that describe pictures.
    describers: u64,
}

#[tauri::command(async)]
pub fn storage(app: AppHandle) -> Answer<Storage> {
    let measure = || -> Result<Storage> {
        let folder = books_folder(&app)?;
        let size = |p: &PathBuf| std::fs::metadata(p).map_or(0, |m| m.len());
        let all = |folder: &Path| {
            let books = books_in(folder);
            (books.len(), books.iter().map(size).sum())
        };
        Ok(Storage {
            books: all(&folder),
            deleted: all(&folder.join(DELETED)),
            hadiths: size(&hadith_file(&app)?),
            describers: crate::suggest::size(&app)?,
            folder,
        })
    };
    measure().map_err(text)
}

/// Removes the deleted books for good. The window has asked the person.
#[tauri::command(async)]
pub fn empty_deleted(app: AppHandle) -> Answer<()> {
    let empty = || -> Result<()> {
        for book in books_in(&books_folder(&app)?.join(DELETED)) {
            std::fs::remove_file(&book).with_context(|| format!("cannot delete {}", book.display()))?;
        }
        Ok(())
    };
    empty().map_err(text)
}

/// Keeps the books of the old folder in the list when new ones go somewhere else.
pub fn folder_changed(app: &AppHandle, old: &Path) -> Result<()> {
    let books = books_in(old);
    change_kept(app, |k| {
        for book in books {
            if !k.elsewhere.contains(&book) {
                k.elsewhere.push(book);
            }
        }
    })?;
    Ok(())
}
