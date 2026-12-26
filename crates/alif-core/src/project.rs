//! A book is one SQLite file. Every edit is saved at once, the original OCR text is kept, and
//! undo survives closing the app.

use crate::{BBox, Line, Page, Role};
use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::path::Path;

/// 2 added `line.doubts`, 3 added `page.wanted`.
const FORMAT: i64 = 3;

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
    wanted TEXT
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
    reviewed INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX line_page ON line(page_id, position);
CREATE TABLE edit (
    id INTEGER PRIMARY KEY,
    line_id INTEGER NOT NULL REFERENCES line(id) ON DELETE CASCADE,
    old_text TEXT NOT NULL,
    old_reviewed INTEGER NOT NULL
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

/// How a page is to be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reader {
    /// The built-in models, on this computer.
    Offline,
    /// Google Lens. The page picture is sent to Google.
    Lens,
}

impl Reader {
    fn as_str(self) -> &'static str {
        match self {
            Reader::Offline => "offline",
            Reader::Lens => "lens",
        }
    }

    /// A reader this version does not know falls back to the one that sends nothing anywhere.
    fn parse(s: &str) -> Reader {
        if s == "lens" {
            Reader::Lens
        } else {
            Reader::Offline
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

    /// Asks for a page to be read, again if it was read before. Its text stays until then.
    pub fn want(&mut self, page_id: i64, reader: Reader) -> Result<()> {
        self.db.execute("UPDATE page SET wanted = ?2 WHERE id = ?1", params![page_id, reader.as_str()])?;
        Ok(())
    }

    /// Gives up on Google for the waiting pages: unread ones are read offline, others stay as they are.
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
                    (SELECT COALESCE(SUM(json_array_length(doubts)), 0) FROM line WHERE page_id = page.id AND reviewed = 0)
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

    /// Stores what an engine read, replacing the page's earlier lines in one step.
    pub fn set_page_result(&mut self, page_id: i64, engine: &str, lines: &[Line]) -> Result<()> {
        let tx = self.db.transaction()?;
        tx.execute("DELETE FROM line WHERE page_id = ?1", [page_id])?;
        for (k, l) in lines.iter().enumerate() {
            tx.execute(
                "INSERT INTO line (page_id, position, x0, y0, x1, y1, ocr_text, text, confidence, role, starts_paragraph, reviewed, doubts)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    page_id, k as i64, l.bbox.x0, l.bbox.y0, l.bbox.x1, l.bbox.y1, l.ocr_text, l.text,
                    l.confidence, l.role.as_str(), l.starts_paragraph, l.reviewed,
                    serde_json::to_string(&l.doubts)?
                ],
            )?;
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
            "SELECT id, x0, y0, x1, y1, ocr_text, text, confidence, role, starts_paragraph, reviewed, doubts
             FROM line WHERE page_id = ?1 ORDER BY position",
        )?;
        let lines = q
            .query_map([page_id], |r| {
                let role: String = r.get(8)?;
                let doubts: String = r.get(11)?;
                Ok(Line {
                    id: r.get(0)?,
                    bbox: BBox::new(r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?),
                    ocr_text: r.get(5)?,
                    text: r.get(6)?,
                    confidence: r.get(7)?,
                    doubts: serde_json::from_str(&doubts).unwrap_or_default(),
                    role: Role::parse(&role).unwrap_or(Role::Body),
                    starts_paragraph: r.get(9)?,
                    reviewed: r.get(10)?,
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

    /// Takes back the latest edit and returns the line it belonged to.
    pub fn undo(&mut self) -> Result<Option<i64>> {
        let tx = self.db.transaction()?;
        let last: Option<(i64, i64, String, bool)> = tx
            .query_row("SELECT id, line_id, old_text, old_reviewed FROM edit ORDER BY id DESC LIMIT 1", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .optional()?;
        let Some((edit, line, text, reviewed)) = last else { return Ok(None) };
        tx.execute("UPDATE line SET text = ?2, reviewed = ?3 WHERE id = ?1", params![line, text, reviewed])?;
        tx.execute("DELETE FROM edit WHERE id = ?1", [edit])?;
        tx.commit()?;
        Ok(Some(line))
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
    tx.pragma_update(None, "user_version", FORMAT)?;
    Ok(tx.commit()?)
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
            id: 0,
            bbox: BBox::new(1., 2., 30., 14.),
            ocr_text: text.into(),
            text: text.into(),
            confidence: 0.9,
            doubts: Vec::new(),
            role: Role::Footnote,
            starts_paragraph: true,
            reviewed: false,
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
    fn a_book_from_the_first_version_still_opens() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.alif");
        let mut p = Project::create(&path, "t").unwrap();
        let page = p.add_page(b"1", 1, 1, Reader::Offline).unwrap();
        p.set_page_result(page, "test", &[line("أ")]).unwrap();
        p.add_page(b"2", 1, 1, Reader::Lens).unwrap();
        p.db.execute_batch(
            "ALTER TABLE line DROP COLUMN doubts; ALTER TABLE page DROP COLUMN wanted; PRAGMA user_version = 1;",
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
