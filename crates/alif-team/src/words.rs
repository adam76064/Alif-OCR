//! What the apps of a team and the keeper of the book say to each other. Everything travels as JSON.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Raised when an older app could no longer follow.
pub const PROTOCOL: u32 = 1;

pub type PageId = i64;
/// Also tells which numbers a person's new lines get, so it is never given to someone else.
pub type MemberId = u32;
/// Milliseconds since 1970.
pub type Time = i64;

/// Everything about one page that the team shares. The keeper does not look into the first two.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Content {
    /// Where the page comes from and how its picture is made. Only the leader changes it.
    pub place: Value,
    /// Its lines, who read them and what was settled.
    pub text: Value,
    /// The reader the page waits for. Any computer of the team can take it.
    #[serde(default)]
    pub wanted: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hold {
    pub by: MemberId,
    pub until: Time,
    /// Taken along for work without a connection.
    #[serde(default)]
    pub away: bool,
    /// Held by a computer that reads it, not by a person.
    #[serde(default)]
    pub reading: bool,
    /// The entry in the history that this hold made. Its later changes go into the same one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<u64>,
}

/// What everybody knows about a page without having its text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Head {
    pub page: PageId,
    pub version: u64,
    /// Who changed it last, and when.
    pub by: MemberId,
    pub at: Time,
    pub hold: Option<Hold>,
    /// Who found it right, in this order.
    pub reviews: Vec<MemberId>,
    pub wanted: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Leader,
    Reviewer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    /// Asked to join. The leader has not answered yet.
    Waiting,
    In,
    /// Left, or was removed. The name stays for the history.
    Out,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub id: MemberId,
    pub name: String,
    pub role: Role,
    pub standing: Standing,
    /// The pages this person may change; all of them when it is empty.
    pub pages: Vec<PageId>,
    #[serde(default)]
    pub online: bool,
}

/// What is true for the whole book.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct About {
    pub title: String,
    /// The language of the book, as the app names it.
    pub tongue: String,
    /// The pages in use, in order.
    pub order: Vec<PageId>,
    /// How many people have to find a page right: one or two.
    pub reviews: u8,
}

/// A question, with a number that comes back in the answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Asked {
    pub n: u64,
    pub ask: Ask,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    /// Starts a new team. Works once, and only where the keeper lets the asker.
    Found {
        protocol: u32,
        name: String,
        key: String,
        secret: String,
        code: Option<String>,
        about: About,
    },
    /// Asks to join, with the long secret of an invitation or the short code. `key` is what the asker proves with
    /// from now on that it is the same person.
    Join {
        protocol: u32,
        name: String,
        key: String,
        secret: String,
    },
    /// The first words of a member on every new connection.
    Hello {
        protocol: u32,
        key: String,
    },
    /// Takes pages, so that nobody else changes them. With `away` for work without a connection.
    Hold {
        pages: Vec<PageId>,
        away: bool,
    },
    Release {
        pages: Vec<PageId>,
    },
    /// Hands in a page as it is now. `base` is the version it was made from, 0 for a new page.
    Save {
        page: PageId,
        base: u64,
        content: Content,
    },
    /// Says that a page is right, or not any more.
    Mark {
        page: PageId,
        done: bool,
    },
    Get {
        pages: Vec<PageId>,
    },
    /// A picture that was put in the place of one on a page, in base64.
    PutPicture {
        id: i64,
        data: String,
    },
    GetPicture {
        id: i64,
    },
    /// Offers to read waiting pages with one of these readers.
    Work {
        count: usize,
        readers: Vec<String>,
    },
    History {
        page: PageId,
    },
    /// How a page was after an entry of the history.
    Version {
        page: PageId,
        entry: u64,
    },
    Leave,
    // Only the leader may ask these.
    SetAbout {
        about: About,
    },
    Accept {
        member: MemberId,
    },
    Remove {
        member: MemberId,
    },
    Assign {
        member: MemberId,
        pages: Vec<PageId>,
    },
    /// Makes the old invitation and code worthless.
    Invite {
        secret: String,
        code: Option<String>,
    },
    Restore {
        page: PageId,
        entry: u64,
    },
    /// Takes back what a person did on every page that nobody else changed after them.
    TakeBack {
        member: MemberId,
    },
    /// Ends the team. The keeper forgets everything, and everybody keeps their own copy.
    Close,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    Fine,
    /// The version a page has now.
    Version(u64),
    /// The pages that were given, of those asked for.
    Given(Vec<PageId>),
    Pages(Vec<(Head, Content)>),
    Picture(String),
    History(Vec<Entry>),
    Content(Content),
    /// How many pages went back, and which stayed because somebody else changed or holds them.
    TakenBack {
        back: usize,
        left: Vec<PageId>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum No {
    /// Somebody else has the page.
    Held,
    /// Somebody changed the page meanwhile.
    Old,
    NotAllowed,
    /// Nobody here knows the asker.
    NotMember,
    /// The invitation or the code is wrong, or not valid any more.
    WrongInvitation,
    /// The leader took the asker out.
    Removed,
    NotThere,
    /// The apps are from versions that do not understand each other.
    OtherVersion,
    Full,
}

/// One change in the history of a page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub entry: u64,
    pub by: MemberId,
    pub at: Time,
    pub what: What,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    /// As it was when the book was shared or the page was added.
    First,
    Read,
    Changed,
    /// Found right.
    Reviewed,
    Reopened,
    Restored,
}

/// What the keeper says.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tell {
    Answer {
        n: u64,
        answer: Result<Reply, No>,
    },
    /// The leader has to accept the asker first.
    Wait {
        title: String,
    },
    /// Everything but the pages themselves, after joining and on every new connection.
    All {
        you: MemberId,
        now: Time,
        about: About,
        members: Vec<Member>,
        heads: Vec<Head>,
    },
    About(About),
    Members(Vec<Member>),
    Heads {
        now: Time,
        heads: Vec<Head>,
    },
    /// Somebody changed a page.
    Page {
        now: Time,
        head: Head,
        content: Content,
    },
    /// The leader took this person out.
    Removed,
}
