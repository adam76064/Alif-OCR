//! The shared books: which they are, the work that goes on beside each, and what the window asks of them.

use crate::settings::{self, books_folder, read_or_default, write_whole};
use crate::{free_name, reading, text, Answer, App};
use alif_core::project::{lines_in, Late};
use alif_core::{Line, Project};
use alif_ocr::{give_files, has_screen_ai, has_work, needed_files, unopened, Needed};
use alif_share::cloud::{self, Service};
use alif_share::{code, code_of, find, key, secret, wait, Event, Fail, First, Host, HostKind};
use alif_share::{Invitation, Place, Session, Standing, View, Way};
use alif_team::{About, Ask, No, PageId, Reply};
use anyhow::{anyhow, bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

/// The note in a book that tells which entry of the file of teams is about it. What gives this person their rights is
/// only in that file, so that a book sent to somebody does not make them the leader.
const ROOM: &str = "team_room";

/// How long quitting waits for the last changes to be handed in.
const LAST: Duration = Duration::from_secs(4);

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum How {
    /// This computer keeps the shared copy.
    Here {
        key: [u8; 32],
        online: bool,
        relay: Option<String>,
    },
    /// The leader's service on Cloudflare keeps it.
    Cloud {
        url: String,
        owner: String,
    },
    Guest {
        place: Place,
    },
}

#[derive(Clone, Serialize, Deserialize)]
struct Kept {
    path: PathBuf,
    name: String,
    /// Proves to the keeper who this person is.
    key: String,
    /// What the invitation lets people in with.
    secret: String,
    code: Option<String>,
    /// The keeper knows this person already.
    known: bool,
    how: How,
}

type All = BTreeMap<String, Kept>;

struct Running {
    room: String,
    session: Session,
    host: Option<Arc<Host>>,
}

#[derive(Default)]
pub struct Teams {
    running: Mutex<HashMap<PathBuf, Arc<Running>>>,
    /// The page the person looks at. It stays theirs while they do.
    seen: Mutex<Option<PageId>>,
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|e| e.into_inner())
}

fn change_all<T>(app: &AppHandle, how: impl FnOnce(&mut All) -> T) -> Result<T> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = lock(&ONE);
    let file = app.path().app_config_dir()?.join("teams.json");
    let mut all: All = read_or_default(&file);
    let before = serde_json::to_string(&all)?;
    let done = how(&mut all);
    if serde_json::to_string(&all)? != before {
        write_whole(&file, &all)?;
    }
    Ok(done)
}

impl Teams {
    fn get(&self, path: &Path) -> Option<Arc<Running>> {
        lock(&self.running).get(path).cloned()
    }

    fn of(&self, path: &Path) -> Result<Arc<Running>> {
        self.get(path).context("this copy of a shared book is not connected to its team")
    }

    /// Takes pages that a change needs. Fails with a reason the person can understand.
    pub fn take(&self, path: &Path, pages: &[PageId]) -> Result<()> {
        let running = self.of(path)?;
        let given = running.session.hold(pages, false)?;
        if pages.iter().all(|p| given.contains(p)) {
            return Ok(());
        }
        self.let_go(&running, &given);
        let view = running.session.view();
        let who: BTreeSet<&str> = pages.iter().filter_map(|p| view.holder(*p)).collect();
        match who.first() {
            Some(name) => bail!("{name} is working on this page"),
            None => bail!("the leader gave this page to others"),
        }
    }

    /// Lets others have pages again, except the one the person looks at.
    fn let_go(&self, running: &Running, pages: &[PageId]) {
        let seen = *lock(&self.seen);
        pages.iter().filter(|p| Some(**p) != seen).for_each(|p| running.session.leave_page(*p));
    }

    pub fn done_with(&self, path: &Path, pages: &[PageId]) {
        if let Some(running) = self.get(path) {
            self.let_go(&running, pages);
        }
    }

