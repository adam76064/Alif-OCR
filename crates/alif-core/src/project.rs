//! A book is one SQLite file. Every edit is saved at once, the original OCR text is kept, and
//! undo survives closing the app.

use crate::headers::titles_among_headers;
use crate::table::cell_of;
use crate::verse::verse_starts;
use crate::{Align, BBox, Better, Line, Page, Role};
use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// 2 added `line.doubts`, 3 added `page.wanted`, 4 added `line.align`, `line.bold` and undo for them,
/// 5 added `line.cell`, `edit.old_page` and lines out of use, whose position is -1,
/// 6 added `page.printed`, 7 added `line.guesses`, 8 added `line.vowelled`, 9 added `line.better` and `picture`,
/// 10 lets a page wait for ScreenAI.
const FORMAT: i64 = 10;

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
    printed TEXT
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
    better INTEGER
);
CREATE INDEX line_page ON line(page_id, position);
CREATE TABLE edit (
    id INTEGER PRIMARY KEY,
    line_id INTEGER NOT NULL REFERENCES line(id) ON DELETE CASCADE,
    old_text TEXT NOT NULL,
    old_reviewed INTEGER NOT NULL,
    old_format TEXT,
    batch INTEGER,
    old_page TEXT
);
CREATE TABLE picture (
    id INTEGER PRIMARY KEY,
    width INTEGER NOT NULL,
    height INTEGER NOT NULL,
    image BLOB NOT NULL
);
";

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
    /// Unsure words in lines nobody has reviewed yet.
    pub doubts: u32,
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
        prepare(&db)?;
        let tx = db.transaction()?;
        tx.execute_batch(SCHEMA)?;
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
        prepare(&db)?;
        if format < FORMAT {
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
        let query = format!(
            "SELECT (SELECT value FROM meta WHERE key = 'title'),
                    COUNT(*), COALESCE(SUM({waits}), 0), COALESCE(SUM(error IS NOT NULL), 0),
                    (SELECT COALESCE(SUM({doubts}), 0) FROM line WHERE reviewed = 0 AND position >= 0)
             FROM page"
        );
        Ok(self.db.query_row(&query, [], |r| {
            Ok(Summary { title: r.get(0)?, pages: r.get(1)?, waiting: r.get(2)?, failed: r.get(3)?, doubts: r.get(4)? })
        })?)
    }

    pub fn set_title(&mut self, title: &str) -> Result<()> {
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
             VALUES ((SELECT COALESCE(MAX(position) + 1, 0) FROM page), ?1, ?2, ?3, ?4)",
            params![width, height, image, reader.as_str()],
        )?;
        Ok(self.db.last_insert_rowid())
    }

    /// Adds pages at the end and remembers `value` under `key`, all or nothing.
    pub fn add_pages(&mut self, pages: &[NewPage], reader: Reader, key: &str, value: &str) -> Result<()> {
        let tx = self.db.transaction()?;
        for p in pages {
            tx.execute(
                "INSERT INTO page (position, width, height, image, wanted, error, printed)
                 VALUES ((SELECT COALESCE(MAX(position) + 1, 0) FROM page), ?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    p.width,
                    p.height,
                    p.image,
                    p.error.is_none().then(|| reader.as_str()),
                    p.error,
                    (!p.printed.is_empty()).then(|| serde_json::to_string(&p.printed)).transpose()?
                ],
            )?;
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

    /// Replaces a page's picture, such as one turned the right way up, and asks for it to be read.
    pub fn replace_picture(&mut self, page_id: i64, new: &NewPage, reader: Reader) -> Result<()> {
        let tx = self.db.transaction()?;
        // The old lines no longer lie over their words.
        tx.execute("DELETE FROM line WHERE page_id = ?1", [page_id])?;
        tx.execute(
            "UPDATE page SET image = ?2, width = ?3, height = ?4, wanted = ?5, engine = NULL, error = NULL,
                             printed = NULL WHERE id = ?1",
            params![page_id, new.image, new.width, new.height, reader.as_str()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Once every page is read, takes titles that were mistaken for a running header into the
    /// text. Lines whose kind a person chose are left alone.
    pub fn settle_headers(&mut self) -> Result<()> {
        let pages = self.pages()?.iter().map(|p| self.page(p.id)).collect::<Result<Vec<_>>>()?;
        let tx = self.db.transaction()?;
        for (id, role) in titles_among_headers(&pages) {
            tx.execute(
                "UPDATE line SET role = ?2, starts_paragraph = 1 WHERE id = ?1
                 AND NOT EXISTS (SELECT 1 FROM edit WHERE line_id = ?1 AND old_format IS NOT NULL)",
                params![id, role.as_str()],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Asks for a page to be read, again if it was read before. Its text stays until then.
    pub fn want(&mut self, page_id: i64, reader: Reader) -> Result<()> {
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
                    (SELECT COALESCE(SUM(json_array_length(doubts)), 0) FROM line WHERE page_id = page.id AND reviewed = 0 AND position >= 0)
             FROM page ORDER BY position",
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
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn image(&self, page_id: i64) -> Result<Vec<u8>> {
        Ok(self.db.query_row("SELECT image FROM page WHERE id = ?1", [page_id], |r| r.get(0))?)
    }

    /// The words inside a page of a digital PDF. Empty for a scan.
    pub fn printed_words(&self, page_id: i64) -> Result<Vec<PrintedWord>> {
        let words: Option<String> =
            self.db.query_row("SELECT printed FROM page WHERE id = ?1", [page_id], |r| r.get(0))?;
        Ok(words.map(|w| serde_json::from_str(&w)).transpose()?.unwrap_or_default())
    }

    /// Stores what an engine read, replacing the page's earlier lines in one step.
    pub fn set_page_result(&mut self, page_id: i64, engine: &str, lines: &[Line]) -> Result<()> {
        let tx = self.db.transaction()?;
        // What the person did to an earlier reading stays in the book, so that undo can bring it back.
        let touched: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM edit JOIN line ON line.id = line_id WHERE page_id = ?1)",
            [page_id],
            |r| r.get(0),
        )?;
        if touched {
            let first = tx
                .query_row(
                    "SELECT id FROM line WHERE page_id = ?1 AND position >= 0 ORDER BY position",
                    [page_id],
                    |r| r.get(0),
                )
                .optional()?;
            replace_lines(&tx, page_id, first)?;
        } else {
            tx.execute("DELETE FROM line WHERE page_id = ?1", [page_id])?;
        }
        for (k, l) in lines.iter().enumerate() {
            insert_line(&tx, page_id, k, l)?;
        }
        let changed = tx.execute(
            "UPDATE page SET engine = ?2, error = NULL, wanted = NULL WHERE id = ?1",
            params![page_id, engine],
        )?;
        if changed == 0 {
            bail!("page {page_id} is not in this project");
        }
        tx.commit()?;
        Ok(())
    }

    pub fn set_page_error(&mut self, page_id: i64, error: &str) -> Result<()> {
        self.db.execute("UPDATE page SET error = ?2, wanted = NULL WHERE id = ?1", params![page_id, error])?;
        Ok(())
    }

    pub fn page(&self, page_id: i64) -> Result<Page> {
        let (index, width, height) =
            self.db.query_row("SELECT position, width, height FROM page WHERE id = ?1", [page_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?;
        let mut q = self.db.prepare(
            "SELECT line.id, x0, y0, x1, y1, ocr_text, text, confidence, role, starts_paragraph, reviewed, doubts, align, bold,
                    cell, guesses, vowelled, picture.id, picture.width, picture.height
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
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Page { index, width, height, lines })
    }

    /// The page a line belongs to.
    pub fn page_of(&self, line_id: i64) -> Result<i64> {
        Ok(self.db.query_row("SELECT page_id FROM line WHERE id = ?1", [line_id], |r| r.get(0))?)
    }

    /// Changes a line's text and marks it reviewed. The engine's text stays as it was.
    pub fn edit_line(&mut self, line_id: i64, text: &str) -> Result<()> {
        let tx = self.db.transaction()?;
        let kept = tx.execute(
            "INSERT INTO edit (line_id, old_text, old_reviewed)
             SELECT id, text, reviewed FROM line WHERE id = ?1 AND (text <> ?2 OR reviewed = 0)",
            params![line_id, text],
        )?;
        if kept > 0 {
            tx.execute("UPDATE line SET text = ?2, reviewed = 1 WHERE id = ?1", params![line_id, text])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Settles one doubtful word of a line, counted in `ocr_text`, with the new text of the line. The line
    /// counts as reviewed once none are left.
    pub fn settle_word(&mut self, line_id: i64, word: u32, text: &str) -> Result<()> {
        let page = self.page(self.page_of(line_id)?)?;
        let mut line = page.lines.into_iter().find(|l| l.id == line_id).context("the line is not on the page")?;
        line.text = text.to_owned();
        line.doubts.retain(|&d| d != word);
        line.reviewed |= line.doubts.is_empty();
        self.correct_lines(&[&line])
    }

    /// Saves lines whose text was corrected by the app, in one step that undo takes back whole.
    pub fn correct_lines(&mut self, lines: &[&Line]) -> Result<()> {
        let tx = self.db.transaction()?;
        let batch: i64 = tx.query_row("SELECT COALESCE(MAX(id), 0) + 1 FROM edit", [], |r| r.get(0))?;
        for l in lines {
            tx.execute(
                "INSERT INTO edit (line_id, old_text, old_reviewed, batch, old_format)
                 SELECT id, text, reviewed, ?2, json_array(role, starts_paragraph, align, bold, doubts, confidence, vowelled)
                 FROM line WHERE id = ?1",
                params![l.id, batch],
            )?;
            tx.execute(
                "UPDATE line SET text = ?2, doubts = ?3, confidence = ?4, reviewed = ?5, vowelled = ?6 WHERE id = ?1",
                params![l.id, l.text, serde_json::to_string(&l.doubts)?, l.confidence, l.reviewed, l.vowelled],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Puts the lines of a page in another arrangement, in one step that undo takes back whole. Lines without
    /// an id are new, and lines that are missing are taken off the page.
    pub fn arrange_lines(&mut self, page_id: i64, lines: &[Line]) -> Result<()> {
        let now = self.page(page_id)?.lines;
        // Undo goes back to this line. It is the first that changes, or the last of the table before it.
        let changed = now.iter().zip(lines).take_while(|(a, b)| a == b).count().min(now.len().saturating_sub(1));
        let in_table = |i: usize| now.get(i).is_some_and(|l| cell_of(l).is_some());
        let first = if changed > 0 && !in_table(changed) && in_table(changed - 1) { changed - 1 } else { changed };
        let first = now.get(first).map(|l| l.id);
        let tx = self.db.transaction()?;
        replace_lines(&tx, page_id, first)?;
        for (k, l) in lines.iter().enumerate() {
            if l.id == 0 {
                insert_line(&tx, page_id, k, l)?;
                continue;
            }
            let cell = l.cell.map(|c| serde_json::to_string(&c)).transpose()?;
            tx.execute(
                "UPDATE line SET position = ?3, role = ?4, starts_paragraph = ?5, cell = ?6 WHERE id = ?1 AND page_id = ?2",
                params![l.id, page_id, k as i64, l.role.as_str(), l.starts_paragraph, cell],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Changes how lines look, in one step that undo takes back whole.
    pub fn format_lines(&mut self, ids: &[i64], format: Format) -> Result<()> {
        let tx = self.db.transaction()?;
        let batch: i64 = tx.query_row("SELECT COALESCE(MAX(id), 0) + 1 FROM edit", [], |r| r.get(0))?;
        for id in ids {
            tx.execute(
                "INSERT INTO edit (line_id, old_text, old_reviewed, batch, old_format)
                 SELECT id, text, reviewed, ?2, json_array(role, starts_paragraph, align, bold) FROM line WHERE id = ?1",
                params![id, batch],
            )?;
            match format {
                Format::Role(role) => {
                    tx.execute("UPDATE line SET role = ?2 WHERE id = ?1", params![id, role.as_str()])?
                }
                Format::Align(align) => {
                    tx.execute("UPDATE line SET align = ?2 WHERE id = ?1", params![id, align.map(Align::as_str)])?
                }
                Format::Bold(bold) => tx.execute("UPDATE line SET bold = ?2 WHERE id = ?1", params![id, bold])?,
                Format::Starts(starts) => {
                    tx.execute("UPDATE line SET starts_paragraph = ?2 WHERE id = ?1", params![id, starts])?
                }
            };
        }
        if format == Format::Role(Role::Verse) {
            let lines = ids
                .iter()
                .map(|id| {
                    tx.query_row("SELECT x0, y0, x1, y1 FROM line WHERE id = ?1", [id], |r| {
                        Ok(Line::new(BBox::new(r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?), ""))
                    })
                })
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for (id, starts) in ids.iter().zip(verse_starts(&lines)) {
                tx.execute("UPDATE line SET starts_paragraph = ?2 WHERE id = ?1", params![id, starts])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Puts another picture, a JPEG, in the place of one on a page, or with `None` the page's own again.
    pub fn set_picture(&mut self, line_id: i64, new: Option<&NewPage>) -> Result<()> {
        let tx = self.db.transaction()?;
        tx.execute(
            "INSERT INTO edit (line_id, old_text, old_reviewed, old_format)
             SELECT id, text, reviewed,
                    json_array(role, starts_paragraph, align, bold, NULL, NULL, NULL, COALESCE(better, 0))
             FROM line WHERE id = ?1",
            [line_id],
        )?;
        let better = match new {
            Some(new) => {
                tx.execute(
                    "INSERT INTO picture (width, height, image) VALUES (?1, ?2, ?3)",
                    params![new.width, new.height, new.image],
                )?;
                Some(tx.last_insert_rowid())
            }
            None => None,
        };
        tx.execute("UPDATE line SET better = ?2 WHERE id = ?1", params![line_id, better])?;
        tx.commit()?;
        Ok(())
    }

    /// A picture that was put in the place of one on a page.
    pub fn picture(&self, id: i64) -> Result<Vec<u8>> {
        Ok(self.db.query_row("SELECT image FROM picture WHERE id = ?1", [id], |r| r.get(0))?)
    }

    /// Takes back the latest change and returns the first line it was on.
    pub fn undo(&mut self) -> Result<Option<i64>> {
        let tx = self.db.transaction()?;
        let last: Option<(i64, Option<i64>)> = tx
            .query_row("SELECT id, batch FROM edit ORDER BY id DESC LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        let Some((edit, batch)) = last else { return Ok(None) };
        let first = batch.unwrap_or(edit);
        // Newest first, so a line changed twice ends as it was before both.
        let edits = tx
            .prepare("SELECT line_id, old_text, old_reviewed, old_format, old_page FROM edit WHERE id >= ?1 ORDER BY id DESC")?
            .query_map([first], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
            .collect::<rusqlite::Result<Vec<(i64, String, bool, Option<String>, Option<String>)>>>()?;
        for (line, text, reviewed, format, page) in &edits {
            if let Some(page) = page {
                tx.execute(
                    "UPDATE line SET position = -1 WHERE page_id = (SELECT page_id FROM line WHERE id = ?1)",
                    [line],
                )?;
                tx.execute(
                    "UPDATE line SET position = old.value ->> 1, role = old.value ->> 2,
                         starts_paragraph = old.value ->> 3, cell = old.value ->> 4
                     FROM json_each(?1) AS old WHERE line.id = old.value ->> 0",
                    [page],
                )?;
            }
            tx.execute("UPDATE line SET text = ?2, reviewed = ?3 WHERE id = ?1", params![line, text, reviewed])?;
            if let Some(format) = format {
                tx.execute(
                    "UPDATE line SET role = ?2 ->> 0, starts_paragraph = ?2 ->> 1, align = ?2 ->> 2, bold = ?2 ->> 3,
                     doubts = COALESCE(?2 ->> 4, doubts), confidence = COALESCE(?2 ->> 5, confidence),
                     vowelled = COALESCE(?2 ->> 6, vowelled), better = NULLIF(COALESCE(?2 ->> 7, better), 0)
                     WHERE id = ?1",
                    params![line, format],
                )?;
            }
        }
        tx.execute("DELETE FROM edit WHERE id >= ?1", [first])?;
        tx.commit()?;
        Ok(edits.last().map(|e| e.0))
    }
}

/// Brings a book made by an earlier version up to date. Two windows may try this at once.
fn upgrade(db: &mut Connection) -> Result<()> {
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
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
    tx.pragma_update(None, "user_version", FORMAT)?;
    Ok(tx.commit()?)
}

/// Takes the lines of a page out of use, and keeps their arrangement for undo, which goes back to line `first`.
fn replace_lines(db: &Connection, page_id: i64, first: Option<i64>) -> Result<()> {
    let before: Option<String> = db.query_row(
        "SELECT json_group_array(json_array(id, position, role, starts_paragraph, cell)) FROM line WHERE page_id = ?1",
        [page_id],
        |r| r.get(0),
    )?;
    db.execute(
        "INSERT INTO edit (line_id, old_text, old_reviewed, old_page)
         SELECT id, text, reviewed, ?2 FROM line WHERE id = ?1",
        params![first, before],
    )?;
    db.execute("UPDATE line SET position = -1 WHERE page_id = ?1", [page_id])?;
    Ok(())
}

fn insert_line(db: &Connection, page_id: i64, position: usize, l: &Line) -> Result<()> {
    db.execute(
        "INSERT INTO line (page_id, position, x0, y0, x1, y1, ocr_text, text, confidence, role, starts_paragraph,
                           reviewed, doubts, align, bold, cell, guesses, vowelled)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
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
        ],
    )?;
    Ok(())
}

fn prepare(db: &Connection) -> Result<()> {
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
        assert_eq!(p.undo().unwrap(), Some(ids[2]));
        assert_eq!(p.undo().unwrap(), Some(ids[2]));
        assert_eq!(p.undo().unwrap(), Some(ids[0]));
        assert_eq!(p.page(page).unwrap().lines[1].text, "بب");
        assert_eq!(p.undo().unwrap(), Some(ids[1]));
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
        assert_eq!(p.undo().unwrap(), Some(new.id));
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
        assert_eq!(p.undo().unwrap(), Some(states[3][1].id));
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
        assert_eq!(p.undo().unwrap(), Some(id));
        assert_eq!(p.page(page).unwrap().lines[0].text, "قال الشاعر");
        assert_eq!(p.undo().unwrap(), Some(id));
        let l = p.page(page).unwrap().lines[0].clone();
        assert_eq!((l.text.as_str(), l.reviewed), ("قال الشاعز", false));
        assert_eq!(p.undo().unwrap(), None);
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
        assert_eq!(p.undo().unwrap(), None);
        let id = p.page(page).unwrap().lines[0].id;
        p.edit_line(id, "تصحيح").unwrap();
        p.set_page_result(page, "test", &[line("جديد")]).unwrap();
        assert_eq!(texts(&p), ["جديد"]);
        assert_eq!(p.undo().unwrap(), Some(id));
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
    }

    #[test]
    fn a_better_picture_can_be_taken_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Project::create(&dir.path().join("a.alif"), "t").unwrap();
        let page = p.add_page(b"1", 1, 1, Reader::Offline).unwrap();
        p.set_page_result(page, "test", &[Line { role: Role::Figure, ..line("") }]).unwrap();
        let id = p.page(page).unwrap().lines[0].id;
        let better = |p: &Project| p.page(page).unwrap().lines[0].better;
        let new = |image: &[u8], width| NewPage { image: image.into(), width, height: 3, error: None, printed: vec![] };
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

    #[test]
    fn a_book_from_the_first_version_still_opens() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.alif");
        let mut p = Project::create(&path, "t").unwrap();
        let page = p.add_page(b"1", 1, 1, Reader::Offline).unwrap();
        p.set_page_result(page, "test", &[line("أ")]).unwrap();
        p.add_page(b"2", 1, 1, Reader::Lens).unwrap();
        p.db.execute_batch(
            "ALTER TABLE line DROP COLUMN doubts; ALTER TABLE line DROP COLUMN guesses; ALTER TABLE line DROP COLUMN vowelled; ALTER TABLE line DROP COLUMN better; DROP TABLE picture; ALTER TABLE page DROP COLUMN wanted;
             ALTER TABLE page DROP COLUMN printed;
             ALTER TABLE line DROP COLUMN align; ALTER TABLE line DROP COLUMN bold;
             ALTER TABLE line DROP COLUMN cell; ALTER TABLE edit DROP COLUMN old_page;
             ALTER TABLE edit DROP COLUMN old_format; ALTER TABLE edit DROP COLUMN batch; PRAGMA user_version = 1;",
        )
        .unwrap();
        drop(p);
        for _ in 0..2 {
            let p = Project::open(&path).unwrap();
            let l = p.page(page).unwrap().lines[0].clone();
            assert_eq!((l.text.as_str(), l.doubts), ("أ", vec![]));
            let wanted: Vec<_> = p.pages().unwrap().into_iter().map(|p| p.wanted).collect();
            assert_eq!(wanted, [None, Some(Reader::Offline)]);
        }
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
            "ALTER TABLE page DROP COLUMN wanted; ALTER TABLE line DROP COLUMN doubts; PRAGMA user_version = 1",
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
