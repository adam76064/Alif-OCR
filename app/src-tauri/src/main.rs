#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! The Alif-OCR window. Screens are in `app/ui`; the work is done by the crates.

mod ai;
mod export;
mod library;
mod pages;
mod poetry;
mod queue;
mod reading;
mod review;
mod settings;
mod suggest;
mod teams;

use crate::reading::{Reading, Told, Work};
use crate::settings::{books_folder, Settings};
use alif_core::blocks::blocks;
use alif_core::hadith::{Found, Hadiths};
use alif_core::project::{Format, NotHeld, PageInfo};
use alif_core::quran::{correct, find_verses};
use alif_core::table::{cell_of, change_table, shape, Shape, TableChange};
use alif_core::{BBox, Description, NewPage, Page, Project, Tongue};
use alif_export::Kind;
use alif_ocr::{
    chosen_font, clean_files, count_pages, fetch_hadiths, find_folder, has_screen_ai, make_picture, make_table,
    plan_files, read_offline, unopened, Fonts, PageRange, Reader, Runtime, Steps, Vowels, CORRECT_VERSES,
};
use anyhow::{anyhow, bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Default)]
struct App {
    book: Mutex<Option<Book>>,
    reading: Reading,
    teams: teams::Teams,
    /// Set to stop the cleaning job going on, if any.
    cleaning: Mutex<Option<Arc<AtomicBool>>>,
    /// The hadith books, once they were needed.
    hadiths: Mutex<Option<Arc<Hadiths<File>>>>,
    /// The copied picture that the window shows before it is used, and its mark.
    copied: Mutex<Option<(String, NewPage)>>,
    /// The web page that sends a picture to Google, until its window takes it.
    search: Mutex<Vec<u8>>,
    /// Files opened with the app while it was running already. The window takes them.
    asked: Mutex<Vec<PathBuf>>,
}

struct Book {
    project: Project,
    path: PathBuf,
}

/// The note in a book that says where the Word file goes by itself once every page is read.
const SAVE_TO: &str = "save_to";

impl App {
    fn lock(&self) -> MutexGuard<'_, Option<Book>> {
        self.book.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Changes a page of the open book and reads the book before all others, as the person waits for it.
    fn read_now(app: &AppHandle, mut change: impl FnMut(&mut Project) -> Result<()>) -> Answer<()> {
        let state = app.state::<App>();
        let path = state.with(|b| {
            ensure!(!state.reading.is_adding(&b.path), "wait until all pages are opened");
            change(&mut b.project)?;
            Ok(b.path.clone())
        })?;
        reading::change(app, |q| q.first(&path));
        Ok(())
    }

    /// Stops any cleaning job and remembers the new one, if there is one.
    fn set_cleaning(&self, new: Option<Arc<AtomicBool>>) {
        let mut cleaning = self.cleaning.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(old) = std::mem::replace(&mut *cleaning, new) {
            old.store(true, Ordering::Relaxed);
        }
    }

    /// Works on the open book. Pages of a shared book that the work needs are taken first, and then it starts anew.
    fn with<T>(&self, mut work: impl FnMut(&mut Book) -> Result<T>) -> Answer<T> {
        let (path, pages) = {
            let mut open = self.lock();
            let book = open.as_mut().ok_or("no book is open")?;
            match work(book).map_err(|e| (e.downcast_ref::<NotHeld>().map(|n| n.0.clone()), e)) {
                Err((Some(pages), _)) => (book.path.clone(), pages),
                done => return done.map_err(|(_, e)| text(e)),
            }
        };
        self.teams.take(&path, &pages).map_err(text)?;
        let done = self.with_plain(|b| {
            ensure!(b.path == path, "another book was opened");
            work(b)
        });
        self.teams.done_with(&path, &pages);
        done.map_err(text)
    }

