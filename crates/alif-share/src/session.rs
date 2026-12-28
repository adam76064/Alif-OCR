//! What goes on beside one copy of a shared book: it hands in what the person changed, takes in what others did, and
//! comes back by itself when the connection was lost.

use crate::host::Host;
use crate::pipe::{self, Pipe};
use crate::{runtime, wait, Place};
use alif_core::project::now;
use alif_core::Project;
use alif_team::{About, Ask, Asked, Content, Head, Member, MemberId, No, PageId, Reply, Role, Tell, PROTOCOL};
use anyhow::{Context, Result};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

/// How to reach the keeper.
#[derive(Clone)]
pub enum Way {
    /// On this computer.
    Inside(Arc<Host>),
    Out {
        place: Place,
        /* Proves that a team may be started in the cloud. */ owner: Option<String>,
    },
}

/// How this person comes in when the keeper does not know them yet.
#[derive(Debug, Clone)]
pub enum First {
    Found {
        name: String,
        secret: String,
        code: Option<String>,
    },
    Join {
        name: String,
        secret: String,
    },
    /// They were in before.
    Known,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    /// Not reached yet, or not any more. It tries again by itself.
    Offline,
    /// The leader has to answer first.
    Waiting,
    In,
    /// It is over: the leader took this person out, or the keeper does not know them.
    Refused(No),
}

/// What the window shows about the team.
#[derive(Debug, Clone, Serialize)]
pub struct View {
    pub standing: Standing,
    pub you: Option<MemberId>,
    pub about: About,
    pub members: Vec<Member>,
    pub heads: BTreeMap<PageId, Head>,
    /// What to add to the keeper's time to get the time of this computer.
    pub ahead: i64,
    /// Pages with changes that the keeper does not have yet.
    pub unsent: usize,
    /// Everything the others did is here.
    pub complete: bool,
    pub trouble: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The view is another one.
    View,
    /// Pages changed in this copy, because others changed them.
    Pages(Vec<PageId>),
    /// Something waits to be read or drawn on this computer.
    Work,
}

/// Why a question got no good answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fail {
    No(No),
    Offline,
}

impl std::fmt::Display for Fail {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let text = match self {
            Fail::Offline => "there is no connection to the team now",
            Fail::No(No::Held) => "someone else is working on this page",
            Fail::No(No::Old) => "someone changed the page meanwhile",
            Fail::No(No::NotAllowed) => "only the leader can do this",
            Fail::No(No::NotMember) => "you are not in this team",
            Fail::No(No::WrongInvitation) => "the invitation is wrong or not valid any more",
            Fail::No(No::Removed) => "you are not in this team any more",
            Fail::No(No::NotThere) => "this is not there any more",
            Fail::No(No::OtherVersion) => "the leader has another version of Alif-OCR",
            Fail::No(No::Full) => "too many people asked to join",
        };
        f.write_str(text)
    }
}

impl std::error::Error for Fail {}

type Answer = Result<Reply, Fail>;

enum Order {
    Ask(Ask, oneshot::Sender<Answer>),
    /// The person went to another page, so this one can go to somebody else once it is handed in.
    Leave(PageId),
    /// Hands in everything at once and says when it is done.
    Flush(oneshot::Sender<()>),
    /// The readers this computer offers to the team.
    Help(Vec<String>),
}

pub struct Session {
    orders: mpsc::UnboundedSender<Order>,
    view: Arc<Mutex<View>>,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

/// How long the person's own app waits for an answer.
const PATIENCE: Duration = Duration::from_secs(15);
/// Pages asked for at once.
const BATCH: usize = 8;
/// Pages asked for at once to be read here, and how few are left when more are asked for.
const READS: usize = 6;
const FEW: usize = 2;

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|e| e.into_inner())
}

