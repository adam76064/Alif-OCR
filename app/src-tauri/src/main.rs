#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! The Alif-OCR window. Screens are in `app/ui`; the work is done by the crates.

use alif_core::hadith::{Found, Hadiths};
use alif_core::project::{Format, PageInfo};
use alif_core::quran::{correct, find_verses, Verse};
use alif_core::table::{cell_of, change_table, shape, Shape, TableChange};
use alif_core::{link_notes, paragraphs, BBox, NewPage, Page, Project};
use alif_export::{save_book, Kind};
use alif_ocr::{
    add_planned, book_font, choose_font, chosen_font, clean_files, count_pages, fetch_hadiths, find_folder,
    has_screen_ai, make_picture, make_table, plan_files, read_offline, read_waiting, turn_page, unopened, AiSettings,
    Fonts, Reader, Readers, Runtime, Service, Steps, Vowels, CORRECT_VERSES, PRICES,
};
use anyhow::{anyhow, bail, ensure, Context, Result};
use serde::Serialize;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Default)]
struct App {
    book: Mutex<Option<Book>>,
    /// Set to stop the cleaning job going on, if any.
    cleaning: Mutex<Option<Arc<AtomicBool>>>,
    /// The hadith books, once they were needed.
    hadiths: Mutex<Option<Arc<Hadiths<File>>>>,
}

struct Book {
    project: Project,
    path: PathBuf,
    /// Set to stop the work going on for this book.
    stop: Arc<AtomicBool>,
    /// True while pages are still being taken from the chosen files.
    adding: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    /// Why the last work failed, for a window that was not there yet to be told.
    trouble: Arc<Mutex<Option<String>>>,
}

impl Book {
    fn new(project: Project, path: PathBuf) -> Self {
        Self {
            project,
            path,
            stop: Default::default(),
            adding: Default::default(),
            worker: None,
            trouble: Default::default(),
        }
    }

    fn wait_for_pages(&self) -> Result<()> {
        if self.adding.load(Ordering::Relaxed) {
            bail!("wait until all pages are opened");
        }
        Ok(())
    }
}

/// The note in a book that says where the Word file goes by itself once every page is read.
const SAVE_TO: &str = "save_to";