    /// Those of some pages that this person can change now. Without a team that is all of them.
    pub fn reach(&self, path: &Path, shared: bool, pages: BTreeSet<PageId>) -> Result<BTreeSet<PageId>> {
        if !shared || pages.is_empty() {
            return Ok(pages);
        }
        let pages: Vec<PageId> = pages.into_iter().collect();
        Ok(self.of(path)?.session.hold(&pages, false)?.into_iter().collect())
    }
}

/// Goes on with every shared book that is still there.
pub fn go_on(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        for (_, kept) in change_all(&app, |all| all.clone()).unwrap_or_default() {
            if kept.path.is_file() {
                if let Err(e) = start(&app, &kept.path) {
                    eprintln!("{}: {e:#}", kept.path.display());
                }
            }
        }
    });
}

/// Begins the work beside a book, if it is shared and this computer has a part in its team.
pub fn start(app: &AppHandle, path: &Path) -> Result<()> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = lock(&ONE);
    let state = app.state::<App>();
    if state.teams.get(path).is_some() {
        return Ok(());
    }
    let Some(room) = Project::look(path)?.note(ROOM)? else { return Ok(()) };
    let kept = change_all(app, |all| {
        let kept = all.get_mut(&room)?;
        if kept.path != path {
            if kept.path.is_file() {
                // This is a second copy of the book.
                return None;
            }
            kept.path = path.into();
        }
        Some(kept.clone())
    })?;
    let Some(kept) = kept else { return Ok(()) };
    let host = match &kept.how {
        How::Here { key, online, relay } => {
            let kind = HostKind { key: *key, online: *online, relay: relay.clone(), code: kept.code.clone() };
            Some(Arc::new(wait(Host::start(path, &kind))?))
        }
        _ => None,
    };
    let (name, secret) = (kept.name.clone(), kept.secret.clone());
    let (way, first) = match &kept.how {
        How::Here { .. } => {
            let host = host.clone().expect("just made");
            let known = host.is_founded();
            (Way::Inside(host), if known { First::Known } else { First::Found { name, secret, code: kept.code } })
        }
        How::Cloud { url, owner } => {
            let way = Way::Out { place: Place::Cloud { url: url.clone() }, owner: Some(owner.clone()) };
            (way, if kept.known { First::Known } else { First::Found { name, secret, code: None } })
        }
        How::Guest { place } => {
            let way = Way::Out { place: place.clone(), owner: None };
            (way, if kept.known { First::Known } else { First::Join { name, secret } })
        }
    };
    let tell = teller(app.clone(), path.to_owned(), room.clone(), kept.known);
    let session = Session::start(path.into(), way, first, kept.key, tell)?;
    session.help(readers(app));
    lock(&state.teams.running).insert(path.into(), Arc::new(Running { room, session, host }));
    let _ = app.emit("team", path);
    Ok(())
}

#[derive(Clone, Serialize)]
struct Changed {
    path: PathBuf,
    pages: Vec<PageId>,
}

/// Passes on what happens in a team.
fn teller(app: AppHandle, path: PathBuf, room: String, known: bool) -> impl Fn(Event) + Send + Sync {
    let known = AtomicBool::new(known);
    let looking = Arc::new(AtomicBool::new(false));
    move |event| match event {
        Event::View => {
            if !known.load(Ordering::Relaxed) {
                let view = app.state::<App>().teams.get(&path).map(|r| r.session.view().standing);
                if matches!(view, Some(Standing::In | Standing::Waiting)) {
                    known.store(true, Ordering::Relaxed);
                    let _ = change_all(&app, |all| all.get_mut(&room).map(|k| k.known = true));
                }
            }
            let _ = app.emit("team", &path);
        }
        Event::Pages(pages) => drop(app.emit("team_pages", Changed { path: path.clone(), pages })),
        Event::Work => {
            // Many pages can come at once, and looking takes a moment.
            if looking.swap(true, Ordering::Relaxed) {
                return;
            }
            let (app, path, looking) = (app.clone(), path.clone(), looking.clone());
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(300));
                looking.store(false, Ordering::Relaxed);
                if Project::look(&path).and_then(|p| is_left(&p)).unwrap_or(false) {
                    reading::change(&app, |q| q.once_more(&path));
                }
            });
        }
    }
}