impl Session {
    /// Starts the work beside a book. `key` proves who the person is and must stay the same.
    pub fn start(
        book: PathBuf,
        way: Way,
        first: First,
        key: String,
        tell: impl Fn(Event) + Send + Sync + 'static,
    ) -> Result<Self> {
        let project = Project::open(&book)?;
        let mut heads = BTreeMap::new();
        for (page, _, head) in project.heads()? {
            if let Some(head) = head.and_then(|h| serde_json::from_str::<Head>(&h).ok()) {
                heads.insert(page, head);
            }
        }
        let view = View {
            standing: Standing::Offline,
            you: project.team()?,
            about: About { title: project.title()?, reviews: 1, ..About::default() },
            members: project.note(MEMBERS)?.and_then(|m| serde_json::from_str(&m).ok()).unwrap_or_default(),
            heads,
            ahead: 0,
            unsent: project.unsent()?.len(),
            complete: false,
            trouble: None,
        };
        let view = Arc::new(Mutex::new(view));
        let (orders, take) = mpsc::unbounded_channel();
        let mut work = Work {
            project,
            view: view.clone(),
            tell: Box::new(tell),
            first,
            key,
            to: None,
            next: 0,
            asked: HashMap::new(),
            leaving: BTreeSet::new(),
            busy: BTreeSet::new(),
            wanted: BTreeSet::new(),
            held_back: HashMap::new(),
            sent_pictures: BTreeSet::new(),
            reading: BTreeSet::new(),
            readers: Vec::new(),
            flush: Vec::new(),
            waited: false,
            last_view: 0,
        };
        let task = runtime().spawn(async move { work.run(way, take).await });
        Ok(Self { orders, view, task: Mutex::new(Some(task)) })
    }

    pub fn view(&self) -> View {
        lock(&self.view).clone()
    }

    /// Asks the keeper and waits for the answer. Not to be called from the network's own threads.
    pub fn ask(&self, ask: Ask) -> Answer {
        let (send, answer) = oneshot::channel();
        self.orders.send(Order::Ask(ask, send)).map_err(|_| Fail::Offline)?;
        let answer = async { tokio::time::timeout(PATIENCE, answer).await };
        wait(answer).ok().and_then(|a| a.ok()).unwrap_or(Err(Fail::Offline))
    }

    /// Takes pages for this person. Returns those that were given.
    pub fn hold(&self, pages: &[PageId], away: bool) -> Result<Vec<PageId>, Fail> {
        match self.ask(Ask::Hold { pages: pages.into(), away })? {
            Reply::Given(pages) => Ok(pages),
            _ => Ok(Vec::new()),
        }
    }

    pub fn leave_page(&self, page: PageId) {
        let _ = self.orders.send(Order::Leave(page));
    }

    pub fn help(&self, readers: Vec<String>) {
        let _ = self.orders.send(Order::Help(readers));
    }

    /// Hands in everything, as far as that works within the time.
    pub fn flush(&self, patience: Duration) -> bool {
        let (send, done) = oneshot::channel();
        if self.orders.send(Order::Flush(send)).is_err() {
            return false;
        }
        wait(async { tokio::time::timeout(patience, done).await }).is_ok_and(|d| d.is_ok())
    }

