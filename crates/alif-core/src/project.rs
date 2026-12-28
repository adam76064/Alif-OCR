//! A book is one SQLite file. Every edit is saved at once, the original OCR text is kept, and
//! undo survives closing the app.

use crate::headers::titles_among_headers;
use crate::verse::verse_starts;
use crate::{Align, BBox, Better, Description, Line, Page, Role, Shape};
use anyhow::{bail, ensure, Context, Result};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

mod arrange;
mod team;
mod text;

pub use team::{lines_in, now, Blank, Late, NotHeld, Shared, Source};

/// 2 added `line.doubts`, 3 added `page.wanted`, 4 added `line.align`, `line.bold` and undo for them,
/// 5 added `line.cell`, `edit.old_page` and lines out of use, whose position is -1,
/// 6 added `page.printed`, 7 added `line.guesses`, 8 added `line.vowelled`, 9 added `line.better` and `picture`,
/// 10 lets a page wait for ScreenAI, 11 added `line.words`, `line.touched`, `page.done`, `page.settled` and
/// `page.thumb`, and put `step`, which can also be done again, in the place of `edit`, 12 added `scan`, `page.scan`,
/// `page.shape`, `page.stale`, `page.sideways` and pages out of use, whose position is below 0, 13 added `page.source`
/// and what a team needs, 14 added `line.description`.
const FORMAT: i64 = 14;

/// Copies of older books go into this folder beside them before they are brought up to date.
const BACKUP: &str = "Backup";

const SCHEMA: &str = "
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE page (
    id INTEGER PRIMARY KEY,
    position INTEGER NOT NULL UNIQUE,
    width INTEGER NOT NULL,
    height INTEGER NOT NULL,
    image BLOB NOT NULL,
    engine TEXT,
    error TEXT,
    wanted TEXT,
    printed TEXT,
    done INTEGER NOT NULL DEFAULT 0,
    settled TEXT NOT NULL DEFAULT '[]',
    thumb BLOB,
    scan INTEGER,
    shape TEXT NOT NULL DEFAULT '{}',
    stale INTEGER NOT NULL DEFAULT 0,
    sideways INTEGER NOT NULL DEFAULT 0,
    source TEXT
);
CREATE TABLE line (
    id INTEGER PRIMARY KEY,
    page_id INTEGER NOT NULL REFERENCES page(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    x0 REAL NOT NULL, y0 REAL NOT NULL, x1 REAL NOT NULL, y1 REAL NOT NULL,
    ocr_text TEXT NOT NULL,
    text TEXT NOT NULL,
    confidence REAL NOT NULL,
    doubts TEXT NOT NULL DEFAULT '[]',
    role TEXT NOT NULL,
    starts_paragraph INTEGER NOT NULL,
    reviewed INTEGER NOT NULL DEFAULT 0,
    align TEXT,
    bold INTEGER NOT NULL DEFAULT 0,
    cell TEXT,
    guesses TEXT NOT NULL DEFAULT '[]',
    vowelled INTEGER NOT NULL DEFAULT 0,
    better INTEGER,
    words TEXT NOT NULL DEFAULT '[]',
    touched INTEGER NOT NULL DEFAULT 0,
    description TEXT
);
CREATE INDEX line_page ON line(page_id, position);
CREATE TABLE picture (
    id INTEGER PRIMARY KEY,
    width INTEGER NOT NULL,
    height INTEGER NOT NULL,
    image BLOB NOT NULL
);
";

/// The scans of pages whose picture is not the scan as it is. `page.stale` tells that the picture has to be made
/// from it again.
const SCANS: &str = "
CREATE TABLE scan (
    id INTEGER PRIMARY KEY,
    width INTEGER NOT NULL,
    height INTEGER NOT NULL,
    image BLOB NOT NULL
);
";

/// What a person did, so that it can be taken back and done again. `lines` and `pages` hold an entry
/// `[id, before, after]` for each that changed. A line that was not there before has no `before`.
const STEPS: &str = "
CREATE TABLE step (
    id INTEGER PRIMARY KEY,
    page_id INTEGER NOT NULL,
    lines TEXT NOT NULL,
    pages TEXT NOT NULL,
    undone INTEGER NOT NULL DEFAULT 0
);
";

/// What the list of pages is made of, so that it is read without passing through the pictures and every line.
const INDEXES: &str = "
CREATE INDEX page_list ON page(position, id, width, height, engine, error, wanted, done, settled, scan, shape, stale, sideways);
CREATE INDEX line_doubts ON line(page_id, position, doubts) WHERE reviewed = 0 AND doubts <> '[]';
";

/// Everything about a line that can change, and how it is put back.
const LINE_STATE: &str = "json_array(position, role, starts_paragraph, align, bold, text, reviewed, doubts,
    confidence, vowelled, better, cell, x0, y0, x1, y1, description)";
const PUT_LINE: &str = "UPDATE line SET position = ?2 ->> 0, role = ?2 ->> 1, starts_paragraph = ?2 ->> 2,
    align = ?2 ->> 3, bold = ?2 ->> 4, text = ?2 ->> 5, reviewed = ?2 ->> 6, doubts = ?2 ->> 7,
    confidence = ?2 ->> 8, vowelled = ?2 ->> 9, better = ?2 ->> 10, cell = ?2 ->> 11,
    x0 = ?2 ->> 12, y0 = ?2 ->> 13, x1 = ?2 ->> 14, y1 = ?2 ->> 15,
    description = ?2 ->> 16 WHERE id = ?1";
/// The same for a page. [`arrange::put_page`] puts it back.
const PAGE_STATE: &str = "json_array(done, settled, position, shape, engine, error)";

/// `line.touched`: a person or a correction changed the line, or a person said what kind of text it is.
const TOUCHED: i64 = 1;
const KIND_CHOSEN: i64 = 2;

pub struct Project {
    db: Connection,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PageInfo {
    pub id: i64,
    pub position: u32,
    pub width: u32,
    pub height: u32,
    /// The engine that read this page, or `None` when none has yet.
    pub engine: Option<String>,
    /// The reader this page is waiting for. A page can be read again, so it may have text already.
    pub wanted: Option<Reader>,
    pub error: Option<String>,
    /// Unsure words in lines nobody has reviewed yet. None once the page was found right.
    pub doubts: u32,
    /// The person found the whole page right.
    pub done: bool,
    /// What was found on the page and settled by the person. The window names these as it likes.
    pub settled: Vec<String>,
    /// The scan the picture is made from, which facing pages share. `None` when the picture is the scan.
    pub scan: Option<i64>,
    pub shape: Shape,
    /// The picture has to be made again.
    pub stale: bool,
    /// The page seems to lie on its side.
    pub sideways: bool,
    /// In a shared book: the page waits for any computer of the team to read it.
    pub waiting: bool,
    /// In a shared book: the picture is missing until the person gives the file.
    pub blank: bool,
}

/// Where something was taken back or done again.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Changed {
    pub page: i64,
    pub line: Option<i64>,
    /// Every page that changed.
    pub pages: Vec<i64>,
}

/// What a list of books tells about one.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Summary {
    pub title: String,
    pub pages: u32,
    /// Pages still waiting to be read.
    pub waiting: u32,
    /// Pages that could not be read.
    pub failed: u32,
    /// Unsure words in lines nobody has reviewed yet.
    pub doubts: u32,
}

/// How a page is to be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reader {
    /// The built-in models, on this computer.
    Offline,
    /// ScreenAI from the person's own copy of Chrome, on this computer.
    ScreenAi,
    /// Google Lens. The page picture is sent to Google.
    Lens,
    /// An AI service, with the person's own key. The page picture is sent to it.
    Ai,
}

/// A page on its way into a book.
pub struct NewPage {
    /// An encoded PNG or JPEG.
    pub image: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// Why the page could not be opened. It is kept empty, so the page numbers stay right.
    pub error: Option<String>,
    /// The words inside a digital PDF.
    pub printed: Vec<PrintedWord>,
    /// How the picture was made from its scan.
    pub shape: Shape,
    /// The page seems to lie on its side.
    pub sideways: bool,
}

/// A word written inside a digital PDF, and its place on the page picture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrintedWord {
    pub text: String,
    pub bbox: BBox,
}

/// A change to how lines look or what they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    Role(Role),
    Align(Option<Align>),
    Bold(bool),
    /// Whether the line starts a paragraph or goes on with the one before it.
    Starts(bool),
    /// Whether a person found the lines right as they are.
    Reviewed(bool),
}

