//! The keeper on the leader's computer, and the door to it.

use crate::keeper::Keeper;
use crate::pipe::{self, Pipe};
use alif_team::{Asked, MemberId, Out, Room, Tell, To};
use anyhow::{Context, Result};
use iroh::{Endpoint, EndpointAddr};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::mpsc;

/// How others reach the leader's computer.
#[derive(Debug, Clone, Default)]
pub struct HostKind {
    /// What the computer is known by. An invitation stays good as long as this is the same.
    pub key: [u8; 32],
    pub online: bool,
    pub relay: Option<String>,
    /// Shown to people on the same network.
    pub code: Option<String>,
}

pub struct Host {
    room: Arc<Mutex<Inner>>,
    ends: Vec<Endpoint>,
}

struct Inner {
    room: Room<Keeper>,
    links: HashMap<u64, Link>,
    next: u64,
}

struct Link {
    who: Option<MemberId>,
    to: mpsc::UnboundedSender<String>,
}

/// A connection that has not said who it is may not send more than this.
const STRANGER: usize = 16 << 10;
const MOST_STRANGERS: usize = 50;

fn lock(room: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    room.lock().unwrap_or_else(|e| e.into_inner())
}

impl Inner {
    fn online(&self) -> Vec<MemberId> {
        let mut all: Vec<MemberId> = self.links.values().filter_map(|l| l.who).collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// Answers one message. Returns `false` when the connection is to end.
    fn hear(&mut self, link: u64, text: &str, leader: bool) -> Result<bool> {
        let Some(Link { who, .. }) = self.links.get(&link) else { return Ok(false) };
        let who = *who;
        let Ok(asked) = serde_json::from_str::<Asked>(text) else { return Ok(false) };
        self.room.store.begin()?;
        let done = self.room.handle(who, &self.online(), asked, alif_core::project::now(), leader);
        // A refusal is kept too: wrong codes are counted.
        self.room.store.end(done.is_ok())?;
        let done = done.map_err(anyhow::Error::msg)?;
        if let Some(l) = self.links.get_mut(&link) {
            l.who = done.who;
        }
        self.send(done.out, Some(link));
        if let Some(cut) = done.cut {
            self.links.retain(|_, l| l.who != Some(cut));
        }
        if done.over {
            self.links.clear();
        }
        Ok(self.links.contains_key(&link))
    }

    fn send(&self, out: Vec<Out>, asker: Option<u64>) {
        let members = |inner: &Self| {
            let state = inner.room.members_in().unwrap_or_default();
            move |l: &Link| l.who.is_some_and(|w| state.contains(&w))
        };
        let is_in = members(self);
        for Out { to, tell } in out {
            let Ok(text) = serde_json::to_string::<Tell>(&tell) else { continue };
            for (id, link) in &self.links {
                let meant = match to {
                    To::Asker => Some(*id) == asker,
                    To::Member(who) => link.who == Some(who),
                    To::Others => Some(*id) != asker && is_in(link),
                    To::Everybody => is_in(link),
                };
                if meant {
                    let _ = link.to.send(text.clone());
                }
            }
        }
    }

    fn gone(&mut self, link: u64) {
        let who = self.links.remove(&link).and_then(|l| l.who);
        if who.is_some_and(|w| !self.online().contains(&w)) {
            if let Ok(out) = self.room.who_is_there(&self.online()) {
                self.send(out, None);
            }
        }
    }
}

/// Serves one connection until it ends.
async fn serve(room: Arc<Mutex<Inner>>, mut pipe: Pipe, leader: bool) {
    let link = {
        let mut inner = lock(&room);
        if !leader && inner.links.values().filter(|l| l.who.is_none()).count() >= MOST_STRANGERS {
            return;
        }
        inner.next += 1;
        let id = inner.next;
        inner.links.insert(id, Link { who: None, to: pipe.to });
        id
    };
    loop {
        let known = lock(&room).links.get(&link).is_some_and(|l| l.who.is_some());
        // Those who were taken out find their connection closed, also when they say nothing.
        let patience = Duration::from_secs(if known { 5 } else { 30 });
        let text = match tokio::time::timeout(patience, pipe.from.recv()).await {
            Ok(Some(text)) => text,
            Ok(None) => break,
            Err(_) if known && lock(&room).links.contains_key(&link) => continue,
            Err(_) => break,
        };
        if !known && text.len() > STRANGER && !leader {
            break;
        }
        let answered = lock(&room).hear(link, &text, leader);
        if !answered.unwrap_or_else(|e| {
            eprintln!("the shared book could not be written: {e:#}");
            false
        }) {
            break;
        }
    }
    lock(&room).gone(link);
}

async fn doorman(end: Endpoint, room: Arc<Mutex<Inner>>) {
    while let Some(incoming) = end.accept().await {
        let room = room.clone();
        tokio::spawn(async move {
            let open = async { pipe::accept(incoming.await?).await };
            if let Ok(Ok(pipe)) = tokio::time::timeout(Duration::from_secs(30), open).await {
                serve(room, pipe, false).await;
            }
        });
    }
}

impl Host {
    /// Opens the door to a book for others. The leader's own copy comes through [`Host::inside`].
    pub async fn start(book: &Path, kind: &HostKind) -> Result<Self> {
        let room = Room::new(Keeper::open(book)?);
        let room = Arc::new(Mutex::new(Inner { room, links: HashMap::new(), next: 0 }));
        let end = pipe::endpoint(Some(kind.key), kind.online, kind.relay.as_deref(), kind.code.as_deref()).await?;
        let mut ends = vec![end];
        if kind.online {
            // Where this fails, the long invitation still works.
            ends.extend(pipe::near(kind.key, kind.code.as_deref()).await);
        }
        for end in &ends {
            tokio::spawn(doorman(end.clone(), room.clone()));
        }
        Ok(Self { room, ends })
    }

    /// A connection for the leader's own copy. A team can be started only through this.
    pub fn inside(&self) -> Pipe {
        let (mine, other) = pipe::inside();
        tokio::spawn(serve(self.room.clone(), other, true));
        mine
    }

    /// Where others find this computer. Waits a moment for the relay when it is online.
    pub async fn address(&self) -> Result<EndpointAddr> {
        let end = self.ends.first().context("the door is closed")?;
        // The second end is there when it is online.
        if self.ends.len() > 1 {
            let _ = tokio::time::timeout(Duration::from_secs(8), end.online()).await;
        }
        Ok(end.addr())
    }

    pub async fn stop(&self) {
        lock(&self.room).links.clear();
        // What is on its way still arrives.
        tokio::time::sleep(Duration::from_millis(200)).await;
        for end in &self.ends {
            end.close().await;
        }
    }

    /// Shows people on the same network another code, or none.
    pub fn show_code(&self, code: Option<&str>) {
        if let Some(end) = self.ends.last() {
            pipe::show_code(end, code);
        }
    }

    /// Whether a team was started here.
    pub fn is_founded(&self) -> bool {
        lock(&self.room).room.is_founded().unwrap_or(false)
    }
}