/// Whether the queue has something to do for a book.
fn is_left(project: &Project) -> Result<bool> {
    Ok(has_work(project)? || project.pages()?.iter().any(|p| p.wanted.is_some() || p.stale))
}

/// The readers this computer lends to its teams. Those that send pages away are used only by a leader, who agreed.
fn readers(app: &AppHandle) -> Vec<String> {
    let settings = settings::load(app);
    if !settings.help_read {
        return Vec::new();
    }
    let all = [("offline", true), ("screen_ai", has_screen_ai()), ("lens", settings.lens), ("ai", settings.ai)];
    all.into_iter().filter(|(_, there)| *there).map(|(name, _)| name.into()).collect()
}

/// Takes over what the person changed in the settings.
pub fn settings_changed(app: &AppHandle) {
    let readers = readers(app);
    let state = app.state::<App>();
    lock(&state.teams.running).values().for_each(|r| r.session.help(readers.clone()));
}

/// Ends the work beside a book and waits until its file is free. The team goes on.
pub fn stop(app: &AppHandle, path: &Path) {
    let running = lock(&app.state::<App>().teams.running).remove(path);
    if let Some(running) = running {
        running.session.flush(LAST);
        end(&running);
    }
}

fn end(running: &Running) {
    running.session.stop();
    if let Some(host) = &running.host {
        wait(host.stop());
    }
}

/// Hands in the last changes of all books before the app ends.
pub fn finish(app: &AppHandle) {
    let all: Vec<_> = lock(&app.state::<App>().teams.running).drain().map(|(_, r)| r).collect();
    let each = |running: Arc<Running>| {
        std::thread::spawn(move || {
            running.session.flush(LAST);
            end(&running);
        })
    };
    for thread in all.into_iter().map(each).collect::<Vec<_>>() {
        let _ = thread.join();
    }
}

/// The person's own service at Cloudflare.
fn service_of(app: &AppHandle) -> Result<Option<Service>> {
    Ok(read_or_default(&service_file(app)?))
}

fn service_file(app: &AppHandle) -> Result<PathBuf> {
    Ok(app.path().app_config_dir()?.join("cloud.json"))
}

// ---- what the window asks

#[tauri::command]
pub fn cloud_service(app: AppHandle) -> Answer<Option<String>> {
    Ok(service_of(&app).map_err(text)?.map(|s| s.url))
}

/// Shows where a token for this can be made, in the person's browser.
#[tauri::command]
pub fn open_cloud_page(app: AppHandle) -> Answer<()> {
    use tauri_plugin_opener::OpenerExt;
    app.opener().open_url(cloud::TOKEN_PAGE, None::<&str>).map_err(|e| e.to_string())
}

/// Sets the service up. The token is needed only for this, so it is not kept.
#[tauri::command(async)]
pub fn set_up_cloud(app: AppHandle, token: String) -> Answer<String> {
    let set = || -> Result<String> {
        let service = cloud::set_up(&token, service_of(&app)?.as_ref())?;
        write_whole(&service_file(&app)?, &Some(&service))?;
        service.wait(Duration::from_secs(90))?;
        Ok(service.url)
    };
    set().map_err(text)
}