impl Reader {
    fn as_str(self) -> &'static str {
        match self {
            Reader::Offline => "offline",
            Reader::ScreenAi => "screen_ai",
            Reader::Lens => "lens",
            Reader::Ai => "ai",
        }
    }

    /// A reader this version does not know falls back to the one that sends nothing anywhere.
    fn parse(s: &str) -> Reader {
        match s {
            "screen_ai" => Reader::ScreenAi,
            "lens" => Reader::Lens,
            "ai" => Reader::Ai,
            _ => Reader::Offline,
        }
    }
}

impl Project {
    pub fn create(path: &Path, title: &str) -> Result<Self> {
        if path.exists() {
            bail!("{} already exists", path.display());
        }
        let mut db = Connection::open(path).with_context(|| format!("cannot create {}", path.display()))?;
        prepare(&mut db)?;
        let tx = db.transaction()?;
        tx.execute_batch(SCHEMA)?;
        tx.execute_batch(SCANS)?;
        tx.execute_batch(STEPS)?;
        tx.execute_batch(INDEXES)?;
        tx.execute_batch(team::TEAM)?;
        tx.pragma_update(None, "user_version", FORMAT)?;
        tx.execute("INSERT INTO meta VALUES ('title', ?1)", [title])?;
        tx.commit()?;
        Ok(Self { db })
    }

    pub fn open(path: &Path) -> Result<Self> {
        if !path.is_file() {
            bail!("{} does not exist", path.display());
        }
        let mut db = Connection::open(path)?;
        let format: i64 = db
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .with_context(|| format!("{} is not an Alif-OCR project", path.display()))?;
        match format {
            0 => bail!("{} is not an Alif-OCR project", path.display()),
            f if f > FORMAT => bail!("this project was made by a newer version of Alif-OCR"),
            _ => {}
        }
        prepare(&mut db)?;
        if format < FORMAT {
            back_up(path)?;
            upgrade(&mut db)?;
        }
        Ok(Self { db })
    }