    /// The same for work that changes no page.
    fn with_plain<T>(&self, work: impl FnOnce(&mut Book) -> Result<T>) -> Result<T> {
        self.lock().as_mut().context("no book is open").and_then(work)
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
    /// Whether something can be taken back, and done again.
    undo: (bool, bool),
    /// Pages of the chosen files that are not in the book yet.
    unopened: usize,
    /// The readers other than the built-in one that pages not read yet wait for.
    online: Vec<Reader>,
    trouble: Option<String>,
    /// Whether it is being read, or will be without the person doing anything.
    reading: bool,
}

/// What a new book is made from, and how it is read.
#[derive(Deserialize)]
struct NewBook {
    files: Vec<PathBuf>,
    /// The pages to take; all of them when it is empty.
    #[serde(default)]
    only: Vec<PageRange>,
    /// With it, the Word file is written by itself once every page is read.
    save_to: Option<PathBuf>,
    /// What to do to the pages first; `None` takes them as they are.
    steps: Option<Steps>,
    /// With another one than the offline reader, every page may be sent away. The window has asked the person.
    reader: Reader,
    /// Correct clear verses of the Quran as the pages are read.
    verses: bool,
    #[serde(default)]
    tongue: Tongue,
}

/// Makes a book from PDFs and pictures and puts it at the end of the queue.
#[tauri::command]
fn new_book(app: AppHandle, new: NewBook) -> Answer<PathBuf> {
    let start = || -> Result<PathBuf> {
        if let Some(to) = &new.save_to {
            Kind::of(to)?;
        }
        let title =
            new.files.first().context("no files were chosen")?.file_stem().unwrap_or_default().to_string_lossy();
        let folder = books_folder(&app)?;
        std::fs::create_dir_all(&folder).with_context(|| format!("cannot make the folder {}", folder.display()))?;
        let path = free_name(&folder, &title);
        let mut project = Project::create(&path, &title)?;
        plan_files(&mut project, &new.files, &new.only, new.steps, new.reader)?;
        project.set_note(CORRECT_VERSES, new.verses.then_some("yes"))?;
        project.set_tongue(new.tongue)?;
        project.set_note(SAVE_TO, new.save_to.as_deref().and_then(Path::to_str))?;
        reading::change(&app, |q| q.add(&path));
        Ok(path)
    };
    start().map_err(text)
}

/// Opens a saved book and reads its waiting pages before those of other books. Pages waiting for a service
/// are not sent before the person says so.
#[tauri::command]
fn open_book(app: AppHandle, path: PathBuf) -> Answer<()> {
    let project = Project::open(&path).map_err(text)?;
    let ask = waits_for(&project).map_err(text)?.iter().any(|r| *r != Reader::ScreenAi);
    let left = project.pages().map_err(text)?.iter().any(|p| p.wanted.is_some())
        || unopened(&project).map_err(text)?.is_some();
    let state = app.state::<App>();
    *state.lock() = Some(Book { project, path: path.clone() });
    library::opened(&app, &path).map_err(text)?;
    let (beside, shared) = (app.clone(), path.clone());
    std::thread::spawn(move || {
        if let Err(e) = teams::start(&beside, &shared) {
            eprintln!("{}: {e:#}", shared.display());
        }
    });
    if left && !ask {
        reading::change(&app, |q| {
            if !q.is_now(&path) && !q.paused {
                q.first(&path);
            }
        });
    }
    Ok(())
}

/// The readers other than the built-in one that pages still wait for.
fn waits_for(project: &Project) -> Result<Vec<Reader>> {
    let wanted: Vec<Reader> = project.waits()?.into_iter().chain(unopened(project)?.map(|p| p.reader)).collect();
    Ok([Reader::Lens, Reader::Ai, Reader::ScreenAi].into_iter().filter(|r| wanted.contains(r)).collect())
}

/// Goes on with the waiting pages of the open book, as planned or all with the built-in reader.
#[tauri::command]
fn resume(app: AppHandle, offline: bool) -> Answer<()> {
    let path = app.state::<App>().with(|b| {
        if offline {
            read_offline(&mut b.project)?;
        }
        Ok(b.path.clone())
    })?;
    reading::change(&app, |q| q.first(&path));
    Ok(())
}

/// Whether ScreenAI can be offered: only where the person has a copy of it.
#[tauri::command]
fn screen_ai() -> bool {
    has_screen_ai()
}

/// Reads one page again with the chosen reader. Its old text is replaced.
#[tauri::command]
fn read_again(app: AppHandle, id: i64, reader: Reader) -> Answer<()> {
    App::read_now(&app, |project| project.want(id, reader))
}

/// How many pages some files have, to tell what sending them may cost.
#[tauri::command(async)]
fn pages_in(files: Vec<PathBuf>) -> Answer<usize> {
    find_folder("runtime", "ALIF_RUNTIME").and_then(|runtime| count_pages(&files, &runtime)).map_err(text)
}

/// Puts the pages that come with the app where they can be read from.
#[tauri::command(async)]
fn sample_pages(app: AppHandle) -> Answer<PathBuf> {
    let write = || -> Result<PathBuf> {
        let folder = app.path().app_cache_dir()?;
        std::fs::create_dir_all(&folder)?;
        let path = folder.join("صفحات للتجربة.pdf");
        std::fs::write(&path, include_bytes!("../sample/sample.pdf"))?;
        Ok(path)
    };
    write().map_err(text)
}

/// The number of a newer version of the app, if there is one.
#[tauri::command(async)]
fn look_for_update(app: AppHandle) -> Answer<Option<String>> {
    alif_ocr::newer_version(&app.package_info().version.to_string()).map_err(text)
}

/// Shows the page with the new version in the person's browser.
#[tauri::command]
fn open_downloads(app: AppHandle) -> Answer<()> {
    use tauri_plugin_opener::OpenerExt;
    app.opener().open_url(alif_ocr::DOWNLOADS, None::<&str>).map_err(|e| e.to_string())
}

/// Cleans files and saves them without reading them. Books wait until it is done.
#[tauri::command]
fn clean(app: AppHandle, files: Vec<PathBuf>, steps: Steps, to: PathBuf) {
    let stop = Arc::new(AtomicBool::new(false));
    let state = app.state::<App>();
    state.set_cleaning(Some(stop.clone()));
    reading::change(&app, |q| {
        q.held += 1;
        q.break_off();
    });
    let app = app.clone();
    std::thread::spawn(move || {
        let tell = |work: Work| {
            if !stop.load(Ordering::Relaxed) {
                let _ = app.emit("work", Told { path: None, work });
            }
        };
        let done = find_folder("runtime", "ALIF_RUNTIME").and_then(|runtime| {
            clean_files(&files, &to, &runtime, &steps, &mut |done, total| {
                tell(Work::Cleaning { done, total });
                !stop.load(Ordering::Relaxed)
            })
        });
        match done {
            Ok(true) => tell(Work::Finished { saved: Some(to) }),
            Ok(false) => {}
            Err(e) => tell(Work::Failed { message: text(e) }),
        }
        // Unless another cleaning job took its place.
        let state = app.state::<App>();
        let mut cleaning = state.cleaning.lock().unwrap_or_else(|e| e.into_inner());
        if cleaning.as_ref().is_none_or(|now| Arc::ptr_eq(now, &stop)) {
            *cleaning = None;
            drop(cleaning);
            reading::change(&app, |q| q.held -= 1);
        }
    });
}

/// Stops cleaning. Nothing is saved when the target was a PDF.
#[tauri::command]
fn stop_cleaning(app: State<App>) {
    app.set_cleaning(None);
}

/// Closes the book in the window. The queue goes on without it.
#[tauri::command]
fn close_book(app: State<App>) {
    teams::look_at(app.clone(), None);
    *app.lock() = None;
}

#[tauri::command]
fn settings(app: AppHandle) -> Settings {
    settings::load(&app)
}

/// The settings a new person has, to go back to.
#[tauri::command]
fn usual_settings() -> Settings {
    Settings::default()
}

#[tauri::command]
fn set_settings(app: AppHandle, settings: Settings) -> Answer<()> {
    let save = || -> Result<()> {
        let old = books_folder(&app)?;
        settings::save(&app, &settings)?;
        if books_folder(&app)? != old {
            library::folder_changed(&app, &old)?;
        }
        teams::settings_changed(&app);
        Ok(())
    };
    save().map_err(text)
}

/// Puts the window in the middle of the free part of the screen, and makes it smaller where it would not fit.
fn fit(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    let Some(screen) = window.current_monitor()?.or(window.primary_monitor()?) else { return Ok(()) };
    let (free, inner, outer) = (screen.work_area(), window.inner_size()?, window.outer_size()?);
    let (frame_w, frame_h) = (outer.width.saturating_sub(inner.width), outer.height.saturating_sub(inner.height));
    let width = inner.width.min(free.size.width.saturating_sub(frame_w));
    let height = inner.height.min(free.size.height.saturating_sub(frame_h));
    if (width, height) != (inner.width, inner.height) {
        window.set_size(tauri::PhysicalSize::new(width, height))?;
    }
    let middle = |start: i32, all: u32, used: u32| start + (all.saturating_sub(used) / 2) as i32;
    window.set_position(tauri::PhysicalPosition::new(
        middle(free.position.x, free.size.width, width + frame_w),
        middle(free.position.y, free.size.height, height + frame_h),
    ))
}

/// Closes the window. It asks for this once the last typing is saved.
#[tauri::command]
fn quit(app: AppHandle) {
    // The page being read is broken off first, which nobody should have to watch.
    app.webview_windows().values().for_each(|window| drop(window.hide()));
    ENDING.get_or_init(|| ending().filter(|file| file.try_lock().is_ok()));
    app.exit(0);
}

/// Locked while this copy of the app is ending. The system lets go of it when the program is gone.
static ENDING: OnceLock<Option<File>> = OnceLock::new();

fn ending() -> Option<File> {
    let user = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default();
    let user: String = user.chars().filter(|c| c.is_alphanumeric()).collect();
    let path = std::env::temp_dir().join(format!("alif-ocr-ending-{user}"));
    File::options().create(true).write(true).truncate(false).open(path).ok()
}

/// Waits for a copy that was just closed. It can take a while to let go of the page it was reading, and a new copy
/// that finds it still there would hand over to it and end as well, so that nothing opens.
fn wait_for_the_last() {
    let Some(file) = ending() else { return };
    let started = Instant::now();
    let mut waited = false;
    while matches!(file.try_lock(), Err(TryLockError::WouldBlock)) && started.elapsed() < Duration::from_secs(60) {
        waited = true;
        std::thread::sleep(Duration::from_millis(100));
    }
    if waited {
        // Its other marks go in the same moment, but not all before this one.
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn free_name(folder: &Path, title: &str) -> PathBuf {
    let first = folder.join(format!("{title}.alif"));
    let numbered = (2..).map(|n| folder.join(format!("{title} ({n}).alif")));
    std::iter::once(first).chain(numbered).find(|p| !p.exists()).expect("some name is free")
}

#[tauri::command]
fn book(app: State<App>) -> Answer<BookInfo> {
    app.with(|b| {
        let (plan, pages) = (unopened(&b.project)?, b.project.pages()?);
        Ok(BookInfo {
            title: b.project.title()?,
            path: b.path.clone(),
            online: waits_for(&b.project)?,
            pages,
            undo: b.project.can_undo()?,
            trouble: app.reading.trouble(&b.path),
            reading: app.reading.is_coming(&b.path),
            unopened: plan.map_or(0, |p| p.total.saturating_sub(p.done).max(1)),
        })
    })
}

#[tauri::command(async)]
fn page(app: State<App>, id: i64) -> Answer<PageView> {
    pages::draw(&app, id)?;
    app.with(|b| {
        let page = b.project.page(id)?;
        let count = page.lines.iter().filter_map(cell_of).map(|c| c.table + 1).max().unwrap_or(0);
        Ok(PageView { tables: (0..count).map(|t| shape(&page.lines, t)).collect(), blocks: blocks(&page.lines), page })
    })
}

#[derive(Serialize)]
struct PageView {
    #[serde(flatten)]
    page: Page,
    tables: Vec<Shape>,
    /// The lines of each block.
    blocks: Vec<std::ops::Range<usize>>,
}

#[tauri::command]
fn edit_line(app: State<App>, id: i64, text: String) -> Answer<()> {
    app.with(|b| b.project.edit_line(id, &text))
}

/// Settles one doubtful word, counted in what was read, and leaves the others of the line in doubt.
#[tauri::command]
fn settle_word(app: State<App>, id: i64, word: u32, text: String) -> Answer<()> {
    app.with(|b| b.project.settle_word(id, word, &text))
}

/// Changes the kind or the look of lines.
#[tauri::command]
fn format_lines(app: State<App>, ids: Vec<i64>, change: Format) -> Answer<()> {
    app.with(|b| b.project.format_lines(&ids, change))
}

/// Changes the table that a line, given by its place on the page, stands in.
#[tauri::command]
fn table(app: State<App>, id: i64, line: usize, change: TableChange) -> Answer<()> {
    app.with(|b| match change_table(&b.project.page(id)?.lines, line, change) {
        Some(lines) => b.project.arrange_lines(id, &lines),
        None => Ok(()),
    })
}

/// Makes a table of some lines, given by their places on the page.
#[tauri::command]
fn new_table(app: State<App>, id: i64, lines: Vec<usize>) -> Answer<()> {
    app.with(|b| {
        let lines = make_table(&b.project.page(id)?.lines, &lines)
            .context("These lines do not stand in rows and columns, so they were left as they are.")?;
        b.project.arrange_lines(id, &lines)
    })
}

/// Adds a picture that the person marked on the page, given by its corners.
#[tauri::command]
fn new_picture(app: State<App>, id: i64, corners: [f32; 4]) -> Answer<()> {
    app.with(|b| {
        let page = b.project.page(id)?;
        let [x0, y0, x1, y1] = corners;
        let (w, h) = (page.width as f32, page.height as f32);
        let place = BBox::new(x0.clamp(0.0, w), y0.clamp(0.0, h), x1.clamp(0.0, w), y1.clamp(0.0, h));
        ensure!(place.width() >= 1.0 && place.height() >= 1.0, "the marked place is empty");
        b.project.arrange_lines(id, &make_picture(&page.lines, place))
    })
}

fn hadith_file(app: &AppHandle) -> Result<PathBuf> {
    Ok(app.path().app_local_data_dir()?.join("hadiths.txt"))
}

/// Whether the hadith books are on this computer.
#[tauri::command]
fn has_hadiths(app: AppHandle) -> Answer<bool> {
    Ok(hadith_file(&app).map_err(text)?.is_file())
}

/// Deletes the hadith books, which can be fetched again.
#[tauri::command]
fn delete_hadiths(app: AppHandle, state: State<App>) -> Answer<()> {
    *state.hadiths.lock().unwrap_or_else(|e| e.into_inner()) = None;
    hadith_file(&app).and_then(|f| Ok(std::fs::remove_file(f)?)).map_err(text)
}

/// Fetches the hadith books. The window has asked the person before this is called.
#[tauri::command(async)]
fn get_hadiths(app: AppHandle, state: State<App>) -> Answer<()> {
    let to = hadith_file(&app).map_err(text)?;
    // Windows does not replace a file that is open.
    *state.hadiths.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let mut told = 0;
    let mut tell = |done: usize, total: usize| {
        if done * 100 / total > told {
            told = done * 100 / total;
            let _ = app.emit("hadiths", told);
        }
    };
    fetch_hadiths(&to, &mut tell).map_err(text)
}

/// Sends a picture of a page to Google and shows what it found in a window of its own. The person has agreed.
#[tauri::command(async)]
fn search_picture(app: AppHandle, state: State<App>, id: i64, title: String, language: String) -> Answer<()> {
    let jpeg = state.with(|b| {
        let page = b.project.page_of(id)?;
        let line = b.project.page(page)?.lines.into_iter().find(|l| l.id == id).context("the picture is gone")?;
        alif_export::cut_picture(&b.project.image(page)?, &line.bbox)
    })?;
    let page = alif_ocr::search_page(&jpeg, &language).into_bytes();
    *state.search.lock().unwrap_or_else(|e| e.into_inner()) = page;
    let address = "page://localhost/search".parse().map_err(|_| "no address for the search")?;
    open_site(&app, tauri::WebviewUrl::CustomProtocol(address), &title).map_err(text)
}

/// Opens a web page in a window that can do nothing in the app: only the main window has rights.
fn show_site(app: &AppHandle, address: &str, title: &str) -> Result<()> {
    let address: tauri::Url = address.parse()?;
    ensure!(matches!(address.scheme(), "https" | "http"), "this address cannot be opened: {address}");
    open_site(app, tauri::WebviewUrl::External(address), title)
}

fn open_site(app: &AppHandle, address: tauri::WebviewUrl, title: &str) -> Result<()> {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let label = format!("site-{}", COUNT.fetch_add(1, Ordering::Relaxed));
    let (from, name) = (app.clone(), title.to_owned());
    tauri::WebviewWindowBuilder::new(app, label, address)
        .title(title)
        .inner_size(1100.0, 800.0)
        .on_new_window(move |address, _| {
            let (app, title) = (from.clone(), name.clone());
            std::thread::spawn(move || show_site(&app, address.as_str(), &title));
            tauri::webview::NewWindowResponse::Deny
        })
        .build()?;
    Ok(())
}

/// Puts a picture in the place of one on a page: from a file, the copied one that the window shows, by its mark, or
/// the one that was copied last.
#[tauri::command(async)]
fn better_picture(app: State<App>, id: i64, file: Option<PathBuf>, shown: Option<String>) -> Answer<()> {
    if let Some(shown) = shown {
        let copied = app.copied.lock().unwrap_or_else(|e| e.into_inner());
        let Some((_, new)) = copied.as_ref().filter(|(mark, _)| *mark == shown) else {
            return Err(text(anyhow!("there is no copied picture")));
        };
        return app.with(|b| b.project.set_picture(id, Some(new)));
    }
    let new = match file {
        Some(file) => alif_ocr::better_picture(&file),
        None => copied_picture(),
    };
    let new = new.map_err(text)?;
    app.with(|b| b.project.set_picture(id, Some(&new)))
}

fn copied_picture() -> Result<NewPage> {
    let copied = arboard::Clipboard::new().and_then(|mut c| c.get_image());
    let copied = copied.map_err(|_| anyhow!("there is no copied picture"))?;
    alif_ocr::better_copied(copied.width as u32, copied.height as u32, copied.bytes.into_owned())
}

/// Text that was copied, here or in another program. The window may not look by itself.
#[derive(Serialize)]
struct CopiedText {
    html: Option<String>,
    text: Option<String>,
}

#[tauri::command(async)]
fn copied_text() -> CopiedText {
    let Ok(mut clipboard) = arboard::Clipboard::new() else { return CopiedText { html: None, text: None } };
    CopiedText { html: clipboard.get().html().ok(), text: clipboard.get_text().ok() }
}

/// What is known of a copied picture before it is used.
#[derive(Serialize)]
struct Copied {
    /// Tells it from other pictures, and is its address in the window.
    mark: String,
    width: u32,
    height: u32,
}

/// Looks whether a picture was copied. The window shows it before it takes the place of another.
#[tauri::command(async)]
fn look_at_copied(app: State<App>) -> Option<Copied> {
    let new = copied_picture().ok()?;
    let mark =
        new.image.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3));
    let copied = Copied { mark: format!("{mark:x}"), width: new.width, height: new.height };
    *app.copied.lock().unwrap_or_else(|e| e.into_inner()) = Some((copied.mark.clone(), new));
    Some(copied)
}

/// Says what a picture shows, for people who cannot see it.
#[tauri::command]
fn describe(app: State<App>, id: i64, description: Option<Description>) -> Answer<()> {
    app.with(|b| b.project.describe(id, description.clone()))
}

/// Shows the page's own picture again.
#[tauri::command]
fn picture_as_printed(app: State<App>, id: i64) -> Answer<()> {
    app.with(|b| b.project.set_picture(id, None))
}

/// The hadiths quoted on a page, each with the first line it stands in.
#[tauri::command(async)]
fn hadiths(app: AppHandle, state: State<App>, id: i64) -> Answer<Vec<(i64, Found)>> {
    let page = state.with(|b| b.project.page(id))?;
    let books = {
        let mut kept = state.hadiths.lock().unwrap_or_else(|e| e.into_inner());
        if kept.is_none() {
            let read = || {
                let file = hadith_file(&app)?;
                let found = File::open(&file).context("the hadith file is broken").and_then(Hadiths::new);
                if found.is_err() {
                    // So that it is fetched again.
                    let _ = std::fs::remove_file(&file);
                }
                found
            };
            *kept = Some(Arc::new(read().map_err(text)?));
        }
        kept.clone().expect("just read")
    };
    let found = books.find(&page.lines).map_err(text)?;
    Ok(found.into_iter().filter_map(|f| Some((page.lines.get(*f.lines.first()?)?.id, f))).collect())
}

/// Corrects the verses that touch some lines of a page, given by their places on it.
#[tauri::command(async)]
fn correct_verses(app: State<App>, id: i64, lines: Vec<usize>) -> Answer<()> {
    app.with(|b| {
        let mut page = b.project.page(id)?;
        let found = find_verses(&page.lines);
        let changed = correct(&mut page.lines, found.iter().filter(|v| v.lines.iter().any(|l| lines.contains(l))));
        b.project.correct_lines(&changed.iter().map(|&i| &page.lines[i]).collect::<Vec<_>>())
    })
}

/// Goes back to what was read in some lines of a page, and takes that as checked by the person.
#[tauri::command]
fn verses_as_read(app: State<App>, id: i64, lines: Vec<usize>) -> Answer<()> {
    app.with(|b| {
        let mut page = b.project.page(id)?;
        for &i in &lines {
            let line = page.lines.get_mut(i).context("the page has changed")?;
            line.text = line.ocr_text.clone();
            line.vowelled = false;
            line.reviewed = true;
        }
        b.project.correct_lines(&lines.iter().map(|&i| &page.lines[i]).collect::<Vec<_>>())
    })
}

/// Adds tashkeel to some lines of a page, or to all its lines when none are given. Tells if anything changed.
#[tauri::command(async)]
fn add_tashkeel(app: State<App>, id: i64, lines: Vec<i64>) -> Answer<bool> {
    // Not while holding the book: this can take a second.
    let mut page = app.with(|b| b.project.page(id))?;
    let before = page.lines.clone();
    let mut work = || {
        let runtime = Runtime::load(&find_folder("runtime", "ALIF_RUNTIME")?, 0)?;
        let mut vowels = Vowels::load(&runtime, &find_folder("models", "ALIF_MODELS")?)?;
        vowels.add(&mut page.lines, |l| lines.is_empty() || lines.contains(&l.id))
    };
    let changed = work().map_err(text)?;
    app.with(|b| {
        if b.project.page(id)?.lines != before {
            bail!("the page has changed");
        }
        if !changed.is_empty() {
            b.project.correct_lines(&changed.iter().map(|&i| &page.lines[i]).collect::<Vec<_>>())?;
        }
        Ok(!changed.is_empty())
    })
}

/// The fonts the saved text can have.
#[derive(Serialize)]
struct FontChoice {
    names: Vec<String>,
    /// The one that looks like the book, when one clearly does.
    closest: Option<String>,
    /// The one the person chose for this book before.
    chosen: Option<String>,
}

#[tauri::command(async)]
fn fonts(app: State<App>) -> Answer<FontChoice> {
    let path = app.with(|b| Ok(b.path.clone()))?;
    // Beside the open book: comparing the fonts can take seconds, and the window needs the book meanwhile.
    let look = || -> Result<FontChoice> {
        let (fonts, book) = (Fonts::installed(), Project::look(&path)?);
        Ok(FontChoice { names: fonts.names(), closest: fonts.closest(&book)?, chosen: chosen_font(&book)? })
    };
    look().map_err(text)
}

/// A page is asked for by its number, and other pictures by a word and a number: "thumb-" for a small one of a page,
/// "picture-" for one put in by a person, "scan-" for the scan of a page, "part-" for a part of a page.
fn picture_bytes(app: &App, path: &str) -> Answer<Vec<u8>> {
    let path = path.trim_start_matches('/');
    let (kind, id) = path.split_once('-').unwrap_or(("page", path));
    let what = id;
    let id = id.parse().unwrap_or(-1);
    match kind {
        "part" => review::part(app, what),
        "thumb" => review::thumb(app, id),
        "picture" => app.with(|b| b.project.picture(id)),
        "copied" => {
            let copied = app.copied.lock().unwrap_or_else(|e| e.into_inner());
            Ok(copied.as_ref().map(|(_, new)| new.image.clone()).unwrap_or_default())
        }
        "scan" => app.with(|b| b.project.scan(id)),
        _ => pages::draw(app, id).and_then(|()| app.with(|b| b.project.image(id))),
    }
}

fn picture(app: &App, path: &str) -> tauri::http::Response<Vec<u8>> {
    let answer = tauri::http::Response::builder();
    if path == "/search" {
        // Only once, so that going back in the window does not send the picture again.
        let page = std::mem::take(&mut *app.search.lock().unwrap_or_else(|e| e.into_inner()));
        let answer = answer.header("Content-Type", "text/html; charset=utf-8").header("Cache-Control", "no-store");
        return answer.body(page).expect("a plain answer");
    }
    match picture_bytes(app, path) {
        Ok(image) => answer
            .header("Content-Type", "image/jpeg")
            .header("Cache-Control", "no-store")
            // The window fetches a page once and shows it in many places.
            .header("Access-Control-Allow-Origin", "*")
            .body(image),
        Err(_) => answer.status(404).body(Vec::new()),
    }
    .expect("a plain answer")
}

/// Opens files in the app that is running, as if they were dropped on its window.
fn ask(app: &AppHandle, files: impl IntoIterator<Item = PathBuf>) {
    app.state::<App>().asked.lock().unwrap_or_else(|e| e.into_inner()).extend(files);
    let _ = app.emit("asked", ());
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

#[tauri::command]
fn take_asked(app: State<App>) -> Vec<PathBuf> {
    std::mem::take(&mut app.asked.lock().unwrap_or_else(|e| e.into_inner()))
}

fn main() {
    wait_for_the_last();
    tauri::Builder::default()
        // Two at once would read the same books. This one has to come first.
        .plugin(tauri_plugin_single_instance::init(|app, args, folder| {
            ask(app, args.iter().skip(1).map(|a| Path::new(&folder).join(a)).filter(|p| p.is_file()));
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(App::default())
        .manage(poetry::Poetry::default())
        .register_asynchronous_uri_scheme_protocol("page", |context, request, responder| {
            let app = context.app_handle().clone();
            // Beside the window, which goes on moving while small pictures are made.
            std::thread::spawn(move || responder.respond(picture(&app.state(), request.uri().path())));
        })
        .setup(|app| {
            if let Some(window) = app.get_webview_window("main") {
                // Where it cannot be placed, it still has to be seen.
                let _ = fit(&window);
                window.show()?;
            }
            // Files given on the command line, or dropped on the program's icon.
            let files: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).filter(|p| p.is_file()).collect();
            let app = app.handle().clone();
            library::go_on(&app);
            teams::go_on(&app);
            let Settings { steps, verses, tongue, .. } = settings::load(&app);
            let opened = match files.first() {
                Some(f) if f.extension().is_some_and(|e| e == "alif") => open_book(app, f.clone()),
                Some(_) => {
                    let new = NewBook {
                        files,
                        only: Vec::new(),
                        save_to: None,
                        steps: Some(steps),
                        reader: Reader::Offline,
                        verses,
                        tongue,
                    };
                    new_book(app, new).map(drop)
                }
                None => Ok(()),
            };
            if let Err(e) = opened {
                eprintln!("{e}");
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // The window saves the last typing before it closes. If it does not answer, it closes anyway.
            if window.label() != "main" {
                return;
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let app = window.app_handle().clone();
                let _ = app.emit("closing", ());
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(2));
                    quit(app);
                });
            }
        })
        .invoke_handler(tauri::generate_handler![
            new_book,
            open_book,
            resume,
            read_again,
            screen_ai,
            ai::ai,
            ai::set_ai,
            ai::forget_ai,
            ai::ai_spent,
            sample_pages,
            take_asked,
            look_for_update,
            open_downloads,
            pages_in,
            pages::set_order,
            pages::set_shapes,
            pages::split_pages,
            pages::turn,
            pages::find_fold,
            pages::find_shape,
            pages::try_shape,
            pages::add_pages,
            clean,
            stop_cleaning,
            close_book,
            quit,
            book,
            page,
            edit_line,
            settle_word,
            format_lines,
            table,
            new_table,
            new_picture,
            suggest::to_fetch,
            suggest::fetch_describer,
            suggest::delete_describers,
            suggest::suggest,
            has_hadiths,
            get_hadiths,
            search_picture,
            better_picture,
            look_at_copied,
            copied_text,
            picture_as_printed,
            describe,
            hadiths,
            correct_verses,
            verses_as_read,
            add_tashkeel,
            fonts,
            export::book_text,
            export::save_text,
            export::set_look,
            export::set_details,
            export::set_options,
            export::set_font,
            export::preview,
            export::preview_book,
            export::taken,
            export::export,
            settings,
            usual_settings,
            set_settings,
            delete_hadiths,
            poetry::poem_collections,
            poetry::add_poem_file,
            poetry::remove_poems,
            poetry::open_ashaar,
            poetry::known_verses,
            poetry::use_known_verses,
            review::undo,
            review::redo,
            review::set_done,
            review::settle_finding,
            review::history,
            review::checks,
            review::change_block,
            review::change_line,
            review::same_doubts,
            review::fix_words,
            review::find,
            review::replace,
            review::dictionary,
            review::learn,
            review::forget_word,
            review::read_area,
            review::compare,
            review::take,
            library::library,
            library::pause,
            library::rename_book,
            library::delete_book,
            library::restore_book,
            library::show_in_folder,
            library::storage,
            library::empty_deleted,
            teams::cloud_service,
            teams::open_cloud_page,
            teams::set_up_cloud,
            teams::remove_cloud,
            teams::share_book,
            teams::join_team,
            teams::team,
            teams::ask_team,
            teams::new_invitation,
            teams::leave_team,
            teams::look_at,
            teams::hold_page,
            teams::give_team_files,
            teams::page_version,
            teams::late_lines,
            teams::settle_late
        ])
        .build(tauri::generate_context!())
        .expect("the window could not be opened")
        .run(|app, event| match event {
            tauri::RunEvent::Exit => {
                app.state::<App>().set_cleaning(None);
                reading::finish(app);
                teams::finish(app);
            }
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Opened { urls } => ask(app, urls.iter().filter_map(|url| url.to_file_path().ok())),
            _ => {}
        });
}