/// Forgets the service on this computer. It goes on with the books it keeps.
#[tauri::command]
pub fn remove_cloud(app: AppHandle) -> Answer<()> {
    service_file(&app).and_then(|f| write_whole(&f, &None::<Service>)).map_err(text)
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Where {
    /// Only people on the same network can come in.
    Near,
    Online,
    Cloud,
}

/// Shares the open book. This person leads the team.
#[tauri::command(async)]
pub fn share_book(app: AppHandle, state: State<App>, name: String, at: Where, reviews: u8) -> Answer<()> {
    let share = || -> Result<()> {
        let path = state.with_plain(|b| {
            ensure!(b.project.team()?.is_none(), "this book is shared already");
            ensure!(unopened(&b.project)?.is_none(), "wait until all pages are opened");
            ensure!(b.project.without_source()?.is_empty(), "the file of some pages is not known");
            Ok(b.path.clone())
        })?;
        reading::let_go(&app, &path);
        let settings = settings::load(&app);
        let how = match at {
            Where::Near => How::Here { key: key(), online: false, relay: None },
            Where::Online => {
                How::Here { key: key(), online: true, relay: Some(settings.relay).filter(|r| !r.trim().is_empty()) }
            }
            Where::Cloud => {
                let service = service_of(&app)?.context("set up the service first")?;
                How::Cloud { url: service.room(), owner: service.owner }
            }
        };
        let here = matches!(how, How::Here { .. });
        let kept = Kept {
            path: path.clone(),
            name,
            key: secret(),
            secret: secret(),
            code: here.then(code),
            known: false,
            how,
        };
        begin(&app, kept)?;
        let running = state.teams.of(&path)?;
        wait_for(&running, |v| v.standing == Standing::In)?;
        if reviews > 1 {
            let about = About { reviews, ..running.session.view().about };
            running.session.ask(Ask::SetAbout { about })?;
        }
        Ok(())
    };
    share().map_err(text)
}

/// Notes a team in the book and in the file of teams, and starts the work.
fn begin(app: &AppHandle, kept: Kept) -> Result<()> {
    let (room, path) = (secret(), kept.path.clone());
    change_all(app, |all| all.insert(room.clone(), kept))?;
    let started = Project::open(&path).and_then(|mut p| p.set_note(ROOM, Some(&room))).and_then(|()| start(app, &path));
    if started.is_err() {
        forget(app, &room, &path)?;
    }
    started
}

fn forget(app: &AppHandle, room: &str, path: &Path) -> Result<()> {
    change_all(app, |all| all.remove(room))?;
    let mut project = Project::open(path)?;
    project.set_note(ROOM, None)?;
    if project.team()?.is_some() {
        project.end_team()?;
    }
    Ok(())
}

fn wait_for(running: &Running, good: impl Fn(&View) -> bool) -> Result<()> {
    for _ in 0..300 {
        let view = running.session.view();
        if good(&view) {
            return Ok(());
        }
        if let Standing::Refused(no) = view.standing {
            return Err(Fail::No(no).into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(anyhow!(Fail::Offline))
}

/// Makes a copy of a shared book, from an invitation or the short code of somebody on the same network.
#[tauri::command(async)]
pub fn join_team(
    app: AppHandle,
    state: State<App>,
    invitation: String,
    name: String,
    title: String,
) -> Answer<PathBuf> {
    let join = || -> Result<PathBuf> {
        let invitation = match code_of(&invitation) {
            Some(code) => {
                let at = wait(find(&code))?;
                Invitation { place: Place::Computer { at, online: false, relay: None }, secret: code, title }
            }
            None => Invitation::parse(&invitation)?,
        };
        let folder = books_folder(&app)?;
        std::fs::create_dir_all(&folder).with_context(|| format!("cannot make the folder {}", folder.display()))?;
        let path = free_name(&folder, &file_name(&invitation.title));
        let near = matches!(invitation.place, Place::Computer { online: false, .. });
        Project::create(&path, &invitation.title)?;
        let kept = Kept {
            path: path.clone(),
            name,
            key: secret(),
            secret: invitation.secret,
            code: None,
            known: false,
            how: How::Guest { place: invitation.place },
        };
        let joined = begin(&app, kept).and_then(|()| {
            let running = state.teams.of(&path)?;
            wait_for(&running, |v| matches!(v.standing, Standing::Waiting | Standing::In))
        });
        if let Err(e) = joined {
            let room = state.teams.get(&path).map(|r| r.room.clone());
            stop(&app, &path);
            if let Some(room) = room {
                change_all(&app, |all| all.remove(&room))?;
            }
            let _ = std::fs::remove_file(&path);
            // The code was heard on the network, but the way in is closed.
            if near && matches!(e.downcast_ref(), Some(Fail::Offline)) {
                return Err(anyhow!("the leader's computer does not answer. Its firewall may block Alif-OCR"));
            }
            return Err(e);
        }
        Ok(path)
    };
    join().map_err(text)
}

/// A title from somebody else, made fit to be the name of a file.
fn file_name(title: &str) -> String {
    let good = |c: &char| !c.is_control() && !r#"\/:*?"<>|"#.contains(*c);
    let name: String = title.chars().filter(good).take(80).collect();
    let name = name.trim_matches([' ', '.']);
    if name.is_empty() { "Alif" } else { name }.into()
}

/// What the window shows about the team of the open book.
#[derive(Serialize)]
pub struct TeamInfo {
    /// `None` when this is only a copy, whose team is not known here.
    view: Option<View>,
    /// "near", "online", "cloud" or "guest".
    how: Option<&'static str>,
    /// Only people on the same network can be in it, as far as is known.
    code: Option<String>,
    invitation: Option<String>,
    needed: Vec<Needed>,
    late: Vec<Late>,
}

#[tauri::command(async)]
pub fn team(app: AppHandle, state: State<App>) -> Answer<Option<TeamInfo>> {
    let look = || -> Result<Option<TeamInfo>> {
        let (path, shared, needed, late, title) = state.with_plain(|b| {
            let p = &b.project;
            let shared = p.team()?.is_some() || p.note(ROOM)?.is_some();
            Ok((b.path.clone(), shared, needed_files(p)?, p.late()?, p.title()?))
        })?;
        if !shared {
            return Ok(None);
        }
        let Some(running) = state.teams.get(&path) else {
            return Ok(Some(TeamInfo { view: None, how: None, code: None, invitation: None, needed, late }));
        };
        let kept = change_all(&app, |all| all.get(&running.room).cloned())?;
        let (mut how, mut invitation) = ("guest", None);
        let mut shown = None;
        if let Some(kept) = kept {
            let place = match &kept.how {
                How::Guest { .. } => None,
                How::Cloud { url, .. } => {
                    how = "cloud";
                    Some(Place::Cloud { url: url.clone() })
                }
                How::Here { online, relay, .. } => {
                    how = if *online { "online" } else { "near" };
                    let host = running.host.as_ref().context("the door is closed")?;
                    let at = wait(host.address())?;
                    Some(Place::Computer { at, online: *online, relay: relay.clone() })
                }
            };
            if let Some(place) = place {
                invitation = Some(Invitation { place, secret: kept.secret, title }.text());
                shown = kept.code;
            }
        }
        let view = Some(running.session.view());
        Ok(Some(TeamInfo { view, how: Some(how), code: shown, invitation, needed, late }))
    };
    look().map_err(text)
}

fn open_path(state: &App) -> Answer<PathBuf> {
    state.with_plain(|b| Ok(b.path.clone())).map_err(text)
}

/// Passes a question on to the keeper.
#[tauri::command(async)]
pub fn ask_team(state: State<App>, ask: Ask) -> Answer<Reply> {
    let running = open_path(&state).and_then(|p| state.teams.of(&p).map_err(text))?;
    running.session.ask(ask).map_err(|e| e.to_string())
}

/// Makes the old invitation worthless and a new one.
#[tauri::command(async)]
pub fn new_invitation(app: AppHandle, state: State<App>) -> Answer<()> {
    let make = || -> Result<()> {
        let running = state.teams.of(&open_path(&state).map_err(anyhow::Error::msg)?)?;
        let (new, code) = (secret(), running.host.is_some().then(code));
        running.session.ask(Ask::Invite { secret: new.clone(), code: code.clone() })?;
        if let Some(host) = &running.host {
            host.show_code(code.as_deref());
        }
        change_all(&app, |all| all.get_mut(&running.room).map(|k| (k.secret, k.code) = (new, code))).map(drop)
    };
    make().map_err(text)
}

/// Leaves the team, or ends it when this person leads it. The book stays as it is.
#[tauri::command(async)]
pub fn leave_team(app: AppHandle, state: State<App>) -> Answer<()> {
    let leave = || -> Result<()> {
        let path = open_path(&state).map_err(anyhow::Error::msg)?;
        let Some(running) = state.teams.get(&path) else {
            // A copy without a team.
            let mut project = Project::open(&path)?;
            project.set_note(ROOM, None)?;
            return project.end_team();
        };
        let view = running.session.view();
        let over = matches!(view.standing, Standing::Refused(_));
        running.session.flush(LAST);
        let leads = view.leads() || matches!(view.you, Some(0));
        match running.session.ask(if leads { Ask::Close } else { Ask::Leave }) {
            Ok(_) | Err(Fail::No(No::NotMember | No::Removed | No::NotThere)) => {}
            // Somebody who waits, or whose leader is not there, just goes.
            Err(_) if over || !leads => {}
            Err(e) => return Err(e.into()),
        }
        reading::let_go(&app, &path);
        lock(&state.teams.running).remove(&path);
        end(&running);
        forget(&app, &running.room, &path)
    };
    leave().map_err(text)
}

/// Tells which page the person looks at, so that they can change it and others get the one before.
#[tauri::command(async)]
pub fn look_at(state: State<App>, id: Option<PageId>) {
    let before = std::mem::replace(&mut *lock(&state.teams.seen), id);
    let Some(before) = before.filter(|b| Some(*b) != id) else { return };
    if let Some(running) = open_path(&state).ok().and_then(|p| state.teams.get(&p)) {
        running.session.leave_page(before);
    }
}

/// Takes the page the person begins to work on, before the first change is saved.
#[tauri::command(async)]
pub fn hold_page(state: State<App>, id: PageId) -> Answer<()> {
    let path = open_path(&state)?;
    state.teams.take(&path, &[id]).map_err(text)
}

/// Takes the files the pages of a shared book come from. Returns the names of those that do not belong to it.
#[tauri::command(async)]
pub fn give_team_files(app: AppHandle, state: State<App>, files: Vec<PathBuf>) -> Answer<Vec<String>> {
    let path = open_path(&state)?;
    // Beside the open book, as reading a large file takes a moment.
    let strange = Project::open(&path).and_then(|mut p| give_files(&mut p, &files)).map_err(text)?;
    reading::change(&app, |q| q.once_more(&path));
    Ok(strange.iter().map(|f| f.file_name().unwrap_or_default().to_string_lossy().into_owned()).collect())
}

/// What a page said at some time, as lines.
#[tauri::command(async)]
pub fn page_version(state: State<App>, id: PageId, entry: u64) -> Answer<Vec<Line>> {
    let running = open_path(&state).and_then(|p| state.teams.of(&p).map_err(text))?;
    match running.session.ask(Ask::Version { page: id, entry }).map_err(|e| e.to_string())? {
        Reply::Content(content) => lines_in(&content.text).map_err(text),
        _ => Err("this is not there any more".into()),
    }
}

/// Work on a page that came after somebody else took it.
#[tauri::command]
pub fn late_lines(state: State<App>, id: i64) -> Answer<Vec<Line>> {
    state.with(|b| Ok(b.project.late_lines(id)?.1))
}

/// Uses that work in the place of what the page has now, or throws it away.
#[tauri::command(async)]
pub fn settle_late(state: State<App>, id: i64, take: bool) -> Answer<()> {
    state.with(|b| {
        if take {
            let (page, lines) = b.project.late_lines(id)?;
            b.project.put_text(page, &lines)?;
        }
        b.project.drop_late(id)
    })
}

/// Whether several people work on a book.
pub fn is_shared(project: &Project) -> bool {
    project.team().is_ok_and(|t| t.is_some())
}
