//! Several copies of one book, joined as they are in the app.

use alif_core::project::{Reader, Source};
use alif_core::{BBox, Line, NewPage, Project, Shape};
use alif_share::{
    code, key, runtime, secret, Event, Fail, First, Host, HostKind, Invitation, Place, Session, Standing, Way,
};
use alif_team::{Ask, No, Reply};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn until(what: &str, mut good: impl FnMut() -> bool) {
    let start = Instant::now();
    while !good() {
        assert!(start.elapsed() < Duration::from_secs(40), "waited too long for: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn line(text: &str) -> Line {
    Line::new(BBox::new(1., 2., 30., 14.), text)
}

/// A book of so many pages, which were read or wait for it.
fn book(dir: &Path, pages: usize, read: bool) -> PathBuf {
    let path = dir.join("leader.alif");
    let mut p = Project::create(&path, "كتاب").unwrap();
    for k in 0..pages {
        let page = NewPage {
            image: vec![k as u8],
            width: 10,
            height: 20,
            error: None,
            printed: vec![],
            shape: Shape::default(),
            sideways: false,
        };
        let source = Source { file: "abc".into(), name: "كتاب.pdf".into(), page: k };
        p.add_pages(&[page], None, Some(&source), Reader::Offline, "x", "y").unwrap();
        let id = p.pages().unwrap()[k].id;
        if !read {
            continue;
        }
        p.set_page_result(id, "e", &[line(&format!("سطر {k}")), line("ثان")]).unwrap();
    }
    path
}

struct Copy {
    path: PathBuf,
    session: Session,
    events: Arc<Mutex<Vec<Event>>>,
}

impl Copy {
    fn start(path: PathBuf, way: Way, first: First, key: &str) -> Self {
        let events = Arc::new(Mutex::new(Vec::new()));
        let keep = events.clone();
        let session = Session::start(path.clone(), way, first, key.into(), move |e| keep.lock().unwrap().push(e));
        Self { path, session: session.unwrap(), events }
    }

    fn join(dir: &Path, name: &str, invitation: &Invitation) -> Self {
        let path = dir.join(format!("{name}.alif"));
        Project::create(&path, "").unwrap();
        let first = First::Join { name: name.into(), secret: invitation.secret.clone() };
        Self::start(path, Way::Out { place: invitation.place.clone(), owner: None }, first, name)
    }

    fn book(&self) -> Project {
        Project::open(&self.path).unwrap()
    }

    fn is(&self, standing: Standing) -> bool {
        self.session.view().standing == standing
    }

    fn page(&self, k: usize) -> i64 {
        self.book().pages().unwrap()[k].id
    }

    fn texts(&self, page: i64) -> Vec<String> {
        self.book().page(page).map(|p| p.lines.into_iter().map(|l| l.text).collect()).unwrap_or_default()
    }

    fn write(&self, page: i64, text: &str) -> anyhow::Result<()> {
        let id = self.book().page(page)?.lines[0].id;
        self.book().edit_line(id, text)
    }

    /// Waits until a page is this person's in the book too.
    fn take(&self, page: i64) {
        assert_eq!(self.session.hold(&[page], false).unwrap(), [page]);
        let mut book = self.book();
        until("the page to be mine", || {
            let text = book.page(page).unwrap().lines[0].clone();
            book.edit_line(text.id, &text.text).is_ok()
        });
    }
}

struct Team {
    dir: tempfile::TempDir,
    host: Arc<Host>,
    kind: HostKind,
    leader: Copy,
    invitation: Invitation,
}

fn team(pages: usize, read: bool) -> Team {
    let dir = tempfile::tempdir().unwrap();
    let path = book(dir.path(), pages, read);
    let kind = HostKind { key: key(), ..HostKind::default() };
    let host = Arc::new(runtime().block_on(Host::start(&path, &kind)).unwrap());
    let secret = secret();
    let first = First::Found { name: "القائد".into(), secret: secret.clone(), code: None };
    let leader = Copy::start(path, Way::Inside(host.clone()), first, "leader");
    until("the leader to be in", || leader.is(Standing::In));
    until("everything to be handed in", || leader.book().unsent().unwrap().is_empty());
    let at = runtime().block_on(host.address()).unwrap();
    let invitation =
        Invitation { place: Place::Computer { at, online: false, relay: None }, secret, title: "x".into() };
    let invitation = Invitation::parse(&invitation.text()).unwrap();
    Team { dir, host, kind, leader, invitation }
}

impl Team {
    fn join(&self, name: &str) -> Copy {
        let copy = Copy::join(self.dir.path(), name, &self.invitation);
        until("the leader to be asked", || copy.is(Standing::Waiting));
        let find = || self.leader.session.view().members.into_iter().find(|m| m.name == name);
        until("the leader to see who asks", || find().is_some());
        self.leader.session.ask(Ask::Accept { member: find().unwrap().id }).unwrap();
        until("the copy to be whole", || copy.session.view().complete);
        copy
    }
}

#[test]
fn people_work_on_different_pages_of_one_book() {
    let team = team(60, true);
    let (leader, sara, omar) = (&team.leader, team.join("سارة"), team.join("عمر"));
    let (one, two) = (leader.page(0), leader.page(1));
    let book = sara.book();
    assert_eq!((book.title().unwrap(), book.pages().unwrap().len()), ("كتاب".into(), 60));
    assert_eq!(leader.book().page(two).unwrap(), book.page(two).unwrap());
    // Nobody can write on a page without having it, and only one has it.
    assert!(sara.write(one, "x").is_err());
    sara.take(one);
    assert_eq!(omar.session.hold(&[one, two], false).unwrap(), [two]);
    until("the names to be seen", || {
        let hold = omar.session.view().heads[&one].hold;
        hold.is_some_and(|h| Some(h.by) == sara.session.view().you)
    });
    sara.write(one, "من سارة").unwrap();
    until("the change to be everywhere", || [leader, &omar].iter().all(|c| c.texts(one)[0] == "من سارة"));
    assert!(leader.events.lock().unwrap().contains(&Event::Pages(vec![one])));
    // Marking it lets it go, so somebody else can look at it.
    leader.events.lock().unwrap().clear();
    sara.book().set_done(one, true).unwrap();
    until("the mark to be seen", || leader.book().pages().unwrap()[0].done);
    until("the window to hear of it", || leader.events.lock().unwrap().contains(&Event::Pages(vec![one])));
    until("the page to be free", || omar.session.view().heads[&one].hold.is_none());
    omar.take(one);
    omar.write(one, "من عمر").unwrap();
    until("the second change", || sara.texts(one)[0] == "من عمر");
    let Reply::History(past) = leader.session.ask(Ask::History { page: one }).unwrap() else { panic!() };
    assert!(past.len() >= 4, "{past:?}");
    // The leader's order reaches all.
    let mut order: Vec<i64> = leader.book().pages().unwrap().iter().map(|p| p.id).collect();
    order.reverse();
    leader.book().set_order(&order, &[]).unwrap();
    until("the new order", || sara.page(0) == order[0]);
    // Whoever is taken out keeps the copy and gets nothing more.
    let id = omar.session.view().you.unwrap();
    leader.session.ask(Ask::Remove { member: id }).unwrap();
    until("the end for one", || omar.is(Standing::Refused(No::Removed)));
    assert_eq!(omar.session.ask(Ask::Get { pages: vec![one] }), Err(Fail::Offline));
}

#[test]
fn work_goes_on_without_a_connection_and_comes_together_again() {
    let mut team = team(3, true);
    let sara = team.join("سارة");
    let omar = team.join("عمر");
    let pages: Vec<i64> = (0..3).map(|k| sara.page(k)).collect();
    sara.take(pages[0]);
    omar.take(pages[1]);
    runtime().block_on(team.host.stop());
    until("both to notice", || sara.is(Standing::Offline) && omar.is(Standing::Offline));
    assert_eq!(sara.session.hold(&[pages[2]], false), Err(Fail::Offline));
    sara.write(pages[0], "بلا اتصال").unwrap();
    until("the window to say that work waits", || sara.session.view().unsent == 1);
    sara.session.stop();
    // The leader starts the app again, with the same key at another port.
    team.leader.session.stop();
    team.host = Arc::new(runtime().block_on(Host::start(&team.leader.path, &team.kind)).unwrap());
    let way = Way::Inside(team.host.clone());
    team.leader = Copy::start(team.leader.path.clone(), way, First::Known, "leader");
    until("the leader to be back", || team.leader.is(Standing::In));
    // She starts hers with the new address, as looking around may be impossible here.
    let at = runtime().block_on(team.host.address()).unwrap();
    let way = Way::Out { place: Place::Computer { at, online: false, relay: None }, owner: None };
    let id = team.leader.session.view().heads[&pages[0]].hold.unwrap().by;
    assert_eq!(Some(id), sara.session.view().you);
    // Meanwhile the leader took the page from her and changed it.
    team.leader.session.ask(Ask::Release { pages: vec![pages[0]] }).unwrap();
    team.leader.take(pages[0]);
    team.leader.write(pages[0], "من القائد").unwrap();
    until("the leader's change to be kept", || team.leader.book().unsent().unwrap().is_empty());
    let sara = Copy::start(sara.path, way, First::Known, "سارة");
    until("the leader's page to win", || sara.texts(pages[0])[0] == "من القائد");
    // What she wrote is kept aside.
    let late = sara.book().late().unwrap();
    assert_eq!(late.len(), 1);
    assert_eq!(sara.book().late_lines(late[0].id).unwrap().1[0].text, "بلا اتصال");
    assert_eq!(team.leader.texts(pages[0])[0], "من القائد");
}

/// Needs a network where computers can look for each other, so it is run by hand.
#[test]
#[ignore]
fn a_lost_leader_is_found_again() {
    let mut team = team(1, true);
    let sara = team.join("سارة");
    let page = sara.page(0);
    sara.take(page);
    runtime().block_on(team.host.stop());
    until("her to notice", || sara.is(Standing::Offline));
    sara.write(page, "بلا اتصال").unwrap();
    team.leader.session.stop();
    // Long enough for her to be in the middle of a try that nobody answers.
    std::thread::sleep(std::time::Duration::from_secs(14));
    let back = std::time::Instant::now();
    team.host = Arc::new(runtime().block_on(Host::start(&team.leader.path, &team.kind)).unwrap());
    until("the change to arrive", || {
        team.leader.texts(page)[0] == "بلا اتصال" || {
            let way = Way::Inside(team.host.clone());
            if team.leader.is(Standing::Offline) {
                team.leader = Copy::start(team.leader.path.clone(), way, First::Known, "leader");
            }
            false
        }
    });
    let took = back.elapsed().as_secs();
    assert!(took < 12, "it took {took} seconds");
}

#[test]
fn a_wrong_invitation_is_refused() {
    let team = team(1, true);
    let wrong = Invitation { secret: code(), ..team.invitation.clone() };
    let copy = Copy::join(team.dir.path(), "غريب", &wrong);
    until("the refusal", || copy.is(Standing::Refused(No::WrongInvitation)));
    assert_eq!(team.leader.session.view().members.len(), 1);
}

#[test]
fn pages_are_read_by_whoever_offers() {
    let team = team(6, false);
    let sara = team.join("سارة");
    let mut book = sara.book();
    let ids: Vec<i64> = book.pages().unwrap().iter().map(|p| p.id).collect();
    for id in &ids {
        let page = NewPage {
            image: vec![1],
            width: 10,
            height: 20,
            error: None,
            printed: vec![],
            shape: Shape::default(),
            sideways: false,
        };
        book.fill(None, &[(*id, page)]).unwrap();
    }
    assert!(team.leader.book().waits().unwrap().is_empty());
    sara.session.help(vec!["offline".into()]);
    let start = Instant::now();
    while team.leader.book().waiting_in_team().unwrap() > 0 {
        assert!(start.elapsed() < Duration::from_secs(40), "pages were not read");
        for page in book.pages().unwrap() {
            if page.wanted.is_some() {
                book.set_page_result(page.id, "n", &[line("جديد")]).unwrap();
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    until("the results", || ids.iter().all(|&id| team.leader.texts(id) == ["جديد"]));
    until("nobody to hold them", || team.leader.session.view().heads.values().all(|h| h.hold.is_none()));
}

/// Needs a network where computers can look for each other, so it is run by hand.
#[test]
#[ignore]
fn a_short_code_finds_the_leader() {
    let dir = tempfile::tempdir().unwrap();
    let path = book(dir.path(), 1, true);
    let code = code();
    let kind = HostKind { key: key(), code: Some(code.clone()), ..HostKind::default() };
    let host = runtime().block_on(Host::start(&path, &kind)).unwrap();
    let at = runtime().block_on(alif_share::find(&code)).unwrap();
    assert_eq!(at.id, runtime().block_on(host.address()).unwrap().id);
    assert!(runtime().block_on(alif_share::find("000000")).is_err());
}

/// Needs the service of the folder "cloud", started there with `npx wrangler dev --port 8799 --var OWNER:geheim`.
#[test]
#[ignore]
fn a_team_meets_at_cloudflare() {
    let dir = tempfile::tempdir().unwrap();
    let place = Place::Cloud { url: format!("ws://127.0.0.1:8799/{}", secret()) };
    let secret = secret();
    let found = || First::Found { name: "القائد".into(), secret: secret.clone(), code: None };
    let way = |owner: Option<&str>| Way::Out { place: place.clone(), owner: owner.map(Into::into) };
    let path = book(dir.path(), 120, true);
    // A stranger cannot fill the account of the leader.
    let stranger = Copy::start(book(tempfile::tempdir().unwrap().path(), 1, true), way(None), found(), "x");
    until("the stranger to be refused", || stranger.is(Standing::Refused(No::NotMember)));
    let leader = Copy::start(path.clone(), way(Some("geheim")), found(), "leader");
    until("the leader to be in", || leader.is(Standing::In));
    until("everything to be handed in", || leader.book().unsent().unwrap().is_empty());
    let invitation = Invitation { place: place.clone(), secret: secret.clone(), title: "x".into() };
    let join = |name: &str| {
        let copy = Copy::join(dir.path(), name, &invitation);
        until("the leader to be asked", || copy.is(Standing::Waiting));
        let find = || leader.session.view().members.into_iter().find(|m| m.name == name);
        until("the leader to see who asks", || find().is_some());
        leader.session.ask(Ask::Accept { member: find().unwrap().id }).unwrap();
        until("the copy to be whole", || copy.session.view().complete);
        copy
    };
    let (sara, omar) = (join("سارة"), join("عمر"));
    assert_eq!(sara.book().pages().unwrap().len(), 120);
    let (one, two) = (leader.page(0), leader.page(1));
    sara.take(one);
    assert_eq!(omar.session.hold(&[one, two], false).unwrap(), [two]);
    // Longer than what fits in one row of the storage.
    let long = "نص طويل ".repeat(300_000);
    sara.write(one, &long).unwrap();
    until("the change to be everywhere", || [&leader, &omar].iter().all(|c| c.texts(one)[0] == long));
    // The leader goes home; the others go on.
    leader.session.stop();
    let id = leader.session.view().you.unwrap();
    until("them to see it", || !sara.session.view().members.iter().any(|m| m.id == id && m.online));
    sara.write(one, "قصير").unwrap();
    until("the second change", || omar.texts(one)[0] == "قصير");
    let leader = Copy::start(path, way(Some("geheim")), First::Known, "leader");
    until("the leader to catch up", || leader.texts(one)[0] == "قصير");
    let Reply::History(past) = leader.session.ask(Ask::History { page: one }).unwrap() else { panic!() };
    assert!(past.len() >= 2, "{past:?}");
    let id = omar.session.view().you.unwrap();
    leader.session.ask(Ask::Remove { member: id }).unwrap();
    until("the end for one", || omar.is(Standing::Refused(No::Removed)));
    sara.session.stop();
    leader.session.ask(Ask::Close).unwrap();
    let sara = Copy::start(sara.path, way(None), First::Known, "سارة");
    until("the end for all", || sara.is(Standing::Refused(No::NotMember)));
    assert_eq!(sara.texts(one)[0], "قصير");
}