    /// Ends the work and waits until the file is free.
    pub fn stop(&self) {
        if let Some(task) = lock(&self.task).take() {
            task.abort();
            let _ = wait(async { tokio::time::timeout(Duration::from_secs(5), task).await });
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(task) = lock(&self.task).take() {
            task.abort();
        }
    }
}

/// What an answer is for.
enum For {
    Person(oneshot::Sender<Answer>),
    /// The first words on a connection.
    Coming,
    Save {
        page: PageId,
        done: bool,
    },
    /// The mark of the person went along with nothing else.
    Mark(PageId),
    Pages(Vec<PageId>),
    Picture(i64),
    Reads,
    Nothing,
}

/// The names of the members, for when there is no connection.
const MEMBERS: &str = "team_members";

struct Work {
    project: Project,
    view: Arc<Mutex<View>>,
    tell: Box<dyn Fn(Event) + Send + Sync>,
    first: First,
    key: String,
    to: Option<mpsc::UnboundedSender<String>>,
    next: u64,
    asked: HashMap<u64, For>,
    /// Pages to be let go once they are handed in.
    leaving: BTreeSet<PageId>,
    /// Pages on their way to the keeper.
    busy: BTreeSet<PageId>,
    /// Pages still to be asked for.
    wanted: BTreeSet<PageId>,
    /// Pages that came before their pictures, by the first picture they lack.
    held_back: HashMap<i64, Vec<(Head, Content)>>,
    sent_pictures: BTreeSet<i64>,
    /// Pages this computer took to read them.
    reading: BTreeSet<PageId>,
    readers: Vec<String>,
    flush: Vec<oneshot::Sender<()>>,
    /// Pages of the book were still waiting to be read.
    waited: bool,
    last_view: usize,
}

impl Work {
    async fn run(&mut self, way: Way, mut orders: mpsc::UnboundedReceiver<Order>) {
        let mut pause = 1;
        loop {
            let connect = open(&way, matches!(self.first, First::Found { .. }));
            tokio::pin!(connect);
            let mut tick = tokio::time::interval(Duration::from_secs(1));
            // The person can go on asking meanwhile, and is told at once that there is no connection.
            let pipe = loop {
                tokio::select! {
                    pipe = &mut connect => break pipe,
                    order = orders.recv() => match order {
                        Some(order) => self.without_connection(order),
                        None => return,
                    },
                    _ = tick.tick() => self.count(),
                }
            };
            match pipe {
                Ok(pipe) => {
                    pause = 1;
                    if let Err(e) = self.talk(pipe, &mut orders).await {
                        self.show(|v| v.trouble = Some(format!("{e:#}")));
                    }
                }
                Err(e) => {
                    let no = e.downcast_ref::<Fail>().copied();
                    self.show(|v| match no {
                        Some(Fail::No(no)) => v.standing = Standing::Refused(no),
                        _ => v.trouble = Some(format!("{e:#}")),
                    })
                }
            }
            self.over();
            if matches!(lock(&self.view).standing, Standing::Refused(_)) {
                // Only questions are left, and the answer to all is no.
                while let Some(order) = orders.recv().await {
                    self.without_connection(order);
                }
                return;
            }
            let until = tokio::time::Instant::now() + Duration::from_secs(pause);
            pause = (pause * 2).min(10);
            loop {
                tokio::select! {
                    order = orders.recv() => match order {
                        Some(order) => self.without_connection(order),
                        None => return,
                    },
                    _ = tick.tick() => self.count(),
                    _ = tokio::time::sleep_until(until) => break,
                }
            }
        }
    }

    fn without_connection(&mut self, order: Order) {
        match order {
            Order::Ask(_, answer) => drop(answer.send(Err(Fail::Offline))),
            Order::Leave(page) => drop(self.leaving.insert(page)),
            Order::Help(readers) => self.readers = readers,
            Order::Flush(done) => drop(done),
        }
    }

    /// Forgets what was on its way, as the connection is gone.
    fn over(&mut self) {
        self.to = None;
        for (_, what) in std::mem::take(&mut self.asked) {
            if let For::Person(answer) = what {
                let _ = answer.send(Err(Fail::Offline));
            }
        }
        self.busy.clear();
        self.held_back.clear();
        self.flush.clear();
        self.sent_pictures.clear();
        self.show(|v| {
            if !matches!(v.standing, Standing::Refused(_)) {
                v.standing = Standing::Offline;
            }
            v.complete = false;
            v.members.iter_mut().for_each(|m| m.online = false);
        });
    }

    fn show(&self, change: impl FnOnce(&mut View)) {
        change(&mut lock(&self.view));
        (self.tell)(Event::View);
    }

    fn ask(&mut self, ask: Ask, what: For) {
        self.next += 1;
        let text = serde_json::to_string(&Asked { n: self.next, ask }).expect("a question is plain data");
        if self.to.as_ref().is_some_and(|to| to.send(text).is_ok()) {
            self.asked.insert(self.next, what);
        } else if let For::Person(answer) = what {
            let _ = answer.send(Err(Fail::Offline));
        }
    }

