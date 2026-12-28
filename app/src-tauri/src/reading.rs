//! Reads the books of the queue, one after the other, beside the window.

use crate::queue::Queue;
use crate::review::Dictionary;
use crate::settings::Settings;
use crate::{ai, library, settings, text, waits_for, App, SAVE_TO};
use alif_core::places::know;
use alif_core::Project;
use alif_export::{save_book, Kind};
use alif_ocr::{
    add_planned, book_font, find_folder, has_work, read_waiting, redraw_all, unopened, use_given, Reader, Readers,
    Runtime,
};
use anyhow::Result;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

#[derive(Default)]
pub struct Reading(Mutex<Inner>);

#[derive(Default)]
struct Inner {
    queue: Queue,
    /// Pages are still being taken from the files of the book being read.
    adding: bool,
    /// What was told last about the book being read.
    work: Option<Work>,
    /// Why the last work on a book failed.
    troubles: HashMap<PathBuf, String>,
    working: bool,
    worker: Option<JoinHandle<()>>,
}

#[derive(Clone, Serialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum Work {
    Opening {
        done: usize,
        total: usize,
    },
    Cleaning {
        done: usize,
        total: usize,
    },
    Preparing,
    /// It goes on when the computer is plugged in.
    OnBattery,
    Reading {
        done: usize,
        total: usize,
    },
    Finished {
        saved: Option<PathBuf>,
    },
    Failed {
        message: String,
    },
}

/// Work and the book it is about. Cleaning files is about none.
#[derive(Clone, Serialize)]
pub struct Told {
    pub path: Option<PathBuf>,
    #[serde(flatten)]
    pub work: Work,
}

/// What the window shows of the queue.
#[derive(Serialize)]
pub struct QueueView {
    pub books: Vec<PathBuf>,
    pub paused: bool,
    pub work: Option<Work>,
}

impl Reading {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn view(&self) -> QueueView {
        let inner = self.lock();
        QueueView { books: inner.queue.all(), paused: inner.queue.paused, work: inner.work.clone() }
    }

    pub fn trouble(&self, path: &Path) -> Option<String> {
        self.lock().troubles.get(path).cloned()
    }

    /// Whether a book is being read, or will be without the person doing anything.
    pub fn is_coming(&self, path: &Path) -> bool {
        let inner = self.lock();
        !inner.queue.paused && inner.queue.all().iter().any(|p| p == path)
    }

    /// Whether pages of a book are still being taken from its files.
    pub fn is_adding(&self, path: &Path) -> bool {
        let inner = self.lock();
        inner.adding && inner.queue.is_now(path)
    }
}

/// Changes the queue, keeps it for the next start, and goes on reading.
pub fn change(app: &AppHandle, how: impl FnOnce(&mut Queue)) {
    let state = app.state::<App>();
    let mut inner = state.reading.lock();
    how(&mut inner.queue);
    let (books, paused) = (inner.queue.all(), inner.queue.paused);
    inner.troubles.retain(|path, _| !books.contains(path));
    if !inner.working {
        inner.working = true;
        let before = inner.worker.take();
        let app = app.clone();
        inner.worker = Some(std::thread::spawn(move || {
            // Never two sets of models in memory at once.
            if let Some(before) = before {
                let _ = before.join();
            }
            read_all(&app);
        }));
    }
    drop(inner);
    library::keep_queue(app, books, paused);
    let _ = app.emit("queue", ());
}

/// Takes a book out of the queue and waits until its file is free.
pub fn let_go(app: &AppHandle, path: &Path) {
    change(app, |q| q.remove(path));
    wait(|| !app.state::<App>().reading.lock().queue.holds(path));
}

/// Stops the work and waits for it, because the reading library must not be taken away while it runs. The queue
/// is kept for the next start.
pub fn finish(app: &AppHandle) {
    {
        let state = app.state::<App>();
        let mut inner = state.reading.lock();
        inner.queue.held += 1;
        inner.queue.break_off();
    }
    // Until the thread is over, as it takes the models down last.
    wait(|| idle(app) && BUSY.try_lock().is_ok());
}

/// Held while the readers do something the person waits for. One at a time, as the models take much memory.
static BUSY: Mutex<()> = Mutex::new(());

fn idle(app: &AppHandle) -> bool {
    app.state::<App>().reading.lock().worker.as_ref().is_none_or(|w| w.is_finished())
}

