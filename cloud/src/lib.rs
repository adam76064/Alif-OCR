//! The rules of a team, for service.js to call. Texts go in and out as places in the memory both can see.

use alif_team::{Asked, MemberId, Out, Room, Store, To};
use serde::Serialize;

// What service.js offers. A negative answer means that it did not work; `find` says so also when nothing is there.
#[link(wasm_import_module = "store")]
extern "C" {
    /// Looks something up and tells how long it is. `take` then writes it to a place.
    fn find(key: *const u8, len: usize) -> i32;
    fn take(to: *mut u8);
    fn put(key: *const u8, len: usize, value: *const u8, value_len: usize) -> i32;
    /// Looks up everything whose key starts like this, and tells how much there is. `next` goes through it like `find`.
    fn list(start: *const u8, len: usize) -> i32;
    fn next() -> i32;
    fn clear() -> i32;
}

struct Disk;

/// The connection it came from is not one of the app's.
const STRANGE: &str = "not a question";
const BROKEN: &str = "the storage failed";

fn taken(len: i32) -> Result<String, String> {
    let mut text = vec![0; len as usize];
    unsafe { take(text.as_mut_ptr()) };
    String::from_utf8(text).map_err(|e| e.to_string())
}

impl Store for Disk {
    fn get(&self, key: &str) -> Result<Option<String>, String> {
        let len = unsafe { find(key.as_ptr(), key.len()) };
        (len >= 0).then(|| taken(len)).transpose()
    }

    fn put(&mut self, key: &str, value: &str) -> Result<(), String> {
        let done = unsafe { put(key.as_ptr(), key.len(), value.as_ptr(), value.len()) };
        (done >= 0).then_some(()).ok_or(BROKEN.into())
    }

    fn list(&self, start: &str) -> Result<Vec<String>, String> {
        let count = unsafe { list(start.as_ptr(), start.len()) };
        (0..count).map(|_| taken(unsafe { next() })).collect()
    }

    fn clear(&mut self) -> Result<(), String> {
        (unsafe { clear() } >= 0).then_some(()).ok_or(BROKEN.into())
    }
}

/// What service.js has to do now.
#[derive(Default, Serialize)]
struct Do {
    send: Vec<(&'static str, Option<MemberId>, String)>,
    /// Everybody who is in the team.
    members: Vec<MemberId>,
    who: Option<MemberId>,
    cut: Option<MemberId>,
    over: bool,
    /// Nothing of what was written may be kept.
    error: Option<String>,
}

fn sent(out: Vec<Out>) -> Result<Vec<(&'static str, Option<MemberId>, String)>, String> {
    let one = |Out { to, tell }| {
        let (to, who) = match to {
            To::Asker => ("asker", None),
            To::Member(who) => ("member", Some(who)),
            To::Others => ("others", None),
            To::Everybody => ("everybody", None),
        };
        Ok((to, who, serde_json::to_string(&tell).map_err(|e| e.to_string())?))
    };
    out.into_iter().map(one).collect()
}

fn answer(done: Result<Do, String>) -> u64 {
    let done = done.unwrap_or_else(|e| Do { error: Some(e), ..Do::default() });
    let text = serde_json::to_string(&done).unwrap_or_default().into_bytes().into_boxed_slice();
    let len = text.len() as u64;
    (Box::into_raw(text) as *mut u8 as u64) << 32 | len
}

/// Room for a text of `len` bytes.
#[no_mangle]
pub extern "C" fn room_for(len: usize) -> *mut u8 {
    Box::into_raw(vec![0u8; len].into_boxed_slice()) as *mut u8
}

/// # Safety
/// `at` and `len` must be what `room_for` or an answer gave, and are used up by this.
#[no_mangle]
pub unsafe extern "C" fn done_with(at: *mut u8, len: usize) {
    drop(own(at, len));
}

unsafe fn own(at: *mut u8, len: usize) -> Box<[u8]> {
    Box::from_raw(std::ptr::slice_from_raw_parts_mut(at, len))
}

fn members_of(room: &Room<Disk>) -> Vec<MemberId> {
    room.members_in().unwrap_or_default()
}

/// Whether a team was started here.
#[no_mangle]
pub extern "C" fn is_founded() -> bool {
    Room::new(Disk).is_founded().unwrap_or(false)
}

/// Answers a question. `online` is a list of members in JSON, and `who` is negative for a stranger.
///
/// # Safety
/// Both texts come from `room_for`, and are used up by this.
#[no_mangle]
pub unsafe extern "C" fn hear(
    who: i32, online: *mut u8, online_len: usize, asked: *mut u8, asked_len: usize, now: f64, owner: bool,
) -> u64 {
    let (online, asked) = (own(online, online_len), own(asked, asked_len));
    let work = || {
        let online: Vec<MemberId> = serde_json::from_slice(&online).map_err(|e| e.to_string())?;
        let asked: Asked = serde_json::from_slice(&asked).map_err(|_| STRANGE.to_owned())?;
        let mut room = Room::new(Disk);
        let done = room.handle(u32::try_from(who).ok(), &online, asked, now as i64, owner)?;
        let members = members_of(&room);
        Ok(Do { send: sent(done.out)?, members, who: done.who, cut: done.cut, over: done.over, error: None })
    };
    answer(work())
}

/// What to tell when somebody came or went.
///
/// # Safety
/// `online` comes from `room_for`, and is used up by this.
#[no_mangle]
pub unsafe extern "C" fn who_is_there(online: *mut u8, len: usize) -> u64 {
    let online = own(online, len);
    let work = || {
        let online: Vec<MemberId> = serde_json::from_slice(&online).map_err(|e| e.to_string())?;
        let room = Room::new(Disk);
        Ok(Do { send: sent(room.who_is_there(&online)?)?, members: members_of(&room), ..Do::default() })
    };
    answer(work())
}
