//! What a team may and may not do, as its members see it.

use alif_team::*;
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Default)]
struct Memory(BTreeMap<String, String>);

impl Store for Memory {
    fn get(&self, key: &str) -> Result<Option<String>, String> {
        Ok(self.0.get(key).cloned())
    }
    fn put(&mut self, key: &str, value: &str) -> Result<(), String> {
        self.0.insert(key.into(), value.into());
        Ok(())
    }
    fn list(&self, start: &str) -> Result<Vec<String>, String> {
        Ok(self.0.iter().filter(|(k, _)| k.starts_with(start)).map(|(_, v)| v.clone()).collect())
    }
    fn clear(&mut self) -> Result<(), String> {
        self.0.clear();
        Ok(())
    }
}

struct Team {
    room: Room<Memory>,
    now: Time,
}

fn text(t: &str) -> Content {
    Content { place: json!("scan 1"), text: json!({ "engine": "x", "lines": [t] }), wanted: None }
}

const LEADER: Option<MemberId> = Some(0);

impl Team {
    /// A leader with three pages, and as many reviewers as asked for.
    fn new(reviewers: u32) -> Self {
        let mut team = Self { room: Room::new(Memory::default()), now: 1_000_000 };
        let about = About { title: "كتاب".into(), tongue: "ar".into(), order: vec![1, 2, 3], reviews: 1 };
        let found = Ask::Found {
            protocol: PROTOCOL,
            name: "Leader".into(),
            key: "k0".into(),
            secret: "long".into(),
            code: Some("123456".into()),
            about,
        };
        let done = team.room.handle(None, &[], Asked { n: 1, ask: found }, team.now, true).unwrap();
        assert_eq!(done.who, LEADER);
        for page in 1..=3 {
            assert_eq!(team.save(0, page, 0, "read"), Ok(Reply::Version(1)));
        }
        for id in 1..=reviewers {
            assert_eq!(team.join(&format!("k{id}"), "long").1, Some(id));
            assert_eq!(team.ask(0, Ask::Accept { member: id }), Ok(Reply::Fine));
        }
        team
    }

    fn full(&mut self, who: Option<MemberId>, ask: Ask) -> Done {
        self.room.handle(who, &[0, 1, 2], Asked { n: 7, ask }, self.now, false).unwrap()
    }

    fn ask(&mut self, who: MemberId, ask: Ask) -> Result<Reply, No> {
        answer(&self.full(Some(who), ask))
    }

    fn join(&mut self, key: &str, secret: &str) -> (Result<Reply, No>, Option<MemberId>) {
        let ask = Ask::Join { protocol: PROTOCOL, name: format!("N {key}"), key: key.into(), secret: secret.into() };
        let done = self.full(None, ask);
        (answer(&done), done.who)
    }

    fn save(&mut self, who: MemberId, page: PageId, base: u64, t: &str) -> Result<Reply, No> {
        self.ask(who, Ask::Save { page, base, content: text(t) })
    }

    fn hold(&mut self, who: MemberId, page: PageId) -> bool {
        self.ask(who, Ask::Hold { pages: vec![page], away: false }) == Ok(Reply::Given(vec![page]))
    }

    fn page(&mut self, page: PageId) -> (Head, Content) {
        match self.ask(0, Ask::Get { pages: vec![page] }) {
            Ok(Reply::Pages(mut p)) => p.remove(0),
            other => panic!("{other:?}"),
        }
    }

    fn history(&mut self, page: PageId) -> Vec<(MemberId, What)> {
        match self.ask(0, Ask::History { page }) {
            Ok(Reply::History(h)) => h.iter().map(|e| (e.by, e.what)).collect(),
            other => panic!("{other:?}"),
        }
    }
}