impl Drop for Book {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl App {
    fn lock(&self) -> MutexGuard<'_, Option<Book>> {
        self.book.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Stops any cleaning job and remembers the new one, if there is one.
    fn set_cleaning(&self, new: Option<Arc<AtomicBool>>) {
        let mut cleaning = self.cleaning.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(old) = std::mem::replace(&mut *cleaning, new) {
            old.store(true, Ordering::Relaxed);
        }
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
    /// Pages of the chosen files that are not in the book yet.
    unopened: usize,
    /// The readers other than the built-in one that pages not read yet wait for.
    online: Vec<Reader>,
    trouble: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(tag = "step", rename_all = "snake_case")]
enum Work {
    Opening { done: usize, total: usize },
    Cleaning { done: usize, total: usize },
    Preparing,
    Reading { done: usize, total: usize },
    Finished { saved: Option<PathBuf> },
    Failed { message: String },
}

/// Starts a new book from PDFs and pictures. With `save_to`, the Word file is written by itself
/// once every page is read. `fix` corrects the shape of the pages first. With a
/// `reader` other than the offline one, every page is sent away; the window has asked the person before this
/// is called. With `verses`,
/// clear verses of the Quran are corrected as the pages are read.
#[tauri::command]
fn new_book(
    app: AppHandle,
    files: Vec<PathBuf>,
    save_to: Option<PathBuf>,
    fix: bool,
    reader: Reader,
    verses: bool,
) -> Answer<()> {
    let start = || -> Result<()> {
        if let Some(to) = &save_to {
            Kind::of(to)?;
        }
        let title = files.first().context("no files were chosen")?.file_stem().unwrap_or_default().to_string_lossy();
        let folder = app.path().document_dir().or_else(|_| app.path().home_dir())?.join("Alif-OCR");
        std::fs::create_dir_all(&folder)?;
        let path = free_name(&folder, &title);
        let mut project = Project::create(&path, &title)?;
        plan_files(&mut project, &files, fix.then(Steps::for_reading), reader)?;
        project.set_note(CORRECT_VERSES, verses.then_some("yes"))?;
        project.set_note(SAVE_TO, save_to.as_deref().and_then(Path::to_str))?;
        app.state::<App>().set_cleaning(None);
        *app.state::<App>().lock() = Some(Book::new(project, path));
        begin(&app);
        Ok(())
    };
    start().map_err(text)
}

/// Opens a saved book and carries on reading any pages still waiting. Pages waiting for a service
/// are not sent before the person says so.
#[tauri::command]
fn open_book(app: AppHandle, path: PathBuf) -> Answer<()> {
    let project = Project::open(&path).map_err(text)?;
    let ask = waits_for(&project).map_err(text)?.iter().any(|r| *r != Reader::ScreenAi);
    app.state::<App>().set_cleaning(None);
    *app.state::<App>().lock() = Some(Book::new(project, path));
    if !ask {
        begin(&app);
    }
    Ok(())
}

/// The readers other than the built-in one that pages still wait for.
fn waits_for(project: &Project) -> Result<Vec<Reader>> {
    let pages = project.pages()?.into_iter().filter_map(|p| p.wanted);
    let wanted: Vec<Reader> = pages.chain(unopened(project)?.map(|p| p.reader)).collect();
    Ok([Reader::Lens, Reader::Ai, Reader::ScreenAi].into_iter().filter(|r| wanted.contains(r)).collect())
}

/// Goes on with the waiting pages, as planned or all with the built-in reader.
#[tauri::command]
fn resume(app: AppHandle, offline: bool) -> Answer<()> {
    if offline {
        app.state::<App>().with(|b| read_offline(&mut b.project))?;
    }
    begin(&app);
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
    app.state::<App>().with(|b| {
        b.wait_for_pages()?;
        b.project.want(id, reader)
    })?;
    begin(&app);
    Ok(())
}

/// Where the AI settings are kept: on this computer, for this person, and never in a book.
fn ai_file(app: &AppHandle) -> Result<PathBuf> {
    Ok(app.path().app_config_dir()?.join("ai.json"))
}

fn ai_settings(app: &AppHandle) -> Result<AiSettings> {
    let saved = std::fs::read(ai_file(app)?).ok();
    Ok(saved.and_then(|s| serde_json::from_slice(&s).ok()).unwrap_or_default())
}

/// What the window shows of the AI settings. The key itself never goes back to it.
#[derive(Serialize)]
struct AiInfo {
    service: Service,
    model: String,
    address: String,
    has_key: bool,
    known: Vec<KnownModel>,
}

/// A model whose price is known, in US dollars for a plain page and for a full one.
#[derive(Serialize)]
struct KnownModel {
    service: Service,
    model: &'static str,
    page: (f64, f64),
}

#[tauri::command]
fn ai(app: AppHandle) -> Answer<AiInfo> {
    let saved = ai_settings(&app).map_err(text)?;
    let known = PRICES.iter().map(|p| KnownModel { service: p.service, model: p.model, page: p.of_a_page() });
    Ok(AiInfo {
        service: saved.service,
        model: saved.model,
        address: saved.address,
        has_key: !saved.key.is_empty(),
        known: known.collect(),
    })
}

/// Keeps the AI settings. Without a new key, the old one stays if it is still for the same service.
#[tauri::command]
fn set_ai(app: AppHandle, mut settings: AiSettings) -> Answer<()> {
    let save = |settings: &mut AiSettings| -> Result<()> {
        let old = ai_settings(&app)?;
        if settings.key.trim().is_empty() && (old.service, &old.address) == (settings.service, &settings.address) {
            settings.key = old.key;
        }
        settings.check()?;
        let path = ai_file(&app)?;
        std::fs::create_dir_all(path.parent().context("no folder for settings")?)?;
        write_private(&path, &serde_json::to_vec(settings)?).context("cannot keep the AI settings")
    };
    save(&mut settings).map_err(text)
}

#[tauri::command]
fn forget_ai(app: AppHandle) -> Answer<()> {
    let forget = || -> Result<()> {
        let path = ai_file(&app)?;
        if path.exists() {
            std::fs::remove_file(path)?;
        }
        Ok(())
    };
    forget().map_err(text)
}

/// Writes a file that other people on this computer cannot read.
fn write_private(path: &Path, what: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    // On Windows the person's own folder is private already.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(what)
}

/// How many pages some files have, to tell what sending them may cost.
#[tauri::command(async)]
fn pages_in(files: Vec<PathBuf>) -> Answer<usize> {
    find_folder("runtime", "ALIF_RUNTIME").and_then(|runtime| count_pages(&files, &runtime)).map_err(text)
}

/// Turns a page a quarter to the right and reads it again on this computer.
#[tauri::command]
fn turn(app: AppHandle, id: i64) -> Answer<()> {
    app.state::<App>().with(|b| {
        b.wait_for_pages()?;
        turn_page(&mut b.project, id)
    })?;
    begin(&app);
    Ok(())
}

/// Cleans files and saves them without reading them. Any open book is closed first.
#[tauri::command]
fn clean(app: AppHandle, files: Vec<PathBuf>, steps: Steps, to: PathBuf) {
    let stop = Arc::new(AtomicBool::new(false));
    let state = app.state::<App>();
    *state.lock() = None;
    state.set_cleaning(Some(stop.clone()));
    let app = app.clone();
    std::thread::spawn(move || {
        let tell = |work: Work| {
            if !stop.load(Ordering::Relaxed) {
                let _ = app.emit("work", work);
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
    });
}

/// Stops cleaning. Nothing is saved when the target was a PDF.
#[tauri::command]
fn stop_cleaning(app: State<App>) {
    app.set_cleaning(None);
}

/// Closes the book. Pages still waiting are read when it is opened again. A book that never got a
/// page, because its files could not be opened, is not kept.
#[tauri::command]
fn close_book(app: State<App>) {
    let Some(book) = app.lock().take() else { return };
    if book.project.pages().is_ok_and(|p| p.is_empty()) && !book.adding.load(Ordering::Relaxed) {
        let path = book.path.clone();
        drop(book);
        let _ = std::fs::remove_file(path);
    }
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
    app.exit(0);
}

/// Stops the work and waits for it, because the reading library must not be taken away while it runs.
fn finish_work(app: &AppHandle) {
    let state = app.state::<App>();
    state.set_cleaning(None);
    let Some(mut book) = state.lock().take() else { return };
    book.stop.store(true, Ordering::Relaxed);
    let Some(worker) = book.worker.take() else { return };
    let started = std::time::Instant::now();
    while !worker.is_finished() && started.elapsed().as_secs() < 60 {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn free_name(folder: &Path, title: &str) -> PathBuf {
    let first = folder.join(format!("{title}.alif"));
    let numbered = (2..).map(|n| folder.join(format!("{title} ({n}).alif")));
    std::iter::once(first).chain(numbered).find(|p| !p.exists()).expect("some name is free")
}

/// Starts working on the open book. Work already going on for it is stopped first.
fn begin(app: &AppHandle) {
    let state = app.state::<App>();
    let mut open = state.lock();
    let Some(book) = open.as_mut() else { return };
    book.stop.store(true, Ordering::Relaxed);
    book.stop = Default::default();
    book.adding.store(unopened(&book.project).is_ok_and(|p| p.is_some()), Ordering::Relaxed);
    let before = book.worker.take();
    book.trouble = Default::default();
    let trouble = book.trouble.clone();
    let job = Job { path: book.path.clone(), stop: book.stop.clone(), adding: book.adding.clone(), app: app.clone() };
    book.worker = Some(std::thread::spawn(move || {
        // Never two sets of models in memory at once.
        if let Some(before) = before {
            let _ = before.join();
        }
        let done = job.run();
        job.adding.store(false, Ordering::Relaxed);
        match done {
            Ok(Some(saved)) => job.tell(Work::Finished { saved }),
            Ok(None) => {}
            Err(e) => {
                let message = text(e);
                *trouble.lock().unwrap_or_else(|e| e.into_inner()) = Some(message.clone());
                job.tell(Work::Failed { message });
            }
        }
    }));
}

/// Work beside the window, on its own connection to the project file, so editing never waits.
struct Job {
    app: AppHandle,
    path: PathBuf,
    stop: Arc<AtomicBool>,
    adding: Arc<AtomicBool>,
}

impl Job {
    fn going(&self) -> bool {
        !self.stop.load(Ordering::Relaxed)
    }

    fn tell(&self, work: Work) {
        if self.going() {
            let _ = self.app.emit("work", work);
        }
    }

    /// Returns `None` if it was stopped, or else where the Word file was saved, if it was asked for.
    fn run(&self) -> Result<Option<Option<PathBuf>>> {
        let mut project = Project::open(&self.path)?;
        let runtime = find_folder("runtime", "ALIF_RUNTIME")?;
        let added = add_planned(&mut project, &runtime, &mut |done, total| {
            self.tell(Work::Opening { done, total });
            self.going()
        });
        // When the files are gone, the pages already in the book can still be read.
        let trouble = match added {
            Ok(true) => None,
            Ok(false) => return Ok(None),
            Err(e) => Some(e),
        };
        self.adding.store(false, Ordering::Relaxed);
        if project.pages()?.iter().any(|p| p.wanted.is_some()) {
            self.tell(Work::Preparing);
            let models = find_folder("models", "ALIF_MODELS")?;
            let mut readers = Readers::load(&Runtime::load(&runtime, 0)?, &models)?;
            readers.stop_with(self.stop.clone());
            if waits_for(&project)?.contains(&Reader::Ai) {
                readers.use_ai(ai_settings(&self.app)?)?;
            }
            let mut read = |reader: Reader, image: &_| readers.read(reader, image);
            let all = read_waiting(&mut project, &mut read, &mut |done, total| {
                self.tell(Work::Reading { done, total });
                self.going()
            })?;
            if !all {
                return Ok(None);
            }
        }
        if let Some(e) = trouble {
            return Err(e);
        }
        let to = project.note(SAVE_TO)?.map(PathBuf::from);
        if let Some(to) = &to {
            let font = if Kind::of(to)?.has_font() { book_font(&project)? } else { None };
            save_book(&project, to, font.as_deref())?;
            // Only once: later changes are saved when the person asks.
            project.set_note(SAVE_TO, None)?;
        }
        Ok(Some(to))
    }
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
            trouble: b.trouble.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            unopened: plan.map_or(0, |p| p.total.saturating_sub(p.done).max(1)),
        })
    })
}

#[tauri::command]
fn page(app: State<App>, id: i64) -> Answer<PageView> {
    app.with(|b| {
        let page = b.project.page(id)?;
        let count = page.lines.iter().filter_map(cell_of).map(|c| c.table + 1).max().unwrap_or(0);
        Ok(PageView { tables: (0..count).map(|t| shape(&page.lines, t)).collect(), page })
    })
}

#[derive(Serialize)]
struct PageView {
    #[serde(flatten)]
    page: Page,
    tables: Vec<Shape>,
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

/// The first lines of the footnotes on a page whose numbers are not found in its text.
#[tauri::command]
fn untied_notes(app: State<App>, id: i64) -> Answer<Vec<i64>> {
    app.with(|b| Ok(link_notes(paragraphs(&b.project.page(id)?)).untied()))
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

/// The verses of the Quran on a page.
#[tauri::command(async)]
fn verses(app: State<App>, id: i64) -> Answer<Vec<Verse>> {
    // Not while holding the book: the first search takes a moment.
    let page = app.with(|b| b.project.page(id))?;
    Ok(find_verses(&page.lines))
}

fn hadith_file(app: &AppHandle) -> Result<PathBuf> {
    Ok(app.path().app_local_data_dir()?.join("hadiths.txt"))
}

/// Whether the hadith books are on this computer.
#[tauri::command]
fn has_hadiths(app: AppHandle) -> Answer<bool> {
    Ok(hadith_file(&app).map_err(text)?.is_file())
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
    let found = alif_ocr::search_picture(&jpeg, &language).map_err(text)?;
    show_site(&app, &found, &title).map_err(text)
}

/// Opens a web page in a window that can do nothing in the app: only the main window has rights.
fn show_site(app: &AppHandle, address: &str, title: &str) -> Result<()> {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let address: tauri::Url = address.parse()?;
    ensure!(matches!(address.scheme(), "https" | "http"), "this address cannot be opened: {address}");
    let label = format!("site-{}", COUNT.fetch_add(1, Ordering::Relaxed));
    let (from, name) = (app.clone(), title.to_owned());
    tauri::WebviewWindowBuilder::new(app, label, tauri::WebviewUrl::External(address))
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

/// Puts a picture in the place of one on a page: from a file, or the one that was copied last.
#[tauri::command(async)]
fn better_picture(app: State<App>, id: i64, file: Option<PathBuf>) -> Answer<()> {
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

/// Shows the page's own picture again.
#[tauri::command]
fn picture_as_printed(app: State<App>, id: i64) -> Answer<()> {
    app.with(|b| b.project.set_picture(id, None))
}

/// The hadiths quoted on a page.
#[tauri::command(async)]
fn hadiths(app: AppHandle, state: State<App>, id: i64) -> Answer<Vec<Found>> {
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
    books.find(&page.lines).map_err(text)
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

/// Takes back the last edit and returns the page and line it was on.
#[tauri::command]
fn undo(app: State<App>) -> Answer<Option<(i64, i64)>> {
    app.with(|b| match b.project.undo()? {
        Some(line) => Ok(Some((b.project.page_of(line)?, line))),
        None => Ok(None),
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
    let fonts = Fonts::installed();
    app.with(|b| {
        let (closest, chosen) = (fonts.closest(&b.project)?, chosen_font(&b.project)?);
        Ok(FontChoice { names: fonts.names(), closest, chosen })
    })
}

/// Keeps the font for the files of this book. Without a name, it is the one most like the book.
#[tauri::command]
fn set_font(app: State<App>, name: Option<String>) -> Answer<()> {
    app.with(|b| choose_font(&mut b.project, name.as_deref()))
}

#[tauri::command]
fn export(app: State<App>, path: PathBuf, font: Option<String>) -> Answer<()> {
    app.with(|b| save_book(&b.project, &path, font.as_deref()))
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(App::default())
        .register_uri_scheme_protocol("page", |context, request| {
            // A page is asked for by its number, a picture put in by a person by "picture-" and its number.
            let path = request.uri().path().trim_start_matches('/');
            let (picture, id) = path.strip_prefix("picture-").map_or((false, path), |id| (true, id));
            let id = id.parse().unwrap_or(-1);
            let answer = tauri::http::Response::builder();
            match context.app_handle().state::<App>().with(|b| {
                if picture {
                    b.project.picture(id)
                } else {
                    b.project.image(id)
                }
            }) {
                Ok(image) => {
                    answer.header("Content-Type", "image/jpeg").header("Cache-Control", "no-store").body(image)
                }
                Err(_) => answer.status(404).body(Vec::new()),
            }
            .expect("a plain answer")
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
            let opened = match files.first() {
                Some(f) if f.extension().is_some_and(|e| e == "alif") => open_book(app, f.clone()),
                Some(_) => new_book(app, files, None, true, Reader::Offline, true),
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
                    std::thread::sleep(std::time::Duration::from_secs(2));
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
            ai,
            set_ai,
            forget_ai,
            pages_in,
            turn,
            clean,
            stop_cleaning,
            close_book,
            quit,
            book,
            page,
            edit_line,
            settle_word,
            format_lines,
            untied_notes,
            table,
            new_table,
            new_picture,
            verses,
            has_hadiths,
            get_hadiths,
            search_picture,
            better_picture,
            picture_as_printed,
            hadiths,
            correct_verses,
            verses_as_read,
            add_tashkeel,
            undo,
            fonts,
            set_font,
            export
        ])
        .build(tauri::generate_context!())
        .expect("the window could not be opened")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                finish_work(app);
            }
        });
}