    async fn talk(&mut self, mut pipe: Pipe, orders: &mut mpsc::UnboundedReceiver<Order>) -> Result<()> {
        self.to = Some(pipe.to);
        let (protocol, key) = (PROTOCOL, self.key.clone());
        let ask = match self.first.clone() {
            First::Known => Ask::Hello { protocol, key },
            First::Join { name, secret } => Ask::Join { protocol, name, key, secret },
            First::Found { name, secret, code } => {
                Ask::Found { protocol, name, key, secret, code, about: self.about(1)? }
            }
        };
        self.ask(ask, For::Coming);
        let mut tick = tokio::time::interval(Duration::from_millis(500));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                text = pipe.from.recv() => {
                    let text = text.context("the connection was lost")?;
                    // Something a newer keeper says is passed over.
                    if let Ok(tell) = serde_json::from_str::<Tell>(&text) {
                        self.hear(tell)?;
                    }
                }
                order = orders.recv() => match order {
                    Some(Order::Ask(ask, answer)) => {
                        if let Ask::Hold { pages, .. } = &ask {
                            self.leaving.retain(|p| !pages.contains(p));
                        }
                        self.ask(ask, For::Person(answer));
                    }
                    Some(Order::Leave(page)) => {
                        self.leaving.insert(page);
                        self.hand_in()?;
                    }
                    Some(Order::Help(readers)) => self.readers = readers,
                    Some(Order::Flush(done)) => {
                        self.flush.push(done);
                        self.hand_in()?;
                    }
                    None => return Ok(()),
                },
                _ = tick.tick() => self.hand_in()?,
            }
            if matches!(lock(&self.view).standing, Standing::Refused(_)) {
                return Ok(());
            }
        }
    }

    fn about(&self, reviews: u8) -> Result<About> {
        let tongue = serde_json::to_value(self.project.tongue()?)?;
        Ok(About {
            title: self.project.title()?,
            tongue: tongue.as_str().unwrap_or_default().into(),
            order: self.project.pages()?.iter().map(|p| p.id).collect(),
            reviews,
        })
    }

    fn is_in(&self) -> bool {
        lock(&self.view).standing == Standing::In
    }

    fn leads(&self) -> bool {
        lock(&self.view).you == Some(0)
    }

    // ---- what the person did

    fn hand_in(&mut self) -> Result<()> {
        if !self.is_in() {
            return Ok(());
        }
        let unsent = self.project.unsent()?;
        for &page in &unsent {
            // Not too many at once, so that a question of the person never waits behind a whole book.
            if self.busy.len() >= BATCH {
                break;
            }
            if self.busy.contains(&page) {
                continue;
            }
            let shared = self.project.hand_in(page)?;
            for line in shared.text["lines"].as_array().into_iter().flatten() {
                if let Some(id) = line["better"]["id"].as_i64().filter(|id| !self.sent_pictures.contains(id)) {
                    let data = STANDARD.encode(self.project.picture(id)?);
                    self.ask(Ask::PutPicture { id, data }, For::Nothing);
                    self.sent_pictures.insert(id);
                }
            }
            let content = Content { place: shared.place, text: shared.text, wanted: shared.waiting };
            self.busy.insert(page);
            self.ask(Ask::Save { page, base: shared.version, content }, For::Save { page, done: shared.done });
        }
        // One whose picture is still to be made is not handed in yet.
        let stale = |p: &PageId| self.project.is_stale(*p).unwrap_or(false);
        let ready: Vec<PageId> = self.leaving.iter().copied().filter(|p| !unsent.contains(p) && !stale(p)).collect();
        if !ready.is_empty() {
            self.leaving.retain(|p| !ready.contains(p));
            // Pages taken along stay, whoever looks at them.
            let mine = |p: &PageId| {
                let view = lock(&self.view);
                let hold = view.heads.get(p).and_then(|h| h.hold);
                hold.is_some_and(|h| Some(h.by) == view.you && !h.away && !h.reading)
            };
            let pages: Vec<PageId> = ready.into_iter().filter(mine).collect();
            if !pages.is_empty() {
                self.ask(Ask::Release { pages }, For::Nothing);
            }
        }
        if unsent.is_empty() && self.busy.is_empty() {
            self.offer()?;
            self.flush.drain(..).for_each(|done| done.send(()).unwrap_or_default());
            if self.leads() {
                self.lead()?;
            }
        }
        self.waits(unsent.len());
        Ok(())
    }

    /// Tells how much waits to be sent while there is no connection.
    fn count(&mut self) {
        if let Ok(unsent) = self.project.unsent() {
            self.waits(unsent.len());
        }
    }

    fn waits(&mut self, unsent: usize) {
        if self.last_view != unsent {
            self.last_view = unsent;
            self.show(|v| v.unsent = unsent);
        }
    }

    /// What the leader's app does for the whole book.
    fn lead(&mut self) -> Result<()> {
        let there = lock(&self.view).about.clone();
        let here = self.about(there.reviews)?;
        if here != there {
            lock(&self.view).about = here.clone();
            self.ask(Ask::SetAbout { about: here }, For::Nothing);
        }
        let waits = self.project.waiting_in_team()? > 0;
        if self.waited && !waits {
            self.project.settle_headers()?;
        }
        self.waited = waits;
        Ok(())
    }

    /// Takes pages to be read on this computer, when it has none to read.
    fn offer(&mut self) -> Result<()> {
        let asked = self.asked.values().any(|a| matches!(a, For::Reads));
        if asked
            || self.reading.len() > FEW
            || self.readers.is_empty()
            || !self.wanted.is_empty()
            || !lock(&self.view).complete
        {
            return Ok(());
        }
        let any = {
            let view = lock(&self.view);
            let free = |h: &&Head| h.hold.is_none_or(|h| h.until + view.ahead <= now());
            let fits = |h: &&Head| h.wanted.as_ref().is_some_and(|w| self.readers.contains(w));
            view.heads.values().filter(free).any(|h| fits(&h))
        };
        if any && self.project.blanks()?.is_empty() {
            self.ask(Ask::Work { count: READS, readers: self.readers.clone() }, For::Reads);
        }
        Ok(())
    }

    // ---- what the keeper says

    fn hear(&mut self, tell: Tell) -> Result<()> {
        match tell {
            Tell::Answer { n, answer } => {
                if let Some(what) = self.asked.remove(&n) {
                    self.answered(what, answer)?;
                }
            }
            Tell::Wait { title } => {
                self.first = First::Known;
                self.show(|v| {
                    v.standing = Standing::Waiting;
                    v.about.title = title;
                    v.trouble = None;
                });
            }
            Tell::All { you, now: then, about, members, heads } => self.come_in(you, then, about, members, heads)?,
            Tell::About(about) => {
                if !self.leads() {
                    self.project.take_order(&about.title, &about.order)?;
                    self.take_tongue(&about)?;
                    (self.tell)(Event::Pages(Vec::new()));
                }
                self.show(|v| v.about = about);
            }
            Tell::Members(members) => {
                self.project.set_note(MEMBERS, Some(&serde_json::to_string(&members)?))?;
                self.show(|v| v.members = members);
            }
            Tell::Heads { now: then, heads } => {
                lock(&self.view).ahead = now() - then;
                self.set_heads(heads)?;
            }
            Tell::Page { now: then, head, content } => {
                lock(&self.view).ahead = now() - then;
                self.page(head, content)?;
            }
            Tell::Removed => self.show(|v| v.standing = Standing::Refused(No::Removed)),
        }
        Ok(())
    }

    fn take_tongue(&mut self, about: &About) -> Result<()> {
        if let Ok(tongue) = serde_json::from_value(serde_json::Value::String(about.tongue.clone())) {
            if self.project.tongue()? != tongue {
                self.project.set_tongue(tongue)?;
            }
        }
        Ok(())
    }

    fn come_in(
        &mut self,
        you: MemberId,
        then: i64,
        about: About,
        members: Vec<Member>,
        heads: Vec<Head>,
    ) -> Result<()> {
        self.first = First::Known;
        if self.project.team()? != Some(you) {
            self.project.start_team(you)?;
        }
        self.project.set_note(MEMBERS, Some(&serde_json::to_string(&members)?))?;
        if you != 0 {
            self.project.take_order(&about.title, &about.order)?;
            self.take_tongue(&about)?;
        }
        let have: HashMap<PageId, u64> = self.project.heads()?.into_iter().map(|h| (h.0, h.1)).collect();
        self.wanted = heads.iter().filter(|h| have.get(&h.page) != Some(&h.version)).map(|h| h.page).collect();
        // Pages given to this computer before it was closed.
        let mine = |h: &&Head| h.hold.is_some_and(|h| h.by == you && h.reading && h.until > then);
        self.reading = heads.iter().filter(mine).map(|h| h.page).collect();
        self.show(|v| {
            v.standing = Standing::In;
            v.you = Some(you);
            v.about = about;
            v.members = members;
            v.heads.clear();
            v.ahead = now() - then;
            v.trouble = None;
        });
        self.set_heads(heads)?;
        for page in self.reading.clone() {
            self.project.read_for_team(page)?;
        }
        if !self.reading.is_empty() {
            (self.tell)(Event::Work);
        }
        self.ask_for_pages();
        Ok(())
    }

    fn ask_for_pages(&mut self) {
        if self.asked.values().any(|a| matches!(a, For::Pages(_))) {
            return;
        }
        let pages: Vec<PageId> = self.wanted.iter().copied().take(BATCH).collect();
        if !pages.is_empty() {
            self.ask(Ask::Get { pages: pages.clone() }, For::Pages(pages));
        } else if !lock(&self.view).complete && self.held_back.is_empty() {
            self.show(|v| v.complete = true);
        }
    }

    fn set_heads(&mut self, heads: Vec<Head>) -> Result<()> {
        let (you, ahead) = {
            let mut view = lock(&self.view);
            heads.iter().for_each(|h| drop(view.heads.insert(h.page, h.clone())));
            (view.you, view.ahead)
        };
        let mut marked = Vec::new();
        for head in heads {
            let mine = head.hold.filter(|h| Some(h.by) == you).map_or(0, |h| h.until + ahead);
            if mine == 0 && self.reading.remove(&head.page) {
                self.project.unwant(head.page)?;
            }
            if self.project.set_head(head.page, &serde_json::to_string(&head)?, mine, !head.reviews.is_empty())? {
                marked.push(head.page);
            }
        }
        if !marked.is_empty() {
            (self.tell)(Event::Pages(marked));
        }
        (self.tell)(Event::View);
        Ok(())
    }

    /// Takes in a page. One with a picture that is not here yet waits for that.
    fn page(&mut self, head: Head, content: Content) -> Result<()> {
        if let Some(&missing) = self.project.missing_pictures(&content.text)?.first() {
            let waiting = self.held_back.entry(missing).or_default();
            waiting.retain(|(h, _)| h.page != head.page);
            waiting.push((head, content));
            if !self.asked.values().any(|a| matches!(a, For::Picture(id) if *id == missing)) {
                self.ask(Ask::GetPicture { id: missing }, For::Picture(missing));
            }
            return Ok(());
        }
        let page = head.page;
        // It waited for a picture while a newer one came.
        if lock(&self.view).heads.get(&page).is_some_and(|h| h.version > head.version) {
            return Ok(());
        }
        let known = self.project.heads()?.into_iter().find(|h| h.0 == page).map(|h| h.1);
        let unsent = self.project.unsent()?.contains(&page);
        // A leader who went back to an older copy of the book has older pages too.
        if known != Some(head.version) || unsent {
            self.project.take_in(page, head.version, &content.place, &content.text, content.wanted.as_deref())?;
            if known.is_none() && !self.leads() {
                let about = lock(&self.view).about.clone();
                self.project.take_order(&about.title, &about.order)?;
            }
            (self.tell)(Event::Pages(vec![page]));
            // Its picture may have to be made.
            (self.tell)(Event::Work);
        }
        self.wanted.remove(&page);
        self.set_heads(vec![head])
    }

    fn answered(&mut self, what: For, answer: Result<Reply, No>) -> Result<()> {
        match (what, answer) {
            (For::Person(to), answer) => drop(to.send(answer.map_err(Fail::No))),
            (For::Coming, Err(no)) => self.show(|v| v.standing = Standing::Refused(no)),
            (For::Coming | For::Nothing, _) => {}
            (For::Save { page, done }, Ok(Reply::Version(version))) => {
                self.busy.remove(&page);
                self.project.handed_in(page, version)?;
                let head = lock(&self.view).heads.get(&page).cloned();
                match head {
                    Some(head) if head.reviews.is_empty() == done => {
                        self.ask(Ask::Mark { page, done }, For::Mark(page));
                    }
                    Some(head) => self.set_heads(vec![head])?,
                    None => {}
                }
                if self.reading.contains(&page) && !self.is_to_be_read(page)? {
                    self.reading.remove(&page);
                    self.ask(Ask::Release { pages: vec![page] }, For::Nothing);
                }
                self.hand_in()?;
            }
            (For::Save { page, .. }, _) => {
                // Somebody was faster, so theirs comes in and this one is kept aside.
                self.ask(Ask::Get { pages: vec![page] }, For::Pages(vec![page]));
            }
            (For::Mark(page), answer) => {
                let head = lock(&self.view).heads.get(&page).cloned();
                match head {
                    // Done with it. The next change takes the page again.
                    Some(head) if answer.is_ok() && !head.reviews.is_empty() => drop(self.leaving.insert(page)),
                    Some(head) => self.set_heads(vec![head])?,
                    None => {}
                }
            }
            (For::Pages(asked), Ok(Reply::Pages(pages))) => {
                // A page that is not there any more is not waited for.
                self.wanted.retain(|p| !asked.contains(p));
                self.busy.retain(|p| !asked.contains(p));
                for (head, content) in pages {
                    self.page(head, content)?;
                }
                self.ask_for_pages();
            }
            (For::Picture(id), Ok(Reply::Picture(data))) => {
                let image = STANDARD.decode(data)?;
                for (head, content) in self.held_back.remove(&id).unwrap_or_default() {
                    let lines = content.text["lines"].as_array().into_iter().flatten();
                    let better = lines.map(|l| &l["better"]).find(|b| b["id"].as_i64() == Some(id));
                    let side = |name: &str| better.and_then(|b| b[name].as_u64()).unwrap_or(1) as u32;
                    self.project.add_picture(id, side("width"), side("height"), &image)?;
                    self.page(head, content)?;
                }
                self.ask_for_pages();
            }
            (For::Reads, Ok(Reply::Given(pages))) => {
                for page in &pages {
                    self.project.read_for_team(*page)?;
                    self.reading.insert(*page);
                }
                if !pages.is_empty() {
                    (self.tell)(Event::Work);
                }
            }
            (For::Pages(_) | For::Picture(_) | For::Reads, _) => {}
        }
        Ok(())
    }

    fn is_to_be_read(&self, page: PageId) -> Result<bool> {
        Ok(self.project.pages()?.iter().any(|p| p.id == page && p.wanted.is_some()))
    }
}

async fn open(way: &Way, found: bool) -> Result<Pipe> {
    match way {
        Way::Inside(host) => Ok(host.inside()),
        Way::Out { place: Place::Computer { at, online, relay }, .. } => {
            pipe::connect(at, *online, relay.as_deref()).await
        }
        Way::Out { place: Place::Cloud { url }, owner } => pipe::web(url, owner.as_deref().filter(|_| found)).await,
    }
}

impl View {
    /// Whether this person leads the team.
    pub fn leads(&self) -> bool {
        self.members.iter().any(|m| Some(m.id) == self.you && m.role == Role::Leader)
    }

    /// The name of somebody else who has a page now.
    pub fn holder(&self, page: PageId) -> Option<&str> {
        let hold = self.heads.get(&page)?.hold.filter(|h| Some(h.by) != self.you && h.until + self.ahead > now())?;
        self.members.iter().find(|m| m.id == hold.by).map(|m| m.name.as_str())
    }
}