fn answer(done: &Done) -> Result<Reply, No> {
    match &done.out.last().unwrap().tell {
        Tell::Answer { n: 7, answer } => answer.clone(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn nobody_gets_in_without_the_leader() {
    let mut t = Team::new(0);
    assert_eq!(t.join("a", "wrong").0, Err(No::WrongInvitation));
    let (said, who) = t.join("a", "123456");
    assert_eq!((said, who), (Ok(Reply::Fine), Some(1)));
    // Asking twice makes no second person.
    assert_eq!(t.join("a", "long").1, Some(1));
    for ask in [Ask::Get { pages: vec![1] }, Ask::History { page: 1 }, Ask::Accept { member: 1 }] {
        assert_eq!(t.ask(1, ask), Err(No::NotAllowed));
    }
    assert_eq!(answer(&t.full(None, Ask::Get { pages: vec![1] })), Err(No::NotMember));
    let done = t.full(LEADER, Ask::Accept { member: 1 });
    assert!(
        matches!(&done.out[0], Out { to: To::Member(1), tell: Tell::All { you: 1, heads, .. } } if heads.len() == 3)
    );
    assert!(matches!(t.ask(1, Ask::Get { pages: vec![1] }), Ok(Reply::Pages(p)) if p.len() == 1));
    // A second team cannot be started in the same place.
    let found = Ask::Found {
        protocol: PROTOCOL,
        name: "x".into(),
        key: "x".into(),
        secret: "x".into(),
        code: None,
        about: About::default(),
    };
    let done = t.room.handle(None, &[], Asked { n: 7, ask: found }, 0, true).unwrap();
    assert_eq!(answer(&done), Err(No::NotAllowed));
}

#[test]
fn the_short_code_cannot_be_guessed_for_long() {
    let mut t = Team::new(0);
    for k in 0..30 {
        assert_eq!(t.join("a", &format!("{k:06}")).0, Err(No::WrongInvitation));
    }
    assert_eq!(t.join("a", "123456").0, Err(No::WrongInvitation));
    // The long invitation goes on, and so does a new code.
    assert_eq!(t.join("a", "long").0, Ok(Reply::Fine));
    t.ask(0, Ask::Invite { secret: "new".into(), code: Some("654321".into()) }).unwrap();
    assert_eq!(t.join("b", "long").0, Err(No::WrongInvitation));
    assert_eq!(t.join("b", "654321").0, Ok(Reply::Fine));
}

#[test]
fn a_page_belongs_to_one_person_at_a_time() {
    let mut t = Team::new(2);
    assert!(t.hold(1, 1));
    assert!(!t.hold(2, 1));
    assert!(!t.hold(0, 1));
    assert_eq!(t.save(2, 1, 1, "two"), Err(No::Held));
    assert_eq!(t.save(1, 1, 1, "one"), Ok(Reply::Version(2)));
    // The answer was lost, so the app sends it again.
    assert_eq!(t.save(1, 1, 1, "one"), Ok(Reply::Version(2)));
    // Work goes on, so the page stays with its person.
    t.now += IDLE - 1;
    assert_eq!(t.save(1, 1, 2, "one more"), Ok(Reply::Version(3)));
    t.now += IDLE - 1;
    assert!(!t.hold(2, 1));
    t.now += 2;
    assert!(t.hold(2, 1));
    assert_eq!(t.save(1, 1, 3, "late"), Err(No::Held));
    t.ask(2, Ask::Release { pages: vec![1] }).unwrap();
    // Nobody changed it, so the late work still fits. After that it does not.
    assert_eq!(t.save(1, 1, 3, "late"), Ok(Reply::Version(4)));
    assert_eq!(t.save(2, 1, 3, "later"), Err(No::Old));
}

#[test]
fn a_page_taken_along_stays_for_three_days_unless_the_leader_frees_it() {
    let mut t = Team::new(2);
    t.ask(1, Ask::Hold { pages: vec![1, 2], away: true }).unwrap();
    t.now += AWAY - 1;
    assert!(!t.hold(2, 1));
    assert_eq!(t.ask(2, Ask::Release { pages: vec![1] }), Ok(Reply::Fine));
    assert!(!t.hold(2, 1));
    t.ask(0, Ask::Release { pages: vec![1] }).unwrap();
    assert!(t.hold(2, 1));
    assert!(!t.hold(2, 2));
    t.now += 2;
    assert!(t.hold(2, 2));
}

#[test]
fn reviews_are_counted_by_person_and_a_correction_starts_them_again() {
    let mut t = Team::new(2);
    let mark = |t: &mut Team, who, done| t.ask(who, Ask::Mark { page: 1, done }).unwrap();
    mark(&mut t, 1, true);
    mark(&mut t, 1, true);
    assert_eq!(t.page(1).0.reviews, [1]);
    mark(&mut t, 2, true);
    assert_eq!(t.page(1).0.reviews, [1, 2]);
    t.save(1, 1, 1, "better").unwrap();
    assert_eq!(t.page(1).0.reviews, [1]);
    // One's own correction changes nothing about that.
    t.save(1, 1, 2, "best").unwrap();
    assert_eq!(t.page(1).0.reviews, [1]);
    mark(&mut t, 2, false);
    assert!(t.page(1).0.reviews.is_empty());
}

#[test]
fn reviewers_change_only_the_text_of_their_pages() {
    let mut t = Team::new(2);
    t.ask(0, Ask::Assign { member: 1, pages: vec![2] }).unwrap();
    assert!(!t.hold(1, 1));
    assert_eq!(t.save(1, 1, 1, "x"), Err(No::NotAllowed));
    assert_eq!(t.ask(1, Ask::Mark { page: 1, done: true }), Err(No::NotAllowed));
    assert!(t.hold(1, 2));
    let content = Content { place: json!("moved"), ..text("mine") };
    t.ask(1, Ask::Save { page: 2, base: 1, content: content.clone() }).unwrap();
    assert_eq!(t.page(2).1, text("mine"));
    assert_eq!(t.ask(1, Ask::Save { page: 9, base: 0, content }), Err(No::NotThere));
    let about = About::default();
    for ask in [
        Ask::SetAbout { about },
        Ask::Accept { member: 1 },
        Ask::Remove { member: 2 },
        Ask::Assign { member: 1, pages: vec![] },
        Ask::Invite { secret: "x".into(), code: None },
        Ask::Restore { page: 1, entry: 1 },
        Ask::TakeBack { member: 2 },
    ] {
        assert_eq!(t.ask(1, ask), Err(No::NotAllowed));
    }
}

#[test]
fn someone_taken_out_loses_the_pages_and_the_say() {
    let mut t = Team::new(2);
    assert!(t.hold(1, 1));
    let done = t.full(LEADER, Ask::Remove { member: 1 });
    assert_eq!(done.cut, Some(1));
    assert!(done.out.contains(&Out { to: To::Member(1), tell: Tell::Removed }));
    assert!(t.hold(2, 1));
    assert_eq!(t.save(1, 2, 1, "x"), Err(No::Removed));
    let hello = t.full(None, Ask::Hello { protocol: PROTOCOL, key: "k1".into() });
    assert_eq!((answer(&hello), hello.who), (Err(No::Removed), None));
    // With an invitation they may ask again, and get the same number.
    assert_eq!(t.join("k1", "long"), (Ok(Reply::Fine), Some(1)));
    assert_eq!(t.save(1, 2, 1, "x"), Err(No::NotAllowed));
    assert_eq!(t.ask(0, Ask::Remove { member: 0 }), Err(No::NotAllowed));
}

#[test]
fn the_history_tells_who_did_what_and_the_leader_can_go_back() {
    let mut t = Team::new(2);
    assert!(t.hold(1, 1));
    t.save(1, 1, 1, "a").unwrap();
    t.save(1, 1, 2, "ab").unwrap();
    t.ask(1, Ask::Mark { page: 1, done: true }).unwrap();
    t.save(1, 1, 3, "abc").unwrap();
    t.ask(1, Ask::Release { pages: vec![1] }).unwrap();
    use What::*;
    // What was typed in one go is one entry.
    assert_eq!(t.history(1), [(0, First), (1, Changed), (1, Reviewed), (1, Changed)]);
    let Ok(Reply::History(all)) = t.ask(2, Ask::History { page: 1 }) else { panic!() };
    assert_eq!(t.ask(2, Ask::Version { page: 1, entry: all[1].entry }), Ok(Reply::Content(text("ab"))));
    // Where a page was only found right, it says what it said before.
    assert_eq!(t.ask(2, Ask::Version { page: 1, entry: all[2].entry }), Ok(Reply::Content(text("ab"))));
    let done = t.full(LEADER, Ask::Restore { page: 1, entry: all[1].entry });
    // The leader's own app hears of it too.
    assert!(done.out.iter().any(|o| o.to == To::Asker && matches!(o.tell, Tell::Page { .. })));
    let (head, content) = t.page(1);
    assert_eq!((head.version, head.reviews, content), (5, vec![], text("ab")));
}

#[test]
fn all_that_one_person_did_is_taken_back() {
    let mut t = Team::new(2);
    t.save(1, 1, 1, "bad").unwrap();
    t.save(1, 2, 1, "bad").unwrap();
    t.save(2, 2, 2, "good").unwrap();
    t.save(2, 3, 1, "good").unwrap();
    assert_eq!(t.ask(0, Ask::TakeBack { member: 1 }), Ok(Reply::TakenBack { back: 1, left: vec![2] }));
    assert_eq!((t.page(1).1, t.page(2).1, t.page(3).1), (text("read"), text("good"), text("good")));
    assert_eq!(t.ask(0, Ask::TakeBack { member: 1 }), Ok(Reply::TakenBack { back: 0, left: vec![2] }));
}

#[test]
fn waiting_pages_are_handed_out_once() {
    let mut t = Team::new(2);
    t.ask(0, Ask::Assign { member: 1, pages: vec![3] }).unwrap();
    for (page, reader) in [(1, "offline"), (2, "lens"), (3, "offline")] {
        let content = Content { wanted: Some(reader.into()), ..text("read") };
        t.ask(0, Ask::Save { page, base: 1, content }).unwrap();
    }
    let work = |readers: &[&str]| Ask::Work { count: 5, readers: readers.iter().map(|r| r.to_string()).collect() };
    assert_eq!(t.ask(1, work(&["offline"])), Ok(Reply::Given(vec![1, 3])));
    assert_eq!(t.ask(2, work(&["offline", "lens"])), Ok(Reply::Given(vec![2])));
    assert_eq!(t.ask(0, work(&["offline"])), Ok(Reply::Given(vec![])));
    // Reading a page is allowed even where correcting it is not.
    assert_eq!(t.save(1, 1, 2, "new"), Ok(Reply::Version(3)));
    assert_eq!(t.page(1).0.wanted, None);
    t.ask(1, Ask::Release { pages: vec![1, 3] }).unwrap();
    assert_eq!(t.save(1, 1, 3, "typed"), Err(No::NotAllowed));
    assert_eq!(t.ask(0, work(&["offline"])), Ok(Reply::Given(vec![3])));
}

#[test]
fn apps_that_do_not_understand_each_other_are_told_so() {
    let mut t = Team::new(1);
    let hello = |protocol| Ask::Hello { protocol, key: "k1".into() };
    assert_eq!(answer(&t.full(None, hello(PROTOCOL + 1))), Err(No::OtherVersion));
    assert_eq!(answer(&t.full(None, hello(PROTOCOL))), Ok(Reply::Fine));
}

/// Three apps ask for anything at all, in any order. Whatever happens, no change is lost: every version anybody was
/// told is saved follows on the one it was made from.
#[test]
fn no_work_is_written_over_however_things_fall() {
    let mut seed = 7u64;
    let mut dice = |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    let mut t = Team::new(2);
    let mut seen = [[1u64; 4]; 3];
    let mut versions: BTreeMap<PageId, u64> = (1..=3).map(|p| (p, 1)).collect();
    for k in 0..20_000 {
        let (who, page) = (dice(3) as u32, 1 + dice(3) as i64);
        let known = &mut seen[who as usize][page as usize];
        t.now += dice(IDLE as u64 / 4) as i64;
        match dice(5) {
            0 => drop(t.hold(who, page)),
            1 => drop(t.ask(who, Ask::Release { pages: vec![page] }).unwrap()),
            2 => *known = t.page(page).0.version,
            3 => drop(t.ask(who, Ask::Mark { page, done: dice(2) == 0 })),
            _ => {
                let holder = t.room.store.get("state").unwrap().unwrap();
                let base = *known;
                if let Ok(Reply::Version(v)) = t.save(who, page, base, &format!("{who} {k}")) {
                    assert_eq!((v, base), (versions[&page] + 1, versions[&page]));
                    let state: serde_json::Value = serde_json::from_str(&holder).unwrap();
                    let hold = &state["heads"][page.to_string()]["hold"];
                    let other = hold["by"].as_u64().is_some_and(|b| b != u64::from(who));
                    assert!(!other || hold["until"].as_i64().unwrap() <= t.now);
                    versions.insert(page, v);
                    seen[who as usize][page as usize] = v;
                }
            }
        }
    }
    assert!(versions.values().all(|v| *v > 300), "{versions:?}");
}

#[test]
fn only_the_leader_ends_the_team() {
    let mut t = Team::new(2);
    assert_eq!(t.ask(1, Ask::Close), Err(No::NotAllowed));
    let asked = Asked { n: 1, ask: Ask::Close };
    let done = t.room.handle(LEADER, &[0, 1], asked, t.now, false).unwrap();
    assert!(done.over && t.room.store.0.is_empty());
    let told: Vec<To> = done.out.iter().filter(|o| o.tell == Tell::Removed).map(|o| o.to).collect();
    assert_eq!(told, [To::Member(1), To::Member(2)]);
}