    /// Looks into a book without changing it, not even to bring one from an earlier version up to date.
    pub fn look(path: &Path) -> Result<Self> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        let format: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
        match format {
            0 => bail!("{} is not an Alif-OCR project", path.display()),
            f if f > FORMAT => bail!("this project was made by a newer version of Alif-OCR"),
            _ => Ok(Self { db }),
        }
    }

    pub fn summary(&self) -> Result<Summary> {
        let format: i64 = self.db.pragma_query_value(None, "user_version", |r| r.get(0))?;
        let waits = if format < 3 { "engine IS NULL AND error IS NULL" } else { "wanted IS NOT NULL" };
        let doubts = if format < 2 { "0" } else { "json_array_length(doubts)" };
        let there = if format < 12 { "" } else { "WHERE position >= 0" };
        let open = if format < 11 {
            ""
        } else {
            "AND doubts <> '[]' AND page_id NOT IN (SELECT id FROM page WHERE done OR position < 0)"
        };
        let query = format!(
            "SELECT (SELECT value FROM meta WHERE key = 'title'),
                    COUNT(*), COALESCE(SUM({waits}), 0), COALESCE(SUM(error IS NOT NULL), 0),
                    (SELECT COALESCE(SUM({doubts}), 0) FROM line WHERE reviewed = 0 AND position >= 0 {open})
             FROM page {there}"
        );
        Ok(self.db.query_row(&query, [], |r| {
            Ok(Summary { title: r.get(0)?, pages: r.get(1)?, waiting: r.get(2)?, failed: r.get(3)?, doubts: r.get(4)? })
        })?)
    }

    /// The readers that pages still wait for. Like `summary`, this also understands books from earlier versions.
    pub fn waits(&self) -> Result<Vec<Reader>> {
        let format: i64 = self.db.pragma_query_value(None, "user_version", |r| r.get(0))?;
        let query = if format < 3 {
            "SELECT 'offline' WHERE EXISTS (SELECT 1 FROM page WHERE engine IS NULL AND error IS NULL)"
        } else {
            "SELECT DISTINCT wanted FROM page WHERE wanted IS NOT NULL AND position >= 0"
        };
        let mut q = self.db.prepare(query)?;
        let readers = q.query_map([], |r| Ok(Reader::parse(&r.get::<_, String>(0)?)))?;
        Ok(readers.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_title(&mut self, title: &str) -> Result<()> {
        ensure!(!team::is_guest(&self.db)?, "only the leader can rename a shared book");
        self.db.execute("UPDATE meta SET value = ?1 WHERE key = 'title'", [title])?;
        Ok(())
    }

    pub fn title(&self) -> Result<String> {
        Ok(self.db.query_row("SELECT value FROM meta WHERE key = 'title'", [], |r| r.get(0))?)
    }

    /// Adds a page at the end, waiting for `reader`. `image` is an encoded PNG or JPEG.
    pub fn add_page(&mut self, image: &[u8], width: u32, height: u32, reader: Reader) -> Result<i64> {
        self.db.execute(
            "INSERT INTO page (position, width, height, image, wanted)
             VALUES ((SELECT MAX(COALESCE(MAX(position), -1), -1) + 1 FROM page), ?1, ?2, ?3, ?4)",
            params![width, height, image, reader.as_str()],
        )?;
        let id = self.db.last_insert_rowid();
        team::wait_in_team(&self.db, id, reader)?;
        Ok(id)
    }

    /// Adds the pages made from one scan at the end and remembers `value` under `key`, all or nothing. Without a
    /// `scan` the picture of the page is the scan.
    #[allow(clippy::too_many_arguments)]
    pub fn add_pages(
        &mut self,
        pages: &[NewPage],
        scan: Option<&NewPage>,
        source: Option<&Source>,
        reader: Reader,
        key: &str,
        value: &str,
    ) -> Result<()> {
        let tx = self.db.transaction()?;
        ensure!(!team::is_guest(&tx)?, "only the leader can change the pages of a shared book");
        let scan = scan.map(|s| arrange::keep_scan(&tx, s)).transpose()?;
        for p in pages {
            tx.execute(
                "INSERT INTO page (position, width, height, image, wanted, error, printed, scan, shape, sideways, source)
                 VALUES ((SELECT MAX(COALESCE(MAX(position), -1), -1) + 1 FROM page), ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    p.width,
                    p.height,
                    p.image,
                    p.error.is_none().then(|| reader.as_str()),
                    p.error,
                    (!p.printed.is_empty()).then(|| serde_json::to_string(&p.printed)).transpose()?,
                    scan,
                    p.shape.text(),
                    p.sideways,
                    source.map(serde_json::to_string).transpose()?
                ],
            )?;
            if p.error.is_none() {
                team::wait_in_team(&tx, tx.last_insert_rowid(), reader)?;
            }
        }
        tx.execute("INSERT OR REPLACE INTO meta VALUES (?1, ?2)", [key, value])?;
        tx.commit()?;
        Ok(())
    }

    /// Something the app wants to remember with the book.
    pub fn note(&self, key: &str) -> Result<Option<String>> {
        Ok(self.db.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0)).optional()?)
    }

    pub fn set_note(&mut self, key: &str, value: Option<&str>) -> Result<()> {
        match value {
            Some(value) => self.db.execute("INSERT OR REPLACE INTO meta VALUES (?1, ?2)", [key, value])?,
            None => self.db.execute("DELETE FROM meta WHERE key = ?1", [key])?,
        };
        Ok(())
    }

    /// Once every page is read, takes titles that were mistaken for a running header into the
    /// text. Lines whose kind a person chose are left alone.
    pub fn settle_headers(&mut self) -> Result<()> {
        // In a team, the leader's app does it for all once no computer has a page to read any more.
        if self.team()?.is_some_and(|me| me != 0 || self.waiting_in_team().is_ok_and(|n| n > 0)) {
            return Ok(());
        }
        let pages = self.pages()?.iter().map(|p| self.page(p.id)).collect::<Result<Vec<_>>>()?;
        let tx = self.db.transaction()?;
        for (id, role) in titles_among_headers(&pages) {
            tx.execute(
                "UPDATE line SET role = ?2, starts_paragraph = 1 WHERE id = ?1
                 AND touched < ?3 AND page_id NOT IN
                     (SELECT page_id FROM team_page WHERE COALESCE(head ->> '$.hold.by', 0) <> 0)",
                params![id, role.as_str(), KIND_CHOSEN],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Asks for a page to be read, again if it was read before. Its text stays until then.
    pub fn want(&mut self, page_id: i64, reader: Reader) -> Result<()> {
        team::check_held(&self.db, &[page_id])?;
        self.db.execute("UPDATE page SET wanted = ?2 WHERE id = ?1", params![page_id, reader.as_str()])?;
        Ok(())
    }

    /// Gives up on every service for the waiting pages: unread ones are read offline, others stay as they are.
    pub fn want_offline_only(&mut self) -> Result<()> {
        self.db.execute(
            "UPDATE page SET wanted = CASE WHEN engine IS NULL THEN 'offline' END WHERE wanted IS NOT NULL",
            [],
        )?;
        Ok(())
    }

    pub fn pages(&self) -> Result<Vec<PageInfo>> {
        let mut q = self.db.prepare(
            "SELECT id, position, width, height, engine, error, wanted,
                    (SELECT COALESCE(SUM(json_array_length(doubts)), 0) FROM line
                     WHERE line.page_id = page.id AND reviewed = 0 AND doubts <> '[]' AND position >= 0 AND NOT page.done), done, settled,
                    scan, shape, stale, sideways, waiting IS NOT NULL, COALESCE(blank, 0)
             FROM page LEFT JOIN team_page ON page_id = page.id WHERE position >= 0 ORDER BY position",
        )?;
        let rows = q.query_map([], |r| {
            Ok(PageInfo {
                id: r.get(0)?,
                position: r.get(1)?,
                width: r.get(2)?,
                height: r.get(3)?,
                engine: r.get(4)?,
                error: r.get(5)?,
                wanted: r.get::<_, Option<String>>(6)?.map(|w| Reader::parse(&w)),
                doubts: r.get(7)?,
                done: r.get(8)?,
                settled: serde_json::from_str(&r.get::<_, String>(9)?).unwrap_or_default(),
                scan: r.get(10)?,
                shape: Shape::parse(&r.get::<_, String>(11)?),
                stale: r.get(12)?,
                sideways: r.get(13)?,
                waiting: r.get(14)?,
                blank: r.get(15)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Who read a page. Nobody did as long as it is empty.
    pub fn engine(&self, page_id: i64) -> Result<Option<String>> {
        // The list of pages does not lead past the picture, as the page itself does.
        let query = "SELECT engine FROM page INDEXED BY page_list WHERE id = ?1";
        Ok(self.db.query_row(query, [page_id], |r| r.get(0))?)
    }

    pub fn image(&self, page_id: i64) -> Result<Vec<u8>> {
        Ok(self.db.query_row("SELECT image FROM page WHERE id = ?1", [page_id], |r| r.get(0))?)
    }

    /// A small picture of a page, if one was kept.
    pub fn thumb(&self, page_id: i64) -> Result<Option<Vec<u8>>> {
        Ok(self.db.query_row("SELECT thumb FROM page WHERE id = ?1", [page_id], |r| r.get(0))?)
    }

    pub fn set_thumb(&mut self, page_id: i64, image: &[u8]) -> Result<()> {
        self.db.execute("UPDATE page SET thumb = ?2 WHERE id = ?1", params![page_id, image])?;
        Ok(())
    }

    /// The words inside a page of a digital PDF. Empty for a scan, and where the page was moved or turned since.
    pub fn printed_words(&self, page_id: i64) -> Result<Vec<PrintedWord>> {
        let (words, shape): (Option<String>, String) =
            self.db.query_row("SELECT printed, shape FROM page WHERE id = ?1", [page_id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
        if !Shape::parse(&shape).same_place(&Shape::default()) {
            return Ok(Vec::new());
        }
        Ok(words.map(|w| serde_json::from_str(&w)).transpose()?.unwrap_or_default())
    }

    /// Stores what an engine read, replacing the page's earlier lines in one step.
    pub fn set_page_result(&mut self, page_id: i64, engine: &str, lines: &[Line]) -> Result<()> {
        // What the person did to an earlier reading stays in the book, so that undo can bring it back.
        let touched: bool = self.db.query_row(
            "SELECT engine IS NOT NULL AND (done OR settled <> '[]'
                 OR EXISTS (SELECT 1 FROM line WHERE page_id = ?1 AND touched)) FROM page WHERE id = ?1",
            [page_id],
            |r| r.get(0),
        )?;
        let store = |db: &Connection| {
            if touched {
                db.execute("UPDATE line SET position = -1 WHERE page_id = ?1", [page_id])?;
            } else {
                db.execute("DELETE FROM line WHERE page_id = ?1 AND position >= 0", [page_id])?;
            }
            for (k, l) in lines.iter().enumerate() {
                insert_line(db, page_id, k, l)?;
            }
            let changed = db.execute(
                "UPDATE page SET engine = ?2, error = NULL, wanted = NULL, done = 0, settled = '[]' WHERE id = ?1",
                params![page_id, engine],
            )?;
            if changed == 0 {
                bail!("page {page_id} is not in this project");
            }
            db.execute("UPDATE team_page SET waiting = NULL WHERE page_id = ?1", [page_id])?;
            Ok(())
        };
        if touched {
            // It may have taken so long that the page is somebody else's by now. Handing it in tells.
            return self.step_unchecked(Scope::Page(page_id), store);
        }
        let tx = self.db.transaction()?;
        store(&tx)?;
        Ok(tx.commit()?)
    }

    pub fn set_page_error(&mut self, page_id: i64, error: &str) -> Result<()> {
        self.db.execute("UPDATE page SET error = ?2, wanted = NULL WHERE id = ?1", params![page_id, error])?;
        self.db.execute("UPDATE team_page SET waiting = NULL WHERE page_id = ?1", [page_id])?;
        Ok(())
    }

    pub fn page(&self, page_id: i64) -> Result<Page> {
        let (index, width, height) =
            self.db.query_row("SELECT position, width, height FROM page WHERE id = ?1", [page_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?;
        let lines = lines_on(&self.db, page_id)?;
        Ok(Page { index, width, height, lines })
    }

    /// The page a line belongs to.
    pub fn page_of(&self, line_id: i64) -> Result<i64> {
        Ok(self.db.query_row("SELECT page_id FROM line WHERE id = ?1", [line_id], |r| r.get(0))?)
    }

    /// Changes a line's text and marks it reviewed. The engine's text stays as it was.
    pub fn edit_line(&mut self, line_id: i64, text: &str) -> Result<()> {
        self.step(Scope::Lines(&[line_id]), |db| {
            db.execute("UPDATE line SET text = ?2, reviewed = 1 WHERE id = ?1", params![line_id, text])?;
            Ok(())
        })
    }

    /// Settles one doubtful word of a line, counted in `ocr_text`, with the new text of the line. The line
    /// counts as reviewed once none are left.
    pub fn settle_word(&mut self, line_id: i64, word: u32, text: &str) -> Result<()> {
        let page = self.page(self.page_of(line_id)?)?;
        let mut line = page.lines.into_iter().find(|l| l.id == line_id).context("the line is not on the page")?;
        line.text = text.to_owned();
        line.settle(&[word]);
        self.correct_lines(&[&line])
    }

    /// Saves lines whose text was corrected by the app, in one step that undo takes back whole.
    pub fn correct_lines(&mut self, lines: &[&Line]) -> Result<()> {
        let ids: Vec<i64> = lines.iter().map(|l| l.id).collect();
        self.step(Scope::Lines(&ids), |db| {
            for l in lines {
                db.execute(
                    "UPDATE line SET text = ?2, doubts = ?3, confidence = ?4, reviewed = ?5, vowelled = ?6 WHERE id = ?1",
                    params![l.id, l.text, serde_json::to_string(&l.doubts)?, l.confidence, l.reviewed, l.vowelled],
                )?;
            }
            Ok(())
        })
    }

    /// Puts the lines of a page in another arrangement, in one step that undo takes back whole. Lines without
    /// an id are new, and lines that are missing are taken off the page.
    pub fn arrange_lines(&mut self, page_id: i64, lines: &[Line]) -> Result<()> {
        self.step(Scope::Page(page_id), |db| {
            db.execute("UPDATE line SET position = -1 WHERE page_id = ?1", [page_id])?;
            for (k, l) in lines.iter().enumerate() {
                if l.id == 0 {
                    insert_line(db, page_id, k, l)?;
                    continue;
                }
                let cell = l.cell.map(|c| serde_json::to_string(&c)).transpose()?;
                let (b, role) = (&l.bbox, l.role.as_str());
                db.execute(
                    "UPDATE line SET position = ?3, role = ?4, starts_paragraph = ?5, cell = ?6,
                                     x0 = ?7, y0 = ?8, x1 = ?9, y1 = ?10, text = ?11, reviewed = ?12
                     WHERE id = ?1 AND page_id = ?2",
                    params![
                        l.id,
                        page_id,
                        k as i64,
                        role,
                        l.starts_paragraph,
                        cell,
                        b.x0,
                        b.y0,
                        b.x1,
                        b.y1,
                        l.text,
                        l.reviewed
                    ],
                )?;
            }
            Ok(())
        })
    }

    /// Changes how lines look, in one step that undo takes back whole.
    pub fn format_lines(&mut self, ids: &[i64], format: Format) -> Result<()> {
        self.step(Scope::Lines(ids), |db| {
            for id in ids {
                match format {
                    Format::Role(role) => db.execute(
                        "UPDATE line SET role = ?2, touched = ?3 WHERE id = ?1",
                        params![id, role.as_str(), KIND_CHOSEN],
                    )?,
                    Format::Align(align) => {
                        db.execute("UPDATE line SET align = ?2 WHERE id = ?1", params![id, align.map(Align::as_str)])?
                    }
                    Format::Bold(bold) => db.execute("UPDATE line SET bold = ?2 WHERE id = ?1", params![id, bold])?,
                    Format::Starts(starts) => {
                        db.execute("UPDATE line SET starts_paragraph = ?2 WHERE id = ?1", params![id, starts])?
                    }
                    Format::Reviewed(reviewed) => {
                        db.execute("UPDATE line SET reviewed = ?2 WHERE id = ?1", params![id, reviewed])?
                    }
                };
            }
            if format == Format::Role(Role::Verse) {
                let lines = ids
                    .iter()
                    .map(|id| {
                        db.query_row("SELECT x0, y0, x1, y1 FROM line WHERE id = ?1", [id], |r| {
                            Ok(Line::new(BBox::new(r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?), ""))
                        })
                    })
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                for (id, starts) in ids.iter().zip(verse_starts(&lines)) {
                    db.execute("UPDATE line SET starts_paragraph = ?2 WHERE id = ?1", params![id, starts])?;
                }
            }
            Ok(())
        })
    }

    /// Puts another picture, a JPEG, in the place of one on a page, or with `None` the page's own again.
    pub fn set_picture(&mut self, line_id: i64, new: Option<&NewPage>) -> Result<()> {
        self.step(Scope::Lines(&[line_id]), |db| {
            let better = match new {
                Some(new) => {
                    db.execute(
                        "INSERT INTO picture (id, width, height, image) VALUES (?1, ?2, ?3, ?4)",
                        params![team::next_number(db)?, new.width, new.height, new.image],
                    )?;
                    Some(db.last_insert_rowid())
                }
                None => None,
            };
            db.execute("UPDATE line SET better = ?2 WHERE id = ?1", params![line_id, better])?;
            Ok(())
        })
    }

    /// Says what a picture shows, for people who cannot see it. An empty description takes it away.
    pub fn describe(&mut self, line_id: i64, description: Option<Description>) -> Result<()> {
        let text = description.and_then(Description::checked).map(|d| serde_json::to_string(&d)).transpose()?;
        self.step(Scope::Lines(&[line_id]), |db| {
            db.execute("UPDATE line SET description = ?2 WHERE id = ?1", params![line_id, text])?;
            Ok(())
        })
    }

    /// A picture that was put in the place of one on a page.
    pub fn picture(&self, id: i64) -> Result<Vec<u8>> {
        Ok(self.db.query_row("SELECT image FROM picture WHERE id = ?1", [id], |r| r.get(0))?)
    }

    /// Notes that the person found a page right, or not yet.
    pub fn set_done(&mut self, page_id: i64, done: bool) -> Result<()> {
        self.step(Scope::Page(page_id), |db| {
            db.execute("UPDATE page SET done = ?2 WHERE id = ?1", params![page_id, done])?;
            Ok(())
        })
    }

    /// Notes that something found on a page needs no more care.
    pub fn settle_finding(&mut self, page_id: i64, name: &str) -> Result<()> {
        self.step(Scope::Page(page_id), |db| {
            db.execute(
                "UPDATE page SET settled = json_insert(settled, '$[#]', ?2) WHERE id = ?1
                 AND NOT EXISTS (SELECT 1 FROM json_each(settled) WHERE value = ?2)",
                params![page_id, name],
            )?;
            Ok(())
        })
    }

    /// The texts a line had before, the first one last. What the reader gave comes at the end.
    pub fn history(&self, line_id: i64) -> Result<Vec<String>> {
        let mut texts: Vec<String> = self
            .db
            .prepare(
                "SELECT e.value ->> 1 ->> 5 FROM step, json_each(step.lines) AS e
                 WHERE e.value ->> 0 = ?1 AND undone = 0 AND e.value ->> 1 IS NOT NULL ORDER BY step.id DESC",
            )?
            .query_map([line_id], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let (now, read): (String, String) =
            self.db.query_row("SELECT text, ocr_text FROM line WHERE id = ?1", [line_id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
        texts.push(read);
        texts.insert(0, now);
        texts.dedup();
        texts.remove(0);
        Ok(texts)
    }

    /// Does something and writes down what it changed, all or nothing. What was taken back before is forgotten.
    fn step(&mut self, scope: Scope, work: impl FnOnce(&Connection) -> Result<()>) -> Result<()> {
        self.do_step(scope, work, true)
    }

    /// The same, also on a page that somebody else in the team may have.
    fn step_unchecked(&mut self, scope: Scope, work: impl FnOnce(&Connection) -> Result<()>) -> Result<()> {
        self.do_step(scope, work, false)
    }

    fn do_step(&mut self, scope: Scope, work: impl FnOnce(&Connection) -> Result<()>, checked: bool) -> Result<()> {
        let tx = self.db.transaction()?;
        let before = scope.look(&tx)?;
        work(&tx)?;
        let after = scope.look(&tx)?;
        let changed = |old: &States, new: &States| -> Vec<(i64, Option<String>, String)> {
            let changes = new.iter().filter(|(id, state)| old.get(id) != Some(state));
            changes.map(|(id, state)| (*id, old.get(id).cloned(), state.clone())).collect()
        };
        let (lines, pages) = (changed(&before.0, &after.0), changed(&before.1, &after.1));
        if checked {
            team::check(&tx, &lines, &pages)?;
        }
        if let Some(first) = lines.first().map(|l| l.0) {
            tx.execute(
                "UPDATE line SET touched = MAX(touched, ?2) WHERE id IN (SELECT value ->> 0 FROM json_each(?1))",
                params![serde_json::to_string(&lines)?, TOUCHED],
            )?;
            write_step(&tx, "SELECT page_id FROM line WHERE id = ?1", first, &lines, &pages)?;
        } else if let Some(first) = pages.first().map(|p| p.0) {
            write_step(&tx, "SELECT ?1", first, &lines, &pages)?;
        }
        Ok(tx.commit()?)
    }

    /// Takes back the latest change and tells where it was.
    pub fn undo(&mut self) -> Result<Option<Changed>> {
        self.go_back_or_on(false)
    }

    /// Does again what was taken back last.
    pub fn redo(&mut self) -> Result<Option<Changed>> {
        self.go_back_or_on(true)
    }

    /// Whether there is something to take back, and something to do again.
    pub fn can_undo(&self) -> Result<(bool, bool)> {
        let query = "SELECT EXISTS (SELECT 1 FROM step WHERE NOT undone), EXISTS (SELECT 1 FROM step WHERE undone)";
        Ok(self.db.query_row(query, [], |r| Ok((r.get(0)?, r.get(1)?)))?)
    }

    fn go_back_or_on(&mut self, on: bool) -> Result<Option<Changed>> {
        let tx = self.db.transaction()?;
        let query = if on {
            "SELECT id, page_id, lines, pages FROM step WHERE undone ORDER BY id LIMIT 1"
        } else {
            "SELECT id, page_id, lines, pages FROM step WHERE NOT undone ORDER BY id DESC LIMIT 1"
        };
        loop {
            let step: Option<(i64, i64, String, String)> =
                tx.query_row(query, [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).optional()?;
            let Some((id, page, lines, pages)) = step else {
                tx.commit()?;
                return Ok(None);
            };
            tx.execute("UPDATE step SET undone = ?2 WHERE id = ?1", params![id, !on])?;
            type Entries = Vec<(i64, Option<String>, String)>;
            let (lines, pages): (Entries, Entries) = (serde_json::from_str(&lines)?, serde_json::from_str(&pages)?);
            team::check(&tx, &lines, &pages)?;
            // Pages go first: one that gets another shape loses its lines, and those it had then come back after.
            let mut there = 0;
            let mut places = BTreeMap::new();
            for (page, old, new) in &pages {
                let (from, to) =
                    if on { (old.as_deref(), Some(new.as_str())) } else { (Some(new.as_str()), old.as_deref()) };
                there += arrange::put_page(&tx, *page, from, to, &mut places)?;
            }
            arrange::put_order(&tx, &places)?;
            for (line, old, new) in &lines {
                there += match if on { Some(new) } else { old.as_ref() } {
                    Some(state) => tx.execute(PUT_LINE, params![line, state])?,
                    None => tx.execute("UPDATE line SET position = -1 WHERE id = ?1", [line])?,
                };
            }
            // Its lines are gone, because the page was read again since.
            if there == 0 {
                continue;
            }
            let line = place_of(&tx, page, &lines)?;
            let mut all: Vec<i64> = tx
                .prepare("SELECT DISTINCT page_id FROM line WHERE id IN (SELECT value ->> 0 FROM json_each(?1))")?
                .query_map([serde_json::to_string(&lines)?], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            all.extend(pages.iter().map(|p| p.0));
            all.sort_unstable();
            all.dedup();
            tx.commit()?;
            return Ok(Some(Changed { page, line, pages: all }));
        }
    }
}

/// The states of lines and pages, by their ids.
type States = BTreeMap<i64, String>;

/// What a step can change.
enum Scope<'a> {
    Lines(&'a [i64]),
    /// A page and everything on it.
    Page(i64),
    /// All pages, and everything on some of them.
    Book(&'a [i64]),
}

impl Scope<'_> {
    fn look(&self, db: &Connection) -> Result<(States, States)> {
        let rows = |query: &str, value: &dyn rusqlite::ToSql| -> Result<States> {
            let mut q = db.prepare(query)?;
            let rows = q.query_map([value], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        };
        match self {
            Scope::Lines(ids) => {
                let query = format!("SELECT id, {LINE_STATE} FROM line WHERE id IN (SELECT value FROM json_each(?1))");
                Ok((rows(&query, &serde_json::to_string(ids)?)?, States::new()))
            }
            Scope::Book(ids) => {
                let query =
                    format!("SELECT id, {LINE_STATE} FROM line WHERE page_id IN (SELECT value FROM json_each(?1))");
                let lines = rows(&query, &serde_json::to_string(ids)?)?;
                Ok((lines, rows(&format!("SELECT id, {PAGE_STATE} FROM page WHERE ?1"), &true)?))
            }
            Scope::Page(id) => Ok((
                rows(&format!("SELECT id, {LINE_STATE} FROM line WHERE page_id = ?1"), id)?,
                rows(&format!("SELECT id, {PAGE_STATE} FROM page WHERE id = ?1"), id)?,
            )),
        }
    }
}

fn write_step(
    db: &Connection,
    page: &str,
    first: i64,
    lines: &[(i64, Option<String>, String)],
    pages: &[(i64, Option<String>, String)],
) -> Result<()> {
    db.execute("DELETE FROM step WHERE undone", [])?;
    db.execute(
        &format!("INSERT INTO step (page_id, lines, pages) VALUES (({page}), ?2, ?3)"),
        params![first, serde_json::to_string(lines)?, serde_json::to_string(pages)?],
    )?;
    Ok(())
}

/// The first line a step changed that is on the page now. When lines only moved, it is the one before them.
fn place_of(db: &Connection, page: i64, lines: &[(i64, Option<String>, String)]) -> Result<Option<i64>> {
    let position = |id: i64| -> Result<Option<i64>> {
        let query = "SELECT position FROM line WHERE id = ?1 AND page_id = ?2 AND position >= 0";
        Ok(db.query_row(query, [id, page], |r| r.get(0)).optional()?)
    };
    let rest = |state: &str| state.split_once(',').map(|s| s.1.to_owned());
    let mut best: Option<(i64, i64)> = None;
    let mut moved: Option<i64> = None;
    for (id, old, new) in lines {
        let Some(at) = position(*id)? else { continue };
        let gone = |s: &str| s.starts_with("[-1,");
        let same = old.as_ref().is_some_and(|old| rest(old) == rest(new) && !gone(old) && !gone(new));
        if same {
            moved = Some(moved.map_or(at, |m| m.min(at)));
        } else if best.is_none_or(|b| at < b.0) {
            best = Some((at, *id));
        }
    }
    let near = "SELECT id FROM line WHERE page_id = ?1 AND position BETWEEN 0 AND ?2 ORDER BY position DESC LIMIT 1";
    match (best, moved) {
        (Some((_, id)), _) => Ok(Some(id)),
        (None, Some(at)) => Ok(db.query_row(near, [page, (at - 1).max(0)], |r| r.get(0)).optional()?),
        (None, None) if lines.is_empty() => Ok(None),
        (None, None) => Ok(db.query_row(near, [page, 0], |r| r.get(0)).optional()?),
    }
}

/// Copies a book before it is changed for good, so that an earlier version of the app can still open the copy.
fn back_up(path: &Path) -> Result<()> {
    let folder = path.parent().unwrap_or(Path::new("")).join(BACKUP);
    std::fs::create_dir_all(&folder).with_context(|| format!("cannot save {}", folder.display()))?;
    let to = folder.join(path.file_name().context("a book has a name")?);
    // A copy that is there was made before, when bringing the book up to date did not work out.
    if !to.exists() {
        let part = to.with_extension("part");
        std::fs::copy(path, &part)
            .and_then(|_| std::fs::rename(&part, &to))
            .with_context(|| format!("cannot save {}", to.display()))?;
    }
    Ok(())
}

/// Brings a book made by an earlier version up to date. Two windows may try this at once.
fn upgrade(db: &mut Connection) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let format: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if format < 2 {
        tx.execute_batch("ALTER TABLE line ADD COLUMN doubts TEXT NOT NULL DEFAULT '[]'")?;
    }
    if format < 3 {
        tx.execute_batch(
            "ALTER TABLE page ADD COLUMN wanted TEXT;
             UPDATE page SET wanted = 'offline' WHERE engine IS NULL AND error IS NULL;",
        )?;
    }
    if format < 4 {
        tx.execute_batch(
            "ALTER TABLE line ADD COLUMN align TEXT;
             ALTER TABLE line ADD COLUMN bold INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE edit ADD COLUMN old_format TEXT;
             ALTER TABLE edit ADD COLUMN batch INTEGER;",
        )?;
    }
    if format < 5 {
        tx.execute_batch("ALTER TABLE line ADD COLUMN cell TEXT; ALTER TABLE edit ADD COLUMN old_page TEXT;")?;
    }
    if format < 6 {
        tx.execute_batch("ALTER TABLE page ADD COLUMN printed TEXT")?;
    }
    if format < 7 {
        tx.execute_batch("ALTER TABLE line ADD COLUMN guesses TEXT NOT NULL DEFAULT '[]'")?;
    }
    if format < 8 {
        tx.execute_batch("ALTER TABLE line ADD COLUMN vowelled INTEGER NOT NULL DEFAULT 0")?;
    }
    if format < 9 {
        tx.execute_batch(
            "ALTER TABLE line ADD COLUMN better INTEGER;
             CREATE TABLE picture (id INTEGER PRIMARY KEY, width INTEGER NOT NULL, height INTEGER NOT NULL, image BLOB NOT NULL);",
        )?;
    }
    if format < 11 {
        // What was done before can still be taken back in the copy.
        tx.execute_batch(
            "ALTER TABLE line ADD COLUMN words TEXT NOT NULL DEFAULT '[]';
             ALTER TABLE line ADD COLUMN touched INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE page ADD COLUMN done INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE page ADD COLUMN settled TEXT NOT NULL DEFAULT '[]';
             ALTER TABLE page ADD COLUMN thumb BLOB;
             UPDATE line SET touched = (SELECT 1 + MAX(old_format IS NOT NULL) FROM edit WHERE line_id = line.id)
             WHERE id IN (SELECT line_id FROM edit);
             DROP TABLE edit;
             DELETE FROM line WHERE position < 0;",
        )?;
        tx.execute_batch(STEPS)?;
    }
    if format < 12 {
        tx.execute_batch(
            "ALTER TABLE page ADD COLUMN scan INTEGER;
             ALTER TABLE page ADD COLUMN shape TEXT NOT NULL DEFAULT '{}';
             ALTER TABLE page ADD COLUMN stale INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE page ADD COLUMN sideways INTEGER NOT NULL DEFAULT 0;
             DROP INDEX IF EXISTS page_list;
             DROP INDEX IF EXISTS line_doubts;",
        )?;
        tx.execute_batch(SCANS)?;
        tx.execute_batch(INDEXES)?;
    }
    if format < 13 {
        tx.execute_batch("ALTER TABLE page ADD COLUMN source TEXT")?;
        tx.execute_batch(team::TEAM)?;
    }
    if format < 14 {
        tx.execute_batch("ALTER TABLE line ADD COLUMN description TEXT")?;
    }
    tx.pragma_update(None, "user_version", FORMAT)?;
    Ok(tx.commit()?)
}

/// The lines on a page, in order.
fn lines_on(db: &Connection, page_id: i64) -> Result<Vec<Line>> {
    let mut q = db.prepare(
        "SELECT line.id, x0, y0, x1, y1, ocr_text, text, confidence, role, starts_paragraph, reviewed, doubts, align, bold,
                cell, guesses, vowelled, picture.id, picture.width, picture.height, words,
                description
         FROM line LEFT JOIN picture ON picture.id = line.better WHERE page_id = ?1 AND position >= 0 ORDER BY position",
    )?;
    let lines = q
        .query_map([page_id], |r| {
            let role: String = r.get(8)?;
            let doubts: String = r.get(11)?;
            let guesses: String = r.get(15)?;
            Ok(Line {
                id: r.get(0)?,
                bbox: BBox::new(r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?),
                ocr_text: r.get(5)?,
                text: r.get(6)?,
                confidence: r.get(7)?,
                doubts: serde_json::from_str(&doubts).unwrap_or_default(),
                guesses: serde_json::from_str(&guesses).unwrap_or_default(),
                role: Role::parse(&role).unwrap_or(Role::Body),
                starts_paragraph: r.get(9)?,
                reviewed: r.get(10)?,
                vowelled: r.get(16)?,
                align: r.get::<_, Option<String>>(12)?.and_then(|a| Align::parse(&a)),
                bold: r.get(13)?,
                cell: r.get::<_, Option<String>>(14)?.and_then(|c| serde_json::from_str(&c).ok()),
                better: match r.get(17)? {
                    Some(id) => Some(Better { id, width: r.get(18)?, height: r.get(19)? }),
                    None => None,
                },
                words: serde_json::from_str(&r.get::<_, String>(20)?).unwrap_or_default(),
                description: r.get::<_, Option<String>>(21)?.and_then(|d| serde_json::from_str(&d).ok()),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(lines)
}

fn insert_line(db: &Connection, page_id: i64, position: usize, l: &Line) -> Result<()> {
    insert_line_as(db, page_id, position, l, team::next_number(db)?).map(drop)
}

/// Adds a line with a number of its own, or with `None` the next one that is free, and returns it.
fn insert_line_as(db: &Connection, page_id: i64, position: usize, l: &Line, id: Option<i64>) -> Result<i64> {
    db.execute(
        "INSERT INTO line (page_id, position, x0, y0, x1, y1, ocr_text, text, confidence, role, starts_paragraph,
                           reviewed, doubts, align, bold, cell, guesses, vowelled, words, id, description)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21)",
        params![
            page_id,
            position as i64,
            l.bbox.x0,
            l.bbox.y0,
            l.bbox.x1,
            l.bbox.y1,
            l.ocr_text,
            l.text,
            l.confidence,
            l.role.as_str(),
            l.starts_paragraph,
            l.reviewed,
            serde_json::to_string(&l.doubts)?,
            l.align.map(Align::as_str),
            l.bold,
            l.cell.map(|c| serde_json::to_string(&c)).transpose()?,
            serde_json::to_string(&l.guesses)?,
            l.vowelled,
            serde_json::to_string(&l.words)?,
            id,
            l.description.as_ref().map(serde_json::to_string).transpose()?,
        ],
    )?;
    Ok(db.last_insert_rowid())
}

fn prepare(db: &mut Connection) -> Result<()> {
    // Several parts of the app write into a shared book. One that has read already could not wait for another.
    db.set_transaction_behavior(TransactionBehavior::Immediate);
    db.pragma_update(None, "foreign_keys", true)?;
    db.pragma_update(None, "synchronous", "FULL")?;
    db.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str) -> Line {
        Line {
            confidence: 0.9,
            role: Role::Footnote,
            starts_paragraph: true,
            ..Line::new(BBox::new(1., 2., 30., 14.), text)
        }
    }

    fn back(p: &mut Project) -> Option<i64> {
        p.undo().unwrap().and_then(|c| c.line)
    }

    #[test]
    fn formatting_is_undone_in_one_step() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Project::create(&dir.path().join("a.alif"), "t").unwrap();
        let page = p.add_page(b"1", 1, 1, Reader::Offline).unwrap();
        let left = Line { bbox: BBox::new(1., 2., 14., 14.), ..line("ب") };
        let right = Line { bbox: BBox::new(16., 2., 30., 14.), ..line("أ") };
        p.set_page_result(page, "test", &[right, left, line("ج")]).unwrap();
        let before = p.page(page).unwrap().lines;
        let ids: Vec<i64> = before.iter().map(|l| l.id).collect();
        p.edit_line(ids[1], "بب").unwrap();
        p.format_lines(&ids[..2], Format::Role(Role::Verse)).unwrap();
        p.format_lines(&ids[2..], Format::Align(Some(Align::Center))).unwrap();
        p.format_lines(&ids[2..], Format::Bold(true)).unwrap();
        let l = p.page(page).unwrap().lines;
        assert_eq!((l[0].role, l[0].starts_paragraph), (Role::Verse, true));
        assert_eq!((l[1].role, l[1].starts_paragraph), (Role::Verse, false));
        assert_eq!((l[2].align, l[2].bold, l[2].role), (Some(Align::Center), true, Role::Footnote));
        assert_eq!(back(&mut p), Some(ids[2]));
        assert_eq!(back(&mut p), Some(ids[2]));
        assert_eq!(back(&mut p), Some(ids[0]));
        assert_eq!(p.page(page).unwrap().lines[1].text, "بب");
        assert_eq!(back(&mut p), Some(ids[1]));
        assert_eq!(p.page(page).unwrap().lines, before);
    }

    #[test]
    fn a_correction_is_undone_with_its_doubts() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Project::create(&dir.path().join("a.alif"), "t").unwrap();
        let page = p.add_page(b"1", 1, 1, Reader::Offline).unwrap();
        p.set_page_result(page, "test", &[Line { doubts: vec![1], ..line("قال الشاعز") }, line("ب")]).unwrap();
        let before = p.page(page).unwrap().lines;
        let new = Line { text: "قال الشاعر".into(), doubts: vec![], confidence: 1.0, ..before[0].clone() };
        p.correct_lines(&[&new]).unwrap();
        assert_eq!(p.page(page).unwrap().lines[0], new);
        assert_eq!(back(&mut p), Some(new.id));
        assert_eq!(p.page(page).unwrap().lines, before);
    }

    #[test]
    fn changes_to_a_table_are_undone_one_by_one() {
        use crate::table::{change_table, TableChange};
        let dir = tempfile::tempdir().unwrap();
        let mut p = Project::create(&dir.path().join("a.alif"), "t").unwrap();
        let page = p.add_page(b"1", 1, 1, Reader::Offline).unwrap();
        let cell = |row, text| Line {
            role: Role::Table,
            cell: Some(crate::Cell { table: 0, row, col: 0, rows: 1, cols: 1 }),
            ..line(text)
        };
        p.set_page_result(page, "test", &[line("قبل"), cell(0, "أ"), cell(1, "ب")]).unwrap();
        let mut states = vec![p.page(page).unwrap().lines];
        for (at, change) in [(1, TableChange::AddColumn), (3, TableChange::RemoveRow), (1, TableChange::MergeNext)] {
            let lines = change_table(states.last().unwrap(), at, change).unwrap();
            p.arrange_lines(page, &lines).unwrap();
            states.push(p.page(page).unwrap().lines);
        }
        assert_eq!(states[2].iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["قبل", "أ", ""]);
        p.edit_line(states[3][1].id, "أأ").unwrap();
        assert_eq!(back(&mut p), Some(states[3][1].id));
        while let Some(state) = states.pop() {
            assert_eq!(p.page(page).unwrap().lines, state);
            assert_eq!(p.undo().unwrap().is_some(), !states.is_empty());
        }
    }

    #[test]
    fn edits_and_undo_survive_reopening_from_an_arabic_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("كتاب الأغاني الجزء ١.alif");
        let mut p = Project::create(&path, "الأغاني").unwrap();
        let page = p.add_page(b"img", 100, 200, Reader::Offline).unwrap();
        p.set_page_result(page, "test", &[line("قال الشاعز"), line("ثانيا")]).unwrap();
        let id = p.page(page).unwrap().lines[0].id;
        p.edit_line(id, "قال الشاعر").unwrap();
        p.edit_line(id, "قال الشاعر:").unwrap();
        drop(p);

        let mut p = Project::open(&path).unwrap();
        assert_eq!(p.title().unwrap(), "الأغاني");
        let l = p.page(page).unwrap().lines[0].clone();
        assert_eq!((l.text.as_str(), l.ocr_text.as_str(), l.reviewed), ("قال الشاعر:", "قال الشاعز", true));
        assert_eq!((l.role, l.bbox), (Role::Footnote, BBox::new(1., 2., 30., 14.)));
        assert_eq!(back(&mut p), Some(id));
        assert_eq!(p.page(page).unwrap().lines[0].text, "قال الشاعر");
        assert_eq!(back(&mut p), Some(id));
        let l = p.page(page).unwrap().lines[0].clone();
        assert_eq!((l.text.as_str(), l.reviewed), ("قال الشاعز", false));
        assert_eq!(back(&mut p), None);
    }

    #[test]
    fn a_failed_result_leaves_the_old_lines() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Project::create(&dir.path().join("a.alif"), "t").unwrap();
        let page = p.add_page(b"img", 1, 1, Reader::Offline).unwrap();
        p.set_page_result(page, "test", &[line("أ")]).unwrap();
        let mut bad = line("ب");
        bad.confidence = f32::NAN; // SQLite stores NaN as NULL, which the table refuses
        assert!(p.set_page_result(page, "test", &[line("ج"), bad]).is_err());
        assert_eq!(p.page(page).unwrap().lines[0].text, "أ");
    }

    #[test]
    fn pages_report_waiting_done_and_failed() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Project::create(&dir.path().join("a.alif"), "t").unwrap();
        let (a, b, _) = (
            p.add_page(b"1", 1, 1, Reader::Offline).unwrap(),
            p.add_page(b"2", 1, 1, Reader::Offline).unwrap(),
            p.add_page(b"3", 1, 1, Reader::Offline).unwrap(),
        );
        p.set_page_result(a, "waraqa", &[]).unwrap();
        p.set_page_error(b, "broken").unwrap();
        let s: Vec<_> = p.pages().unwrap().into_iter().map(|i| (i.position, i.engine, i.error)).collect();
        assert_eq!(s, [(0, Some("waraqa".into()), None), (1, None, Some("broken".into())), (2, None, None)]);
        assert_eq!(p.image(b).unwrap(), b"2");
    }

    #[test]
    fn doubtful_words_are_settled_one_by_one() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Project::create(&dir.path().join("a.alif"), "t").unwrap();
        let page = p.add_page(b"1", 1, 1, Reader::Offline).unwrap();
        let guesses = vec![crate::Guess { word: "الشاعز".into(), instead: vec!["الشاعر".into()] }];
        p.set_page_result(page, "test", &[Line { doubts: vec![1, 2], guesses, ..line("قال الشاعز ثم") }]).unwrap();
        let now = |p: &Project| p.page(page).unwrap().lines.remove(0);
        let first = now(&p);
        assert_eq!(first.guesses[0].instead, ["الشاعر"]);
        p.settle_word(first.id, 1, "قال الشاعر ثم").unwrap();
        assert_eq!((now(&p).text.as_str(), now(&p).doubts, now(&p).reviewed), ("قال الشاعر ثم", vec![2], false));
        p.settle_word(first.id, 2, "قال الشاعر ثم").unwrap();
        assert!(now(&p).reviewed);
        p.undo().unwrap();
        p.undo().unwrap();
        assert_eq!(now(&p), first);
    }

    #[test]
    fn corrections_come_back_after_reading_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Project::create(&dir.path().join("a.alif"), "t").unwrap();
        let page = p.add_page(b"1", 1, 1, Reader::Offline).unwrap();
        let texts = |p: &Project| p.page(page).unwrap().lines.into_iter().map(|l| l.text).collect::<Vec<_>>();
        p.set_page_result(page, "test", &[line("أ"), line("ب")]).unwrap();
        // Nothing to keep yet.
        p.set_page_result(page, "test", &[line("ت"), line("ب")]).unwrap();
        assert_eq!(back(&mut p), None);
        let id = p.page(page).unwrap().lines[0].id;
        p.edit_line(id, "تصحيح").unwrap();
        p.set_page_result(page, "test", &[line("جديد")]).unwrap();
        assert_eq!(texts(&p), ["جديد"]);
        assert_eq!(back(&mut p), Some(id));
        assert_eq!(texts(&p), ["تصحيح", "ب"]);
        p.undo().unwrap();
        assert_eq!(texts(&p), ["ت", "ب"]);
    }

    #[test]
    fn doubts_are_counted_until_the_line_is_reviewed() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Project::create(&dir.path().join("a.alif"), "t").unwrap();
        let page = p.add_page(b"1", 1, 1, Reader::Offline).unwrap();
        let unsure = Line { doubts: vec![0, 2], ..line("قال الشاعز ثم") };
        p.set_page_result(page, "test", &[unsure.clone(), unsure]).unwrap();
        assert_eq!(p.pages().unwrap()[0].doubts, 4);
        let first = p.page(page).unwrap().lines[0].clone();
        assert_eq!(first.doubts, [0, 2]);
        p.edit_line(first.id, &first.text).unwrap();
        assert_eq!(p.pages().unwrap()[0].doubts, 2);
        p.undo().unwrap();
        assert_eq!(p.pages().unwrap()[0].doubts, 4);
        // A block that was found right is one step, and its text stays.
        let ids: Vec<i64> = p.page(page).unwrap().lines.iter().map(|l| l.id).collect();
        p.format_lines(&ids, Format::Reviewed(true)).unwrap();
        assert_eq!(p.pages().unwrap()[0].doubts, 0);
        assert!(p.page(page).unwrap().lines.iter().all(|l| l.reviewed && l.text == "قال الشاعز ثم"));
        p.undo().unwrap();
        assert_eq!(p.pages().unwrap()[0].doubts, 4);
    }

    #[test]
    fn what_was_taken_back_can_be_done_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Project::create(&dir.path().join("a.alif"), "t").unwrap();
        let page = p.add_page(b"1", 1, 1, Reader::Offline).unwrap();
        p.set_page_result(page, "test", &[line("أ"), line("ب"), line("ج")]).unwrap();
        let mut states = vec![(p.page(page).unwrap(), p.pages().unwrap())];
        let ids: Vec<i64> = states[0].0.lines.iter().map(|l| l.id).collect();
        for n in 0..6 {
            match n {
                0 => p.edit_line(ids[0], "أأ").unwrap(),
                1 => p.format_lines(&ids[1..], Format::Bold(true)).unwrap(),
                2 => {
                    let mut lines = p.page(page).unwrap().lines;
                    lines.remove(0);
                    lines.push(line("جديد"));
                    p.arrange_lines(page, &lines).unwrap()
                }
                3 => p.settle_finding(page, "hard").unwrap(),
                4 => p.set_done(page, true).unwrap(),
                _ => p.set_page_result(page, "test", &[line("مرة أخرى")]).unwrap(),
            }
            states.push((p.page(page).unwrap(), p.pages().unwrap()));
        }
        assert!(states[5].1[0].done && states[5].1[0].settled == ["hard"] && !states[6].1[0].done);
        let now = |p: &Project| (p.page(page).unwrap(), p.pages().unwrap());
        for state in states[..6].iter().rev() {
            assert_eq!(p.undo().unwrap().unwrap().pages, [page]);
            assert_eq!(&now(&p), state);
        }
        assert_eq!((p.undo().unwrap(), p.can_undo().unwrap()), (None, (false, true)));
        for state in &states[1..] {
            assert!(p.redo().unwrap().is_some());
            assert_eq!(&now(&p), state);
        }
        p.undo().unwrap();
        // Something new takes the place of what was taken back. Nothing new does not.
        p.set_done(page, true).unwrap();
        assert_eq!(p.can_undo().unwrap(), (true, true));
        p.edit_line(ids[1], "بب").unwrap();
        assert_eq!((p.redo().unwrap(), p.can_undo().unwrap()), (None, (true, false)));
        assert_eq!(p.history(ids[1]).unwrap(), ["ب"]);
    }

    #[test]
    fn undo_passes_over_lines_that_are_gone() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Project::create(&dir.path().join("a.alif"), "t").unwrap();
        let pages: Vec<i64> = (0..2).map(|_| p.add_page(b"1", 1, 1, Reader::Offline).unwrap()).collect();
        pages.iter().for_each(|&id| p.set_page_result(id, "test", &[line("أ")]).unwrap());
        let first = p.page(pages[0]).unwrap().lines[0].id;
        p.edit_line(first, "ب").unwrap();
        p.edit_line(p.page(pages[1]).unwrap().lines[0].id, "ب").unwrap();
        p.db.execute("DELETE FROM line WHERE page_id = ?1", [pages[1]]).unwrap();
        assert_eq!(p.undo().unwrap(), Some(Changed { page: pages[0], line: Some(first), pages: vec![pages[0]] }));
    }

    #[test]
    fn a_better_picture_can_be_taken_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Project::create(&dir.path().join("a.alif"), "t").unwrap();
        let page = p.add_page(b"1", 1, 1, Reader::Offline).unwrap();
        p.set_page_result(page, "test", &[Line { role: Role::Figure, ..line("") }]).unwrap();
        let id = p.page(page).unwrap().lines[0].id;
        let better = |p: &Project| p.page(page).unwrap().lines[0].better;
        let new = |image: &[u8], width| NewPage {
            image: image.into(),
            width,
            height: 3,
            error: None,
            printed: vec![],
            shape: Shape::default(),
            sideways: false,
        };
        p.set_picture(id, Some(&new(b"first", 4))).unwrap();
        p.set_picture(id, Some(&new(b"second", 5))).unwrap();
        p.set_picture(id, None).unwrap();
        assert_eq!(better(&p), None);
        p.undo().unwrap();
        let second = better(&p).unwrap();
        assert_eq!((second.width, p.picture(second.id).unwrap()), (5, b"second".to_vec()));
        // Other changes and their undo leave it as it is.
        p.format_lines(&[id], Format::Role(Role::Header)).unwrap();
        p.undo().unwrap();
        assert_eq!(better(&p), Some(second));
        p.undo().unwrap();
        assert_eq!(better(&p).unwrap().width, 4);
        p.undo().unwrap();
        assert_eq!(better(&p), None);
    }

    /// Takes from a book what later versions added, down to the given format.
    fn make_older(p: &Project, format: i64) {
        let added = [
            (14, "ALTER TABLE line DROP COLUMN description;"),
            (
                13,
                "DROP TRIGGER team_line_new; DROP TRIGGER team_line_changed; DROP TRIGGER team_line_gone;
                  DROP TRIGGER team_page_changed; DROP TRIGGER team_page_new; DROP TABLE team_page; DROP TABLE late;
                  ALTER TABLE page DROP COLUMN source;",
            ),
            (
                12,
                "DROP INDEX page_list; DROP INDEX line_doubts; DROP TABLE scan;
                  ALTER TABLE page DROP COLUMN scan; ALTER TABLE page DROP COLUMN shape;
                  ALTER TABLE page DROP COLUMN stale; ALTER TABLE page DROP COLUMN sideways;",
            ),
            (
                11,
                "ALTER TABLE line DROP COLUMN words; ALTER TABLE line DROP COLUMN touched;
                  ALTER TABLE page DROP COLUMN done; ALTER TABLE page DROP COLUMN settled;
                  ALTER TABLE page DROP COLUMN thumb; DROP TABLE step;
                  CREATE TABLE edit (id INTEGER PRIMARY KEY, line_id INTEGER, old_text TEXT, old_reviewed INTEGER,
                                     old_format TEXT, batch INTEGER, old_page TEXT);",
            ),
            (9, "ALTER TABLE line DROP COLUMN better; DROP TABLE picture;"),
            (8, "ALTER TABLE line DROP COLUMN vowelled;"),
            (7, "ALTER TABLE line DROP COLUMN guesses;"),
            (6, "ALTER TABLE page DROP COLUMN printed;"),
            (5, "ALTER TABLE line DROP COLUMN cell; ALTER TABLE edit DROP COLUMN old_page;"),
            (
                4,
                "ALTER TABLE line DROP COLUMN align; ALTER TABLE line DROP COLUMN bold;
                 ALTER TABLE edit DROP COLUMN old_format; ALTER TABLE edit DROP COLUMN batch;",
            ),
            (3, "ALTER TABLE page DROP COLUMN wanted;"),
            (2, "ALTER TABLE line DROP COLUMN doubts;"),
        ];
        for (_, back) in added.iter().filter(|(since, _)| *since > format) {
            p.db.execute_batch(back).unwrap();
        }
        p.db.pragma_update(None, "user_version", format).unwrap();
    }

    #[test]
    fn the_library_can_look_into_books_of_every_earlier_version() {
        let dir = tempfile::tempdir().unwrap();
        for format in 1..=FORMAT {
            let path = dir.path().join(format!("{format}.alif"));
            let mut p = Project::create(&path, "كتاب").unwrap();
            let read = p.add_page(b"1", 1, 1, Reader::Offline).unwrap();
            p.set_page_result(read, "test", &[line("أ")]).unwrap();
            p.add_page(b"2", 1, 1, Reader::Lens).unwrap();
            make_older(&p, format);
            drop(p);
            let look = Project::look(&path).unwrap();
            let seen = look.summary().unwrap();
            assert_eq!((seen.pages, seen.waiting), (2, 1), "format {format}");
            assert_eq!(look.note("any").unwrap(), None);
            let reader = if format < 3 { Reader::Offline } else { Reader::Lens };
            assert_eq!(look.waits().unwrap(), [reader], "format {format}");
            drop(look);
            assert_eq!(Project::open(&path).unwrap().waits().unwrap(), [reader], "format {format}, opened");
        }
    }

    #[test]
    fn a_book_from_the_first_version_still_opens() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.alif");
        let mut p = Project::create(&path, "t").unwrap();
        let page = p.add_page(b"1", 1, 1, Reader::Offline).unwrap();
        p.set_page_result(page, "test", &[line("أ")]).unwrap();
        p.add_page(b"2", 1, 1, Reader::Lens).unwrap();
        make_older(&p, 1);
        drop(p);
        for _ in 0..2 {
            let p = Project::open(&path).unwrap();
            let l = p.page(page).unwrap().lines[0].clone();
            assert_eq!((l.text.as_str(), l.doubts), ("أ", vec![]));
            let wanted: Vec<_> = p.pages().unwrap().into_iter().map(|p| p.wanted).collect();
            assert_eq!(wanted, [None, Some(Reader::Offline)]);
        }
        // The copy is still the old one.
        let copy = Project::look(&dir.path().join("Backup/a.alif")).unwrap();
        assert_eq!(copy.db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0)).unwrap(), 1);
    }

    #[test]
    fn a_summary_counts_without_changing_the_book() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.alif");
        let mut p = Project::create(&path, "كتاب").unwrap();
        let ids: Vec<i64> = (0..3).map(|_| p.add_page(b"x", 1, 1, Reader::Offline).unwrap()).collect();
        let lines = [Line { doubts: vec![0, 1], ..line("كلمة أخرى") }, line("سطر")];
        p.set_page_result(ids[0], "e", &lines).unwrap();
        p.set_page_error(ids[1], "broken").unwrap();
        p.set_title("اسم جديد").unwrap();
        let seen = Project::look(&path).unwrap().summary().unwrap();
        assert_eq!(seen, Summary { title: "اسم جديد".into(), pages: 3, waiting: 1, failed: 1, doubts: 2 });
        assert!(Project::look(&path).unwrap().set_title("لا").is_err());
        assert!(Project::look(&dir.path().join("none.alif")).is_err());
        // A book from the first version has neither doubts nor waiting pages.
        p.db.execute_batch(
            "DROP TRIGGER team_line_changed; DROP TRIGGER team_page_changed; DROP INDEX page_list; DROP INDEX line_doubts;
             ALTER TABLE page DROP COLUMN wanted; ALTER TABLE line DROP COLUMN doubts; PRAGMA user_version = 1",
        )
        .unwrap();
        let old = Project::look(&path).unwrap().summary().unwrap();
        assert_eq!((old.pages, old.waiting, old.doubts), (3, 1, 0));
    }

    #[test]
    fn giving_up_on_google_keeps_pages_that_have_text() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Project::create(&dir.path().join("a.alif"), "t").unwrap();
        let read = p.add_page(b"1", 1, 1, Reader::Offline).unwrap();
        p.add_page(b"2", 1, 1, Reader::Lens).unwrap();
        p.set_page_result(read, "test", &[line("أ")]).unwrap();
        p.want(read, Reader::Lens).unwrap();
        let wanted = |p: &Project| p.pages().unwrap().into_iter().map(|p| p.wanted).collect::<Vec<_>>();
        assert_eq!(wanted(&p), [Some(Reader::Lens), Some(Reader::Lens)]);
        p.want_offline_only().unwrap();
        assert_eq!(wanted(&p), [None, Some(Reader::Offline)]);
        assert_eq!(p.page(read).unwrap().lines[0].text, "أ");
    }

    #[test]
    fn refuses_other_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.alif");
        assert!(Project::open(&path).is_err());
        std::fs::write(&path, "not a project, only some text that is long enough to have a header").unwrap();
        assert!(Project::open(&path).is_err());
        assert!(Project::create(&path, "t").is_err());
    }
}