fn wait(done: impl Fn() -> bool) {
    let started = Instant::now();
    while !done() && started.elapsed() < Duration::from_secs(60) {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Uses the readers for something the person waits for. The queue lets go of its own first and goes on after it.
pub fn with_readers<T>(app: &AppHandle, work: impl FnOnce(&mut Readers) -> Result<T>) -> Result<T> {
    let _one = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    change(app, |q| {
        q.held += 1;
        q.break_off();
    });
    wait(|| idle(app));
    let work = || -> Result<T> {
        let mut readers = load(app, settings::load(app).quiet)?;
        // What the person waits for is about the open book.
        if let Some(book) = app.state::<App>().lock().as_ref() {
            readers.speak(book.project.tongue()?)?;
        }
        if app.path().app_config_dir().is_ok_and(|d| d.join("ai.json").is_file()) {
            // Only used when the person chose it.
            let _ = readers.use_ai(ai::load(app)?, Some(ai::purse(app)));
        }
        work(&mut readers)
    };
    let done = work();
    change(app, |q| q.held -= 1);
    done
}

fn load(app: &AppHandle, quiet: bool) -> Result<Readers> {
    let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
    let runtime = find_folder("runtime", "ALIF_RUNTIME")?;
    let runtime = Runtime::load(&runtime, if quiet { (cores / 2).max(1) } else { 0 })?;
    let mut readers = Readers::load(&runtime, &find_folder("models", "ALIF_MODELS")?)?;
    readers.mark(settings::load(app).strict);
    Ok(readers)
}

fn read_all(app: &AppHandle) {
    let state = app.state::<App>();
    // Kept from book to book, as loading takes a moment.
    let mut readers = None;
    loop {
        let (path, stop) = {
            let mut inner = state.reading.lock();
            let Some(next) = inner.queue.next() else {
                inner.working = false;
                break;
            };
            inner.adding = true;
            inner.work = None;
            next
        };
        let _ = app.emit("queue", ());
        let job = Job { app: app.clone(), path: path.clone(), stop };
        let done = job.run(&mut readers);
        if let Err(e) = &done {
            // The models may be what failed.
            readers = None;
            // Files that cannot be opened make no book.
            library::drop_empty(app, &path);
            state.reading.lock().troubles.insert(path.clone(), format!("{e:#}"));
        }
        {
            let mut inner = state.reading.lock();
            inner.queue.done();
            inner.adding = false;
            inner.work = None;
        }
        let view = state.reading.view();
        library::keep_queue(app, view.books, view.paused);
        match done {
            Ok(Some(saved)) => job.tell(Work::Finished { saved }),
            Ok(None) => {}
            Err(e) => job.tell(Work::Failed { message: text(e) }),
        }
        let _ = app.emit("queue", ());
    }
}

fn on_battery() -> bool {
    use starship_battery::{Manager, State};
    let batteries = Manager::new().and_then(|m| m.batteries());
    // A computer without one, or one that does not tell, goes on.
    batteries.is_ok_and(|mut all| all.any(|b| b.is_ok_and(|b| b.state() == State::Discharging)))
}

/// Work on one book, on its own connection to the file, so editing never waits.
struct Job {
    app: AppHandle,
    path: PathBuf,
    stop: Arc<AtomicBool>,
}

impl Job {
    fn going(&self) -> bool {
        !self.stop.load(Ordering::Relaxed)
    }

    fn tell(&self, work: Work) {
        if self.going() {
            if !matches!(work, Work::Finished { .. } | Work::Failed { .. }) {
                self.app.state::<App>().reading.lock().work = Some(work.clone());
            }
            let _ = self.app.emit("work", Told { path: Some(self.path.clone()), work });
        }
    }

    /// Waits while the computer runs on its battery, if the person wants that.
    fn wait_for_power(&self) {
        let mut told = false;
        while self.going() && settings::load(&self.app).save_battery && on_battery() {
            if !told {
                self.tell(Work::OnBattery);
                told = true;
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    }

    /// Returns `None` if it was stopped, or else where the Word file was saved, if it was asked for.
    fn run(&self, readers: &mut Option<(bool, Readers)>) -> Result<Option<Option<PathBuf>>> {
        let mut project = Project::open(&self.path)?;
        let runtime = find_folder("runtime", "ALIF_RUNTIME")?;
        if unopened(&project)?.is_some() {
            // Large pages and the models together are too much for a small computer.
            *readers = None;
        }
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
        self.app.state::<App>().reading.lock().adding = false;
        // Pages of a shared book whose file the person gave.
        if has_work(&project)? {
            let given = use_given(&mut project, &runtime, &mut |done, total| {
                self.tell(Work::Opening { done, total });
                self.going()
            })?;
            if !given {
                return Ok(None);
            }
        }
        // Pages whose shape the person changed. Their pictures are made with every core, reading them comes after.
        let drawn = redraw_all(&mut project, &mut |done, total| {
            self.tell(Work::Cleaning { done, total });
            self.going()
        })?;
        if !drawn {
            return Ok(None);
        }
        if project.pages()?.iter().any(|p| p.wanted.is_some()) {
            self.tell(Work::Preparing);
            let Settings { quiet, strict, .. } = settings::load(&self.app);
            let readers = match readers.take() {
                Some((same, kept)) if same == quiet => readers.insert((quiet, kept)),
                old => {
                    drop(old);
                    readers.insert((quiet, load(&self.app, quiet)?))
                }
            };
            let readers = &mut readers.1;
            readers.mark(strict);
            readers.speak(project.tongue()?)?;
            readers.stop_with(self.stop.clone());
            if waits_for(&project)?.contains(&Reader::Ai) {
                readers.use_ai(ai::load(&self.app)?, Some(ai::purse(&self.app)))?;
            }
            let own = Dictionary::load(&self.app);
            let mut read = |reader: Reader, image: &_| {
                let (engine, mut page) = readers.read(reader, image)?;
                for line in &mut page.lines {
                    know(line, |word| own.has(word));
                }
                Ok((engine, page))
            };
            let all = read_waiting(&mut project, &mut read, &mut |done, total| {
                self.wait_for_power();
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
        if project.team()?.is_some() && project.waiting_in_team()? > 0 {
            // Others read too, and more pages may come to this computer.
            return Ok(None);
        }
        let to = project.note(SAVE_TO)?.map(PathBuf::from);
        if let Some(to) = &to {
            let font = if Kind::of(to)?.has_font() { book_font(&project)? } else { None };
            let options = alif_export::options(&project)?.unwrap_or(settings::load(&self.app).export);
            save_book(&project, to, &options, font.as_deref())?;
            // Only once: later changes are saved when the person asks.
            project.set_note(SAVE_TO, None)?;
        }
        Ok(Some(to))
    }
}
