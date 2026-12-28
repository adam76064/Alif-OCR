//! The keeper of a shared book. Everything is read from the storage for each question and written before the answer,
//! so it can be stopped at any moment.

use crate::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// How long a page stays with somebody who does nothing.
pub const IDLE: Time = 30 * 60 * 1000;
/// How long a page taken along stays with its person.
pub const AWAY: Time = 3 * 24 * 60 * 60 * 1000;

/// People in one team, also those who left: everybody has numbers of their own for new lines.
const MOST_MEMBERS: usize = 200;
const MOST_WAITING: usize = 20;
/// Wrong tries with the short code before it stops working.
const MOST_MISSES: u32 = 30;
/// Pages sent in one answer.
const MOST_PAGES: usize = 50;

/// Where the keeper writes things down. All that one question changes must be kept together or not at all.
pub trait Store {
    fn get(&self, key: &str) -> Result<Option<String>, String>;
    fn put(&mut self, key: &str, value: &str) -> Result<(), String>;
    /// Every value whose key starts like this, ordered by key.
    fn list(&self, start: &str) -> Result<Vec<String>, String>;
    /// Forgets everything.
    fn clear(&mut self) -> Result<(), String>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum To {
    /// The connection the question came from.
    Asker,
    /// Every connection of one person.
    Member(MemberId),
    /// Every member in the team but the asker.
    Others,
    /// Every member in the team.
    Everybody,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Out {
    pub to: To,
    pub tell: Tell,
}

/// What follows from a question.
#[derive(Debug, Default)]
pub struct Done {
    /// To be sent in this order.
    pub out: Vec<Out>,
    /// Who the connection belongs to from now on.
    pub who: Option<MemberId>,
    /// The connections of this person are closed after sending.
    pub cut: Option<MemberId>,
    /// The team is over, so every connection is closed after sending.
    pub over: bool,
}

#[derive(Serialize, Deserialize)]
struct State {
    about: About,
    members: Vec<Kept>,
    heads: BTreeMap<PageId, Head>,
    /// Hashes of what lets people ask to join.
    secret: String,
    code: Option<String>,
    misses: u32,
    /// The number of the next entry of the history.
    next: u64,
}

#[derive(Serialize, Deserialize)]
struct Kept {
    #[serde(flatten)]
    member: Member,
    /// The hash of the key that proves who somebody is.
    key: String,
}

#[derive(Serialize, Deserialize)]
struct Past {
    #[serde(flatten)]
    entry: Entry,
    /// How the page was after it. `None` when only its mark changed.
    content: Option<Content>,
}

pub struct Room<S> {
    pub store: S,
}

const STATE: &str = "state";

fn page_key(page: PageId) -> String {
    format!("page/{page}")
}

fn past_key(page: PageId, entry: u64) -> String {
    format!("past/{page}/{entry:016}")
}

fn hash(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn parse<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, String> {
    serde_json::from_str(text).map_err(|e| format!("the shared book is damaged: {e}"))
}

fn write<T: Serialize>(value: &T) -> Result<String, String> {
    serde_json::to_string(value).map_err(|e| e.to_string())
}

/// Something that ends the work on a question.
enum Stop {
    No(No),
    /// The storage failed. The asker gets no answer and tries again later.
    Broken(String),
}

impl From<No> for Stop {
    fn from(no: No) -> Self {
        Stop::No(no)
    }
}

impl From<String> for Stop {
    fn from(e: String) -> Self {
        Stop::Broken(e)
    }
}

type Work<T> = Result<T, Stop>;

impl State {
    fn member(&self, id: MemberId) -> Option<&Member> {
        self.members.iter().map(|k| &k.member).find(|m| m.id == id)
    }

    fn member_mut(&mut self, id: MemberId) -> Work<&mut Member> {
        self.members.iter_mut().map(|k| &mut k.member).find(|m| m.id == id).ok_or(Stop::No(No::NotThere))
    }

    fn members(&self, online: &[MemberId]) -> Vec<Member> {
        let with = |m: &Member| Member { online: online.contains(&m.id), ..m.clone() };
        self.members.iter().map(|k| with(&k.member)).collect()
    }

    fn all(&self, you: MemberId, now: Time, online: &[MemberId]) -> Tell {
        let heads = self.heads.values().cloned().collect();
        Tell::All { you, now, about: self.about.clone(), members: self.members(online), heads }
    }

    fn head(&mut self, page: PageId) -> Work<&mut Head> {
        self.heads.get_mut(&page).ok_or(Stop::No(No::NotThere))
    }

    /// Who has a page now. Holds that ran out count for nothing.
    fn holder(&self, page: PageId, now: Time) -> Option<Hold> {
        self.heads.get(&page)?.hold.filter(|h| h.until > now)
    }

    /// Whether somebody may change the text of a page.
    fn may_change(&self, who: &Member, page: PageId, now: Time) -> bool {
        let reads = || self.holder(page, now).is_some_and(|h| h.by == who.id && h.reading);
        who.role == Role::Leader || who.pages.is_empty() || who.pages.contains(&page) || reads()
    }
}

impl<S: Store> Room<S> {
    pub fn new(store: S) -> Self {
        Self { store }
    }

    fn state(&self) -> Result<Option<State>, String> {
        self.store.get(STATE)?.map(|s| parse(&s)).transpose()
    }

    /// Whether a team was started here.
    pub fn is_founded(&self) -> Result<bool, String> {
        Ok(self.store.get(STATE)?.is_some())
    }

    /// Answers a question. `who` is whom the connection belongs to, as an earlier answer said, and `online` are all
    /// who are connected. An error means that nothing may be kept, and that the asker gets no answer.
    pub fn handle(
        &mut self,
        who: Option<MemberId>,
        online: &[MemberId],
        asked: Asked,
        now: Time,
        may_found: bool,
    ) -> Result<Done, String> {
        let mut done = Done { who, ..Done::default() };
        let n = asked.n;
        let answer = match self.work(asked.ask, online, now, may_found, &mut done) {
            Ok(reply) => Ok(reply),
            Err(Stop::No(no)) => {
                done.out.clear();
                Err(no)
            }
            Err(Stop::Broken(e)) => return Err(e),
        };
        done.out.push(Out { to: To::Asker, tell: Tell::Answer { n, answer } });
        Ok(done)
    }

    /// Everybody whom the others are told about, so not those who only asked to join.
    pub fn members_in(&self) -> Result<Vec<MemberId>, String> {
        let state = self.state()?;
        let all = state.iter().flat_map(|s| &s.members).map(|k| &k.member);
        Ok(all.filter(|m| m.standing == Standing::In).map(|m| m.id).collect())
    }

    /// Tells the others who is there, after somebody came or went.
    pub fn who_is_there(&self, online: &[MemberId]) -> Result<Vec<Out>, String> {
        let Some(state) = self.state()? else { return Ok(Vec::new()) };
        Ok(vec![Out { to: To::Everybody, tell: Tell::Members(state.members(online)) }])
    }

    fn keep(&mut self, state: &State) -> Work<()> {
        Ok(self.store.put(STATE, &write(state)?)?)
    }

    fn work(&mut self, ask: Ask, online: &[MemberId], now: Time, may_found: bool, done: &mut Done) -> Work<Reply> {
        let state = self.state()?;
        if let Ask::Found { protocol, name, key, secret, code, about } = ask {
            same_version(protocol)?;
            if let Some(state) = state.as_ref().filter(|s| s.members[0].key == hash(&key)) {
                // The answer to the first time was lost on its way.
                return welcome(state, &state.members[0].member, online, now, done);
            }
            if !may_found || state.is_some() {
                return Err(No::NotAllowed.into());
            }
            let leader = Member {
                id: 0,
                name: name_of(&name),
                role: Role::Leader,
                standing: Standing::In,
                pages: Vec::new(),
                online: true,
            };
            let state = State {
                about: About { reviews: about.reviews.clamp(1, 2), ..about },
                members: vec![Kept { member: leader, key: hash(&key) }],
                heads: BTreeMap::new(),
                secret: hash(&secret),
                code: code.as_deref().map(hash),
                misses: 0,
                next: 1,
            };
            self.keep(&state)?;
            done.who = Some(0);
            done.out.push(Out { to: To::Asker, tell: state.all(0, now, &[0]) });
            return Ok(Reply::Fine);
        }
        let mut state = state.ok_or(No::NotThere)?;
        match ask {
            Ask::Hello { protocol, key } => {
                same_version(protocol)?;
                let key = hash(&key);
                let known = state.members.iter().find(|k| k.key == key).ok_or(No::NotMember)?;
                return welcome(&state, &known.member, online, now, done);
            }
            Ask::Join { protocol, name, key, secret } => {
                same_version(protocol)?;
                return self.join(state, name_of(&name), hash(&key), hash(&secret), online, now, done);
            }
            _ => {}
        }
        let me = done.who.and_then(|id| state.member(id)).cloned().ok_or(No::NotMember)?;
        match me.standing {
            Standing::In => {}
            Standing::Waiting => return Err(No::NotAllowed.into()),
            Standing::Out => return Err(No::Removed.into()),
        }
        let others = |tell| Out { to: To::Others, tell };
        let everybody = |tell| Out { to: To::Everybody, tell };
        let leads = || if me.role == Role::Leader { Ok(()) } else { Err(Stop::No(No::NotAllowed)) };
        match ask {
            Ask::Found { .. } | Ask::Hello { .. } | Ask::Join { .. } => unreachable!("answered above"),
            Ask::Hold { pages, away } => {
                let mut given = Vec::new();
                for page in pages {
                    let taken = state.holder(page, now).filter(|h| h.by != me.id).is_some();
                    if taken || !state.may_change(&me, page, now) {
                        continue;
                    }
                    let mine = state.holder(page, now);
                    let Ok(head) = state.head(page) else { continue };
                    let hold = mine.unwrap_or(Hold { by: me.id, until: 0, away, reading: false, entry: None });
                    let (away, reading) = (hold.away || away, false);
                    let until = hold.until.max(now + if away { AWAY } else { IDLE });
                    head.hold = Some(Hold { until, away, reading, ..hold });
                    given.push(page);
                }
                self.keep(&state)?;
                done.out.push(everybody(heads(&state, &given, now)));
                Ok(Reply::Given(given))
            }
            Ask::Release { pages } => {
                let mut freed = Vec::new();
                for page in pages {
                    let Ok(head) = state.head(page) else { continue };
                    if head.hold.is_some_and(|h| h.by == me.id || me.role == Role::Leader) {
                        head.hold = None;
                        freed.push(page);
                    }
                }
                self.keep(&state)?;
                done.out.push(everybody(heads(&state, &freed, now)));
                Ok(Reply::Fine)
            }
            Ask::Save { page, base, content } => self.save(state, &me, page, base, content, now, done),
            Ask::Mark { page, done: right } => {
                if state.holder(page, now).is_some_and(|h| h.by != me.id) {
                    return Err(No::Held.into());
                }
                if !state.may_change(&me, page, now) {
                    return Err(No::NotAllowed.into());
                }
                let head = state.head(page)?;
                match right {
                    true if head.reviews.contains(&me.id) => return Ok(Reply::Fine),
                    true => head.reviews.push(me.id),
                    false if head.reviews.is_empty() => return Ok(Reply::Fine),
                    false => head.reviews.clear(),
                }
                let what = if right { What::Reviewed } else { What::Reopened };
                self.remember(&mut state, page, &me, now, what, None)?;
                self.keep(&state)?;
                done.out.push(everybody(heads(&state, &[page], now)));
                Ok(Reply::Fine)
            }
            Ask::Get { pages } => {
                let mut all = Vec::new();
                for page in pages.into_iter().take(MOST_PAGES) {
                    if let (Some(head), Some(content)) = (state.heads.get(&page), self.content(page)?) {
                        all.push((head.clone(), content));
                    }
                }
                Ok(Reply::Pages(all))
            }
            Ask::PutPicture { id, data } => {
                self.store.put(&format!("picture/{id}"), &data)?;
                Ok(Reply::Fine)
            }
            Ask::GetPicture { id } => {
                Ok(Reply::Picture(self.store.get(&format!("picture/{id}"))?.ok_or(No::NotThere)?))
            }
            Ask::Work { count, readers } => {
                let waits = |page: &PageId| {
                    let head = state.heads.get(page);
                    let reader = head.and_then(|h| h.wanted.as_ref());
                    reader.is_some_and(|r| readers.contains(r)) && state.holder(*page, now).is_none()
                };
                let given: Vec<PageId> = state.about.order.iter().copied().filter(waits).take(count).collect();
                for page in &given {
                    let hold = Hold { by: me.id, until: now + IDLE, away: false, reading: true, entry: None };
                    state.head(*page)?.hold = Some(hold);
                }
                if !given.is_empty() {
                    self.keep(&state)?;
                    done.out.push(everybody(heads(&state, &given, now)));
                }
                Ok(Reply::Given(given))
            }
            Ask::History { page } => {
                let past = self.store.list(&format!("past/{page}/"))?;
                let past = past.iter().map(|p| parse::<Past>(p)).collect::<Result<Vec<_>, _>>()?;
                Ok(Reply::History(past.into_iter().map(|p| p.entry).collect()))
            }
            Ask::Version { page, entry } => Ok(Reply::Content(self.past(page, entry)?)),
            Ask::Leave => {
                if me.role == Role::Leader {
                    return Err(No::NotAllowed.into());
                }
                take_out(&mut state, me.id)?;
                self.keep(&state)?;
                done.out.push(others(Tell::Members(state.members(&without(online, me.id)))));
                done.out.push(others(all_heads(&state, now)));
                done.cut = Some(me.id);
                Ok(Reply::Fine)
            }
            Ask::Close => {
                leads()?;
                self.store.clear()?;
                let still =
                    state.members.iter().map(|k| &k.member).filter(|m| m.id != me.id && m.standing != Standing::Out);
                done.out.extend(still.map(|m| Out { to: To::Member(m.id), tell: Tell::Removed }));
                done.over = true;
                Ok(Reply::Fine)
            }
            Ask::SetAbout { about } => {
                leads()?;
                state.about = About { reviews: about.reviews.clamp(1, 2), ..about };
                self.keep(&state)?;
                done.out.push(everybody(Tell::About(state.about.clone())));
                Ok(Reply::Fine)
            }
            Ask::Accept { member } => {
                leads()?;
                let new = state.member_mut(member)?;
                if new.standing != Standing::Waiting {
                    return Ok(Reply::Fine);
                }
                new.standing = Standing::In;
                self.keep(&state)?;
                done.out.push(Out { to: To::Member(member), tell: state.all(member, now, online) });
                done.out.push(everybody(Tell::Members(state.members(online))));
                Ok(Reply::Fine)
            }
            Ask::Remove { member } => {
                leads()?;
                if state.member_mut(member)?.role == Role::Leader {
                    return Err(No::NotAllowed.into());
                }
                take_out(&mut state, member)?;
                self.keep(&state)?;
                done.out.push(Out { to: To::Member(member), tell: Tell::Removed });
                done.out.push(everybody(Tell::Members(state.members(&without(online, member)))));
                done.out.push(everybody(all_heads(&state, now)));
                done.cut = Some(member);
                Ok(Reply::Fine)
            }
            Ask::Assign { member, pages } => {
                leads()?;
                state.member_mut(member)?.pages = pages;
                self.keep(&state)?;
                done.out.push(everybody(Tell::Members(state.members(online))));
                Ok(Reply::Fine)
            }
            Ask::Invite { secret, code } => {
                leads()?;
                (state.secret, state.code, state.misses) = (hash(&secret), code.as_deref().map(hash), 0);
                self.keep(&state)?;
                Ok(Reply::Fine)
            }
            Ask::Restore { page, entry } => {
                leads()?;
                if state.holder(page, now).is_some_and(|h| h.by != me.id) {
                    return Err(No::Held.into());
                }
                let content = self.past(page, entry)?;
                self.put_back(&mut state, page, content, &me, now, done)?;
                self.keep(&state)?;
                Ok(Reply::Fine)
            }
            Ask::TakeBack { member } => {
                leads()?;
                let (mut back, mut left) = (0, Vec::new());
                for page in state.heads.keys().copied().collect::<Vec<_>>() {
                    let past = self.store.list(&format!("past/{page}/"))?;
                    let past = past.iter().map(|p| parse::<Past>(p)).collect::<Result<Vec<_>, _>>()?;
                    let texts: Vec<&Past> = past.iter().filter(|p| p.content.is_some()).collect();
                    if !texts.iter().any(|p| p.entry.by == member && p.entry.what == What::Changed) {
                        continue;
                    }
                    let before = texts.iter().rev().find(|p| p.entry.by != member || p.entry.what != What::Changed);
                    let last = texts.last().is_some_and(|p| p.entry.by == member && p.entry.what == What::Changed);
                    let held = state.holder(page, now).is_some_and(|h| h.by != me.id);
                    match before.and_then(|p| p.content.clone()) {
                        Some(content) if last && !held => {
                            self.put_back(&mut state, page, content, &me, now, done)?;
                            back += 1;
                        }
                        // Taken back already, or changed by somebody since.
                        _ if !last && texts.last().is_some_and(|p| p.entry.what == What::Restored) => {}
                        _ => left.push(page),
                    }
                }
                self.keep(&state)?;
                Ok(Reply::TakenBack { back, left })
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn join(
        &mut self,
        mut state: State,
        name: String,
        key: String,
        secret: String,
        online: &[MemberId],
        now: Time,
        done: &mut Done,
    ) -> Work<Reply> {
        let by_code = state.code.as_ref() == Some(&secret) && state.misses < MOST_MISSES;
        if state.secret != secret && !by_code {
            state.misses = state.misses.saturating_add(1);
            // Written before it is refused: the count is what makes guessing useless.
            self.keep(&state)?;
            return Err(No::WrongInvitation.into());
        }
        if let Some(known) = state.members.iter_mut().find(|k| k.key == key) {
            // Somebody who left may ask again.
            if known.member.standing == Standing::Out {
                known.member.standing = Standing::Waiting;
                known.member.name = name;
            }
            let member = known.member.clone();
            self.keep(&state)?;
            return welcome(&state, &member, online, now, done);
        }
        let waiting = state.members.iter().filter(|k| k.member.standing == Standing::Waiting).count();
        if waiting >= MOST_WAITING || state.members.len() >= MOST_MEMBERS {
            return Err(No::Full.into());
        }
        let member = Member {
            id: state.members.len() as MemberId,
            name,
            role: Role::Reviewer,
            standing: Standing::Waiting,
            pages: Vec::new(),
            online: true,
        };
        state.members.push(Kept { member: member.clone(), key });
        self.keep(&state)?;
        welcome(&state, &member, online, now, done)
    }

    #[allow(clippy::too_many_arguments)]
    fn save(
        &mut self,
        mut state: State,
        me: &Member,
        page: PageId,
        base: u64,
        mut content: Content,
        now: Time,
        done: &mut Done,
    ) -> Work<Reply> {
        let leads = me.role == Role::Leader;
        let old = self.content(page)?;
        let Some(old) = old else {
            if !leads || base != 0 {
                return Err(No::NotThere.into());
            }
            let head = Head { page, version: 0, by: me.id, at: now, hold: None, reviews: Vec::new(), wanted: None };
            state.heads.insert(page, head);
            self.change(&mut state, page, content, me, now, What::First, done)?;
            self.keep(&state)?;
            return Ok(Reply::Version(1));
        };
        if state.holder(page, now).is_some_and(|h| h.by != me.id) {
            return Err(No::Held.into());
        }
        if !state.may_change(me, page, now) {
            return Err(No::NotAllowed.into());
        }
        if !leads {
            content.place = old.place.clone();
        }
        let version = state.head(page)?.version;
        if content == old {
            // Also when the answer to the same change was lost on its way.
            return Ok(Reply::Version(version));
        }
        if base != version {
            return Err(No::Old.into());
        }
        let read = content.text.get("engine") != old.text.get("engine");
        if content.text != old.text {
            let head = state.head(page)?;
            if !head.reviews.is_empty() && head.reviews != [me.id] {
                head.reviews = vec![me.id];
            }
        }
        if let Some(hold) = state.head(page)?.hold.as_mut().filter(|h| h.until > now) {
            hold.until = hold.until.max(now + IDLE);
        }
        let what = if read { What::Read } else { What::Changed };
        let version = self.change(&mut state, page, content, me, now, what, done)?;
        self.keep(&state)?;
        Ok(Reply::Version(version))
    }

    /// Gives a page another content and tells the others.
    #[allow(clippy::too_many_arguments)]
    fn change(
        &mut self,
        state: &mut State,
        page: PageId,
        content: Content,
        me: &Member,
        now: Time,
        what: What,
        done: &mut Done,
    ) -> Work<u64> {
        self.store.put(&page_key(page), &write(&content)?)?;
        self.remember(state, page, me, now, what, Some(content.clone()))?;
        let head = state.head(page)?;
        head.version += 1;
        (head.by, head.at, head.wanted) = (me.id, now, content.wanted.clone());
        done.out.push(Out { to: To::Others, tell: Tell::Page { now, head: head.clone(), content } });
        // The asker gets the new head too, as its own mark on the page may have changed.
        done.out.push(Out { to: To::Asker, tell: heads(state, &[page], now) });
        Ok(state.head(page)?.version)
    }

    /// The leader puts back how a page was. The leader's own app has to be told as well.
    fn put_back(
        &mut self,
        state: &mut State,
        page: PageId,
        content: Content,
        me: &Member,
        now: Time,
        done: &mut Done,
    ) -> Work<()> {
        let now_there = self.content(page)?.ok_or(No::NotThere)?;
        // How the picture is made is not part of what is put back.
        let content = Content { place: now_there.place, wanted: None, ..content };
        state.head(page)?.reviews.clear();
        self.change(state, page, content.clone(), me, now, What::Restored, done)?;
        let head = state.head(page)?.clone();
        done.out.push(Out { to: To::Asker, tell: Tell::Page { now, head, content } });
        Ok(())
    }

    fn content(&self, page: PageId) -> Work<Option<Content>> {
        Ok(self.store.get(&page_key(page))?.map(|c| parse(&c)).transpose()?)
    }

    fn past(&self, page: PageId, entry: u64) -> Work<Content> {
        let past = self.store.get(&past_key(page, entry))?.ok_or(No::NotThere)?;
        if let Some(content) = parse::<Past>(&past)?.content {
            return Ok(content);
        }
        // Finding a page right changes nothing on it, so it says what it said before.
        for past in self.store.list(&format!("past/{page}/"))?.iter().rev() {
            if let Past { entry: Entry { entry: earlier, .. }, content: Some(content) } = parse(past)? {
                if earlier < entry {
                    return Ok(content);
                }
            }
        }
        Err(No::NotThere.into())
    }

    /// Writes a change into the history. What one person changes while holding a page is one entry.
    fn remember(
        &mut self,
        state: &mut State,
        page: PageId,
        me: &Member,
        now: Time,
        what: What,
        content: Option<Content>,
    ) -> Work<()> {
        let hold = state.holder(page, now).filter(|h| h.by == me.id);
        let same = hold.and_then(|h| h.entry).filter(|_| what == What::Changed);
        let entry = same.unwrap_or(state.next);
        state.next = state.next.max(entry + 1);
        if let Some(hold) = state.head(page)?.hold.as_mut().filter(|_| hold.is_some()) {
            // After a mark or a new reading, the next change is an entry of its own.
            hold.entry = (what == What::Changed).then_some(entry);
        }
        let past = Past { entry: Entry { entry, by: me.id, at: now, what }, content };
        Ok(self.store.put(&past_key(page, entry), &write(&past)?)?)
    }
}

fn same_version(protocol: u32) -> Work<()> {
    if protocol == PROTOCOL {
        Ok(())
    } else {
        Err(No::OtherVersion.into())
    }
}

/// A name as others see it: short, and without anything that could upset their windows.
fn name_of(name: &str) -> String {
    let clean: String = name.chars().filter(|c| !c.is_control()).take(60).collect();
    let clean = clean.trim();
    if clean.is_empty() {
        "?".into()
    } else {
        clean.into()
    }
}

fn heads(state: &State, pages: &[PageId], now: Time) -> Tell {
    Tell::Heads { now, heads: pages.iter().filter_map(|p| state.heads.get(p)).cloned().collect() }
}

fn all_heads(state: &State, now: Time) -> Tell {
    Tell::Heads { now, heads: state.heads.values().cloned().collect() }
}

fn without(online: &[MemberId], gone: MemberId) -> Vec<MemberId> {
    online.iter().copied().filter(|id| *id != gone).collect()
}

fn take_out(state: &mut State, id: MemberId) -> Work<()> {
    state.member_mut(id)?.standing = Standing::Out;
    state.heads.values_mut().filter(|h| h.hold.is_some_and(|h| h.by == id)).for_each(|h| h.hold = None);
    Ok(())
}

/// Answers somebody whom the keeper knows by now.
fn welcome(state: &State, who: &Member, online: &[MemberId], now: Time, done: &mut Done) -> Work<Reply> {
    let mut online = without(online, who.id);
    online.push(who.id);
    let here = match who.standing {
        Standing::Out => return Err(No::Removed.into()),
        Standing::Waiting => Tell::Wait { title: state.about.title.clone() },
        Standing::In => state.all(who.id, now, &online),
    };
    done.who = Some(who.id);
    done.out.push(Out { to: To::Asker, tell: here });
    done.out.push(Out { to: To::Others, tell: Tell::Members(state.members(&online)) });
    Ok(Reply::Fine)
}
