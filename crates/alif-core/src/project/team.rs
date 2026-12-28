//! A book that several people work on. Each has a whole copy; a keeper somewhere holds the one that counts and tells
//! who has which page. This file knows what to hand in, how to take in what others did, and that nobody changes a
//! page that is not theirs. It knows nothing about the keeper and the way to it.

use super::{arrange, insert_line_as, NewPage, Project, Reader, TOUCHED};
use crate::{Line, Shape};
use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;

/// `team_page` has an entry for every page of a shared book and is empty for all others. `dirty` is 1 when the page
/// was changed here since it was handed in last, and 2 while it is being handed in. `mine` tells until when this
/// person has the page. `blank` pages have no picture yet, because the person has not given the file.
pub(super) const TEAM: &str = "
CREATE TABLE team_page (
    page_id INTEGER PRIMARY KEY,
    version INTEGER NOT NULL DEFAULT 0,
    dirty INTEGER NOT NULL DEFAULT 0,
    waiting TEXT,
    mine INTEGER NOT NULL DEFAULT 0,
    blank INTEGER NOT NULL DEFAULT 0,
    head TEXT
);
CREATE TABLE late (
    id INTEGER PRIMARY KEY,
    page_id INTEGER NOT NULL,
    at INTEGER NOT NULL,
    content TEXT NOT NULL
);
CREATE TRIGGER team_line_new AFTER INSERT ON line
    BEGIN UPDATE team_page SET dirty = 1 WHERE page_id = new.page_id; END;
CREATE TRIGGER team_line_changed AFTER UPDATE ON line
    BEGIN UPDATE team_page SET dirty = 1 WHERE page_id = new.page_id; END;
CREATE TRIGGER team_line_gone AFTER DELETE ON line
    BEGIN UPDATE team_page SET dirty = 1 WHERE page_id = old.page_id; END;
CREATE TRIGGER team_page_changed AFTER UPDATE OF width, height, engine, error, done, settled, shape, source ON page
    WHEN old.engine IS NOT new.engine OR old.error IS NOT new.error OR old.done <> new.done
        OR old.settled <> new.settled OR old.shape <> new.shape OR old.source IS NOT new.source
        OR old.width <> new.width OR old.height <> new.height
    BEGIN UPDATE team_page SET dirty = 1 WHERE page_id = new.id; END;
CREATE TRIGGER team_page_new AFTER INSERT ON page WHEN EXISTS (SELECT 1 FROM meta WHERE key = 'team')
    BEGIN INSERT OR IGNORE INTO team_page (page_id, dirty) VALUES (new.id, 1); END;
";

/// The number of the person in the team, in books that are shared.
const TEAM_NOTE: &str = "team";
/// The number of the last thing this person made.
const LAST: &str = "team_last";

/// The leader's number.
const LEADER: u32 = 0;

/// Pages that somebody else has, or that were not asked for yet.
#[derive(Debug, Clone, PartialEq)]
pub struct NotHeld(pub Vec<i64>);

impl std::fmt::Display for NotHeld {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "someone else is working on this page")
    }
}

impl std::error::Error for NotHeld {}

/// Where a page comes from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Source {
    /// The SHA-256 of the file.
    pub file: String,
    /// Its name, to ask for it.
    pub name: String,
    /// The page in it, from 0.
    pub page: usize,
}

/// A page as the team sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct Shared {
    /// The version it was made from.
    pub version: u64,
    pub place: Value,
    pub text: Value,
    pub waiting: Option<String>,
    pub done: bool,
}

/// What a person did to a page after somebody else got it.
#[derive(Debug, Clone, Serialize)]
pub struct Late {
    pub id: i64,
    pub page: i64,
    /// Milliseconds since 1970.
    pub at: i64,
}

/// A page without a picture, and how to make it.
#[derive(Debug, Clone, PartialEq)]
pub struct Blank {
    pub page: i64,
    pub source: Source,
    pub shape: Shape,
}

#[derive(Serialize, Deserialize)]
struct SharedLine {
    #[serde(flatten)]
    line: Line,
    touched: i64,
}

pub fn now() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |t| t.as_millis() as i64)
}

/// The number of this person in the team, if the book has one.
fn me(db: &Connection) -> Result<Option<u32>> {
    let query = "SELECT CAST(value AS INTEGER) FROM meta WHERE key = ?1";
    Ok(db.query_row(query, [TEAM_NOTE], |r| r.get(0)).optional()?)
}

/// A number for something new that nobody else in the team can give, or `None` where the file can choose.
pub(super) fn next_number(db: &Connection) -> Result<Option<i64>> {
    let query = "UPDATE meta SET value = CAST(value AS INTEGER) + 1 WHERE key = ?1 RETURNING CAST(value AS INTEGER)";
    Ok(db.query_row(query, [LAST], |r| r.get(0)).optional()?)
}

/// Stops a change to pages that this person does not have, and to the pages as sheets by anybody but the leader.
pub(super) fn check(
    db: &Connection,
    lines: &[(i64, Option<String>, String)],
    pages: &[(i64, Option<String>, String)],
) -> Result<()> {
    let Some(me) = me(db)? else { return Ok(()) };
    let mut touched = BTreeSet::new();
    for (id, old, new) in pages {
        let Some(old) = old else { continue };
        let (old, new): (Vec<Value>, Vec<Value>) = (serde_json::from_str(old)?, serde_json::from_str(new)?);
        let differs = |k: usize| old.get(k) != new.get(k);
        // See `PAGE_STATE`: the third is the place in the book, the fourth the shape.
        if me != LEADER && (differs(2) || differs(3)) {
            bail!("only the leader can change the pages of a shared book");
        }
        if (0..old.len()).any(|k| k != 2 && differs(k)) {
            touched.insert(*id);
        }
    }
    let ids: Vec<i64> = lines.iter().map(|l| l.0).collect();
    let query = "SELECT DISTINCT page_id FROM line WHERE id IN (SELECT value FROM json_each(?1))";
    let mut of = db.prepare(query)?;
    let of = of.query_map([serde_json::to_string(&ids)?], |r| r.get(0))?.collect::<rusqlite::Result<Vec<i64>>>()?;
    touched.extend(of);
    check_held(db, &touched.into_iter().collect::<Vec<_>>())
}

pub(super) fn check_held(db: &Connection, pages: &[i64]) -> Result<()> {
    let query = "SELECT page_id FROM team_page WHERE mine <= ?2 AND version > 0
                 AND page_id IN (SELECT value FROM json_each(?1))";
    let mut q = db.prepare(query)?;
    let missing = q.query_map(params![serde_json::to_string(pages)?, now()], |r| r.get(0))?;
    let missing = missing.collect::<rusqlite::Result<Vec<i64>>>()?;
    if missing.is_empty() {
        Ok(())
    } else {
        Err(NotHeld(missing).into())
    }
}

/// Whether this person may not lead the shared book.
pub(super) fn is_guest(db: &Connection) -> Result<bool> {
    Ok(me(db)?.is_some_and(|me| me != LEADER))
}

/// Forgets every step of this person on a page, as it is another one now.
fn forget_steps(db: &Connection, page: i64) -> Result<()> {
    db.execute(
        "UPDATE step SET
             lines = (SELECT json_group_array(json(value)) FROM json_each(step.lines)
                      WHERE value ->> 0 NOT IN (SELECT id FROM line WHERE page_id = ?1)),
             pages = (SELECT json_group_array(json(value)) FROM json_each(step.pages) WHERE value ->> 0 <> ?1)
         WHERE EXISTS (SELECT 1 FROM json_each(step.pages) WHERE value ->> 0 = ?1)
            OR EXISTS (SELECT 1 FROM json_each(step.lines)
                       WHERE value ->> 0 IN (SELECT id FROM line WHERE page_id = ?1))",
        [page],
    )?;
    db.execute("DELETE FROM step WHERE lines = '[]' AND pages = '[]'", [])?;
    Ok(())
}

impl Project {
    /// The number of this person in the team the book is shared with.
    pub fn team(&self) -> Result<Option<u32>> {
        let format: i64 = self.db.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if format < 13 {
            return Ok(None);
        }
        me(&self.db)
    }

    /// Makes this book one that several people work on. `me` is 0 for the leader.
    pub fn start_team(&mut self, me: u32) -> Result<()> {
        let tx = self.db.transaction()?;
        let first = i64::from(me) << 32;
        tx.execute(
            "INSERT OR REPLACE INTO meta VALUES (?1, ?2), (?3, MAX(?4,
                 COALESCE((SELECT MAX(id) FROM line WHERE id BETWEEN ?4 AND ?5), 0),
                 COALESCE((SELECT MAX(id) FROM picture WHERE id BETWEEN ?4 AND ?5), 0),
                 COALESCE((SELECT CAST(value AS INTEGER) FROM meta WHERE key = ?3 AND CAST(value AS INTEGER) BETWEEN ?4 AND ?5), 0)))",
            params![TEAM_NOTE, me.to_string(), LAST, first, first + u32::MAX as i64],
        )?;
        tx.execute("INSERT OR REPLACE INTO team_page (page_id, dirty, waiting) SELECT id, 1, wanted FROM page", [])?;
        // From here on the keeper hands out the pages to be read.
        tx.execute("UPDATE page SET wanted = NULL", [])?;
        Ok(tx.commit()?)
    }

    /// Makes it a book of one person again.
    pub fn end_team(&mut self) -> Result<()> {
        let tx = self.db.transaction()?;
        tx.execute(
            "UPDATE page SET wanted = COALESCE(wanted, (SELECT waiting FROM team_page WHERE page_id = page.id AND NOT blank))",
            [],
        )?;
        tx.execute("DELETE FROM team_page", [])?;
        tx.execute("DELETE FROM meta WHERE key IN (?1, ?2)", [TEAM_NOTE, LAST])?;
        Ok(tx.commit()?)
    }

    /// The pages that were changed here since they were handed in last. Those whose picture is still to be made
    /// come later, as making it can tell more about them.
    pub fn unsent(&self) -> Result<Vec<i64>> {
        let query = "SELECT page_id FROM team_page JOIN page ON page.id = page_id WHERE dirty > 0 AND NOT stale";
        let mut q = self.db.prepare(query)?;
        let ids = q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(ids)
    }

    /// A page to be handed in. What is changed from here on makes it unsent again.
    pub fn hand_in(&mut self, page: i64) -> Result<Shared> {
        let tx = self.db.transaction()?;
        tx.execute("UPDATE team_page SET dirty = 2 WHERE page_id = ?1", [page])?;
        let shared = shared(&tx, page)?;
        tx.commit()?;
        Ok(shared)
    }

    /// Notes that the keeper has a page now as it was when it was handed in.
    pub fn handed_in(&mut self, page: i64, version: u64) -> Result<()> {
        self.db.execute(
            "UPDATE team_page SET version = ?2, dirty = CASE dirty WHEN 2 THEN 0 ELSE dirty END
             WHERE page_id = ?1",
            params![page, version as i64],
        )?;
        Ok(())
    }

    /// Keeps what is known about who has a page. `mine` is until when it is this person's, or 0. Tells whether
    /// the page is found right now and was not before, or the other way round.
    pub fn set_head(&mut self, page: i64, head: &str, mine: i64, done: bool) -> Result<bool> {
        let mut changed = false;
        let tx = self.db.transaction()?;
        tx.execute("UPDATE team_page SET head = ?2, mine = ?3 WHERE page_id = ?1", params![page, head, mine])?;
        let dirty = "SELECT dirty FROM team_page WHERE page_id = ?1";
        // While something is on its way, the mark of this person may be newer.
        if tx.query_row(dirty, [page], |r| r.get::<_, i64>(0)).optional()? == Some(0) {
            changed = tx.execute("UPDATE page SET done = ?2 WHERE id = ?1 AND done <> ?2", params![page, done])? > 0;
            tx.execute("UPDATE team_page SET dirty = 0 WHERE page_id = ?1", [page])?;
        }
        tx.commit()?;
        Ok(changed)
    }

    /// What was kept with [`Project::set_head`], and the version of the text this copy has, for every page.
    pub fn heads(&self) -> Result<Vec<(i64, u64, Option<String>)>> {
        let mut q = self.db.prepare("SELECT page_id, version, head FROM team_page")?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64, r.get(2)?)))?;
        let rows = rows.collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    /// The pictures put in by people that a page needs and this copy does not have.
    pub fn missing_pictures(&self, text: &Value) -> Result<Vec<i64>> {
        let mut missing = Vec::new();
        for line in text["lines"].as_array().into_iter().flatten() {
            if let Some(id) = line["better"]["id"].as_i64() {
                let query = "SELECT EXISTS (SELECT 1 FROM picture WHERE id = ?1)";
                if !self.db.query_row(query, [id], |r| r.get::<_, bool>(0))? {
                    missing.push(id);
                }
            }
        }
        Ok(missing)
    }

    pub fn add_picture(&mut self, id: i64, width: u32, height: u32, image: &[u8]) -> Result<()> {
        let query = "INSERT OR IGNORE INTO picture (id, width, height, image) VALUES (?1, ?2, ?3, ?4)";
        self.db.execute(query, params![id, width, height, image])?;
        Ok(())
    }

    /// Takes in a page as the keeper has it. What was changed here and not handed in is kept aside, if it says
    /// anything else. Undo does not reach back before this.
    pub fn take_in(
        &mut self,
        page: i64,
        version: u64,
        place: &Value,
        text: &Value,
        waiting: Option<&str>,
    ) -> Result<()> {
        let tx = self.db.transaction()?;
        let there: bool = tx.query_row("SELECT EXISTS (SELECT 1 FROM page WHERE id = ?1)", [page], |r| r.get(0))?;
        if there {
            let dirty: i64 = tx
                .query_row("SELECT dirty FROM team_page WHERE page_id = ?1", [page], |r| r.get(0))
                .optional()?
                .unwrap_or(0);
            if dirty > 0 {
                let mine = shared(&tx, page)?;
                if mine.text != *text {
                    keep_late(&tx, page, &mine.text)?;
                }
            }
        } else {
            tx.execute("INSERT INTO page (id, position, width, height, image) VALUES (?1, -?1, 1, 1, X'')", [page])?;
            tx.execute("UPDATE team_page SET blank = 1 WHERE page_id = ?1", [page])?;
        }
        put_place(&tx, page, place)?;
        forget_steps(&tx, page)?;
        tx.execute("DELETE FROM line WHERE page_id = ?1", [page])?;
        put_lines(&tx, page, text)?;
        tx.execute(
            "UPDATE page SET engine = ?2, error = ?3, settled = ?4 WHERE id = ?1",
            params![page, text["engine"].as_str(), text["error"].as_str(), text["settled"].to_string()],
        )?;
        tx.execute(
            "UPDATE team_page SET version = ?2, dirty = 0, waiting = ?3 WHERE page_id = ?1",
            params![page, version as i64, waiting],
        )?;
        Ok(tx.commit()?)
    }

    /// The pages of the book in the leader's order.
    pub fn take_order(&mut self, title: &str, order: &[i64]) -> Result<()> {
        let tx = self.db.transaction()?;
        tx.execute("UPDATE meta SET value = ?1 WHERE key = 'title' AND value <> ?1", [title])?;
        let there: Vec<i64> = {
            let mut q = tx.prepare("SELECT id FROM page")?;
            let ids = q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            ids
        };
        let wanted: Vec<i64> = order.iter().copied().filter(|p| there.contains(p)).collect();
        if arrange::order(&tx)? != wanted {
            arrange::write_order(&tx, &wanted)?;
        }
        Ok(tx.commit()?)
    }

    /// Has this computer read a page that the keeper gave to it.
    pub fn read_for_team(&mut self, page: i64) -> Result<()> {
        self.db.execute(
            "UPDATE page SET wanted = (SELECT waiting FROM team_page WHERE page_id = page.id AND NOT blank) WHERE id = ?1",
            [page],
        )?;
        Ok(())
    }

    /// How many pages wait for any computer of the team.
    pub fn waiting_in_team(&self) -> Result<u32> {
        let query =
            "SELECT COUNT(*) FROM team_page JOIN page ON page.id = page_id WHERE waiting IS NOT NULL AND position >= 0";
        Ok(self.db.query_row(query, [], |r| r.get(0))?)
    }

    /// Lets go of a page that was to be read here, because it went to somebody else.
    pub fn unwant(&mut self, page: i64) -> Result<()> {
        self.db.execute("UPDATE page SET wanted = NULL WHERE id = ?1", [page])?;
        Ok(())
    }

    // ---- the files the pages come from

    pub fn source(&self, page: i64) -> Result<Option<Source>> {
        let source: Option<String> =
            self.db.query_row("SELECT source FROM page WHERE id = ?1", [page], |r| r.get(0))?;
        Ok(source.map(|s| serde_json::from_str(&s)).transpose()?)
    }

    /// Says where a page and the others of its scan come from.
    pub fn set_source(&mut self, page: i64, source: &Source) -> Result<()> {
        self.db.execute(
            "UPDATE page SET source = ?2 WHERE id = ?1 OR scan = (SELECT scan FROM page WHERE id = ?1)",
            params![page, serde_json::to_string(source)?],
        )?;
        Ok(())
    }

    /// Makes the pages as they are in books from before their files were noted. For tests.
    #[doc(hidden)]
    pub fn forget_sources(&mut self) -> Result<()> {
        self.db.execute("UPDATE page SET source = NULL", [])?;
        Ok(())
    }

    /// One page of every scan whose file is not known, in the order they came into the book.
    pub fn without_source(&self) -> Result<Vec<i64>> {
        let query = "SELECT MIN(id) FROM page WHERE source IS NULL AND error IS NULL
                     AND id NOT IN (SELECT page_id FROM team_page WHERE blank) GROUP BY COALESCE(scan, -id) ORDER BY 1";
        let mut q = self.db.prepare(query)?;
        let ids = q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(ids)
    }

    /// The pages that have no picture yet.
    pub fn blanks(&self) -> Result<Vec<Blank>> {
        let mut q = self.db.prepare(
            "SELECT id, source, shape FROM page JOIN team_page ON page_id = id WHERE blank AND source IS NOT NULL ORDER BY id",
        )?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?;
        rows.map(|row| {
            let (page, source, shape) = row?;
            Ok(Blank { page, source: serde_json::from_str(&source)?, shape: Shape::parse(&shape) })
        })
        .collect()
    }

    /// Gives pages of one scan their pictures. Their size stays as the leader has it, as the text stands by it.
    pub fn fill(&mut self, scan: Option<&NewPage>, pages: &[(i64, NewPage)]) -> Result<()> {
        let tx = self.db.transaction()?;
        let scan = scan.map(|s| arrange::keep_scan(&tx, s)).transpose()?;
        for (id, new) in pages {
            let printed = (!new.printed.is_empty()).then(|| serde_json::to_string(&new.printed)).transpose()?;
            tx.execute(
                "UPDATE page SET image = ?2, scan = ?3, printed = ?4, thumb = NULL, stale = 0 WHERE id = ?1",
                params![id, new.image, scan, printed],
            )?;
            tx.execute("UPDATE team_page SET blank = 0 WHERE page_id = ?1", [id])?;
        }
        Ok(tx.commit()?)
    }

    // ---- work that came too late

    pub fn late(&self) -> Result<Vec<Late>> {
        let mut q = self.db.prepare("SELECT id, page_id, at FROM late ORDER BY id")?;
        let rows = q.query_map([], |r| Ok(Late { id: r.get(0)?, page: r.get(1)?, at: r.get(2)? }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The lines of a page as this person had them.
    pub fn late_lines(&self, id: i64) -> Result<(i64, Vec<Line>)> {
        let query = "SELECT page_id, content FROM late WHERE id = ?1";
        let found = self.db.query_row(query, [id], |r| Ok((r.get(0)?, r.get::<_, String>(1)?))).optional()?;
        let (page, text) = found.context("this was settled already")?;
        Ok((page, lines_of(&serde_json::from_str(&text)?)?.into_iter().map(|l| l.line).collect()))
    }

    pub fn drop_late(&mut self, id: i64) -> Result<()> {
        self.db.execute("DELETE FROM late WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Puts lines from another time or person in the place of those on a page, in one step that undo takes back.
    pub fn put_text(&mut self, page: i64, lines: &[Line]) -> Result<()> {
        // They may be on the page still, so they come as new ones.
        let new: Vec<Line> = lines.iter().map(|l| Line { id: 0, ..l.clone() }).collect();
        self.arrange_lines(page, &new)
    }
}

/// The lines in the text of a shared page.
pub fn lines_in(text: &Value) -> Result<Vec<Line>> {
    Ok(lines_of(text)?.into_iter().map(|l| l.line).collect())
}

fn lines_of(text: &Value) -> Result<Vec<SharedLine>> {
    Ok(serde_json::from_value(text["lines"].clone())?)
}

fn keep_late(db: &Connection, page: i64, text: &Value) -> Result<()> {
    db.execute("INSERT INTO late (page_id, at, content) VALUES (?1, ?2, ?3)", params![page, now(), text.to_string()])?;
    Ok(())
}

fn shared(db: &Connection, page: i64) -> Result<Shared> {
    let lines = super::lines_on(db, page)?;
    let mut q = db.prepare("SELECT touched FROM line WHERE page_id = ?1 AND position >= 0 ORDER BY position")?;
    let touched = q.query_map([page], |r| r.get(0))?.collect::<rusqlite::Result<Vec<i64>>>()?;
    let lines: Vec<SharedLine> =
        lines.into_iter().zip(touched).map(|(line, touched)| SharedLine { line, touched }).collect();
    let lines = serde_json::to_value(lines)?;
    let query = "SELECT version, waiting, done, engine, error, settled, source, shape, width, height, sideways
                 FROM page JOIN team_page ON page_id = id WHERE id = ?1";
    Ok(db.query_row(query, [page], |r| {
        let json = |k: usize| -> rusqlite::Result<Value> {
            let text: Option<String> = r.get(k)?;
            Ok(text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default())
        };
        let (engine, error): (Option<String>, Option<String>) = (r.get(3)?, r.get(4)?);
        let (width, height, sideways): (u32, u32, bool) = (r.get(8)?, r.get(9)?, r.get(10)?);
        Ok(Shared {
            version: r.get::<_, i64>(0)? as u64,
            waiting: r.get(1)?,
            done: r.get(2)?,
            text: json!({ "engine": engine, "error": error, "settled": json(5)?, "lines": lines }),
            place: json!({
                "source": json(6)?, "shape": json(7)?, "width": width, "height": height, "sideways": sideways
            }),
        })
    })?)
}

/// Gives a page the shape the leader chose. Its picture is made again where that changed.
fn put_place(db: &Connection, page: i64, place: &Value) -> Result<()> {
    let shape: Shape = serde_json::from_value(place["shape"].clone()).unwrap_or_default();
    let source = (!place["source"].is_null()).then(|| place["source"].to_string());
    let blank: bool = db.query_row("SELECT blank FROM team_page WHERE page_id = ?1", [page], |r| r.get(0))?;
    if blank {
        // The leader cut a scan in two whose picture is here already.
        let query =
            "SELECT id FROM page JOIN team_page ON page_id = id WHERE source = ?1 AND NOT blank AND id <> ?2 LIMIT 1";
        let twin: Option<i64> = db.query_row(query, params![source, page], |r| r.get(0)).optional()?;
        if let Some(twin) = twin {
            arrange::own_scan(db, twin)?;
            db.execute(
                "UPDATE page SET (image, scan, stale) = (SELECT image, scan, 1 FROM page WHERE id = ?2) WHERE id = ?1",
                [page, twin],
            )?;
            db.execute("UPDATE team_page SET blank = 0 WHERE page_id = ?1", [page])?;
        }
    } else if arrange::shape_of(db, page)? != shape {
        arrange::own_scan(db, page)?;
        db.execute("UPDATE page SET stale = 1, thumb = NULL WHERE id = ?1", [page])?;
    }
    db.execute(
        "UPDATE page SET shape = ?2, source = ?3, width = ?4, height = ?5, sideways = ?6 WHERE id = ?1",
        params![
            page,
            shape.text(),
            source,
            place["width"].as_u64().unwrap_or(1).max(1) as i64,
            place["height"].as_u64().unwrap_or(1).max(1) as i64,
            place["sideways"].as_bool().unwrap_or_default()
        ],
    )?;
    Ok(())
}

fn put_lines(db: &Connection, page: i64, text: &Value) -> Result<()> {
    for (k, SharedLine { line, touched }) in lines_of(text)?.iter().enumerate() {
        let query = "SELECT EXISTS (SELECT 1 FROM line WHERE id = ?1)";
        // A number can only be taken when a copy of the book went its own way.
        let id = if db.query_row(query, [line.id], |r| r.get(0))? { next_number(db)? } else { Some(line.id) };
        let id = insert_line_as(db, page, k, line, id)?;
        db.execute(
            "UPDATE line SET better = ?2, touched = ?3 WHERE id = ?1",
            params![id, line.better.map(|b| b.id), touched.clamp(&0, &(TOUCHED + 1))],
        )?;
    }
    Ok(())
}

/// The reader that a page added to a shared book waits for goes to the keeper, who hands it out.
pub(super) fn wait_in_team(db: &Connection, page: i64, reader: Reader) -> Result<()> {
    if me(db)?.is_some() {
        db.execute("UPDATE team_page SET waiting = ?2 WHERE page_id = ?1", params![page, reader.as_str()])?;
        db.execute("UPDATE page SET wanted = NULL WHERE id = ?1", [page])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BBox;

    fn line(text: &str) -> Line {
        Line::new(BBox::new(1., 2., 30., 14.), text)
    }

    fn source(page: usize) -> Source {
        Source { file: "abc".into(), name: "كتاب.pdf".into(), page }
    }

    fn picture(image: &[u8], shape: Shape) -> NewPage {
        NewPage { image: image.into(), width: 10, height: 20, error: None, printed: vec![], shape, sideways: false }
    }

    /// Hands the unsent pages of one copy straight to the other. Returns them.
    fn pass(from: &mut Project, to: &mut Project) -> Vec<i64> {
        let pages = from.unsent().unwrap();
        for &page in &pages {
            let s = from.hand_in(page).unwrap();
            let version = s.version + 1;
            to.take_in(page, version, &s.place, &s.text, s.waiting.as_deref()).unwrap();
            from.handed_in(page, version).unwrap();
        }
        pages
    }

    fn have(p: &mut Project, page: i64) {
        p.set_head(page, "{}", now() + 60_000, false).unwrap();
    }

    fn texts(p: &Project, page: i64) -> Vec<String> {
        p.page(page).unwrap().lines.into_iter().map(|l| l.text).collect()
    }

    /// The leader's book with one page read and one waiting, and the copy of the first reviewer.
    fn team() -> (tempfile::TempDir, Project, Project, Vec<i64>) {
        let dir = tempfile::tempdir().unwrap();
        let mut a = Project::create(&dir.path().join("a.alif"), "كتاب").unwrap();
        for k in 0..2 {
            let pages = [picture(&[k], Shape::default())];
            a.add_pages(&pages, None, Some(&source(k as usize)), Reader::Offline, "x", "y").unwrap();
        }
        let ids: Vec<i64> = a.pages().unwrap().iter().map(|p| p.id).collect();
        a.set_page_result(ids[0], "e", &[line("سطر"), Line { doubts: vec![0], ..line("ثان") }]).unwrap();
        a.start_team(0).unwrap();
        let mut b = Project::create(&dir.path().join("b.alif"), "").unwrap();
        b.start_team(1).unwrap();
        assert_eq!(pass(&mut a, &mut b), ids);
        b.take_order("كتاب", &ids).unwrap();
        (dir, a, b, ids)
    }

    #[test]
    fn a_copy_becomes_the_same_book_once_the_file_is_given() {
        let (_dir, a, mut b, ids) = team();
        assert_eq!(a.page(ids[0]).unwrap(), b.page(ids[0]).unwrap());
        assert_eq!((b.title().unwrap(), b.unsent().unwrap()), ("كتاب".into(), vec![]));
        let info = b.pages().unwrap();
        assert_eq!((info.len(), info[0].blank, info[1].waiting, info[1].wanted), (2, true, true, None));
        assert_eq!((info[0].width, info[0].height), (10, 20));
        let blanks = b.blanks().unwrap();
        assert_eq!((blanks.len(), &blanks[1].source), (2, &source(1)));
        // Without its picture, a page cannot be read here.
        b.read_for_team(ids[1]).unwrap();
        assert!(b.waits().unwrap().is_empty());
        b.fill(None, &[(ids[1], picture(b"p", Shape::default()))]).unwrap();
        assert_eq!((b.image(ids[1]).unwrap(), b.blanks().unwrap().len()), (b"p".to_vec(), 1));
        assert!(b.unsent().unwrap().is_empty());
        b.read_for_team(ids[1]).unwrap();
        assert_eq!(b.waits().unwrap(), [Reader::Offline]);
    }

    #[test]
    fn only_the_one_who_has_a_page_changes_it() {
        let (_dir, mut a, mut b, ids) = team();
        let id = b.page(ids[0]).unwrap().lines[0].id;
        let refused = |r: Result<()>| assert_eq!(r.unwrap_err().downcast::<NotHeld>().unwrap(), NotHeld(vec![ids[0]]));
        refused(b.edit_line(id, "x"));
        refused(b.set_done(ids[0], true));
        refused(b.want(ids[0], Reader::Offline));
        assert_eq!(texts(&b, ids[0])[0], "سطر");
        have(&mut b, ids[0]);
        b.edit_line(id, "سطر ب").unwrap();
        assert_eq!(pass(&mut b, &mut a), [ids[0]]);
        assert_eq!(texts(&a, ids[0]), ["سطر ب", "ثان"]);
        assert!(a.unsent().unwrap().is_empty());
        // The pages as sheets are the leader's, whoever has them.
        assert!(b.set_order(&[ids[1], ids[0]], &[]).unwrap_err().to_string().contains("only the leader"));
        assert!(b.set_shapes(&[(ids[0], Shape { whiten: true, ..Shape::default() })]).is_err());
        assert!(b.set_title("x").is_err());
        a.set_order(&[ids[1], ids[0]], &[]).unwrap();
        b.take_order("كتاب", &[ids[1], ids[0]]).unwrap();
        assert_eq!(b.pages().unwrap()[0].id, ids[1]);
    }

    #[test]
    fn undo_takes_back_only_what_this_person_did() {
        let (_dir, mut a, mut b, ids) = team();
        ids.iter().for_each(|&p| have(&mut a, p));
        have(&mut b, ids[0]);
        a.set_page_result(ids[1], "e", &[line("ثالث")]).unwrap();
        let (first, other) = (a.page(ids[0]).unwrap().lines[0].id, a.page(ids[1]).unwrap().lines[0].id);
        a.edit_line(other, "ألف").unwrap();
        a.edit_line(first, "باء").unwrap();
        pass(&mut a, &mut b);
        b.edit_line(first, "جيم").unwrap();
        pass(&mut b, &mut a);
        // The last step of the first person is on a page that somebody else changed since.
        assert_eq!(a.undo().unwrap().unwrap().page, ids[1]);
        assert_eq!((texts(&a, ids[0])[0].as_str(), texts(&a, ids[1])[0].as_str()), ("جيم", "ثالث"));
        assert_eq!(a.undo().unwrap(), None);
        b.undo().unwrap();
        assert_eq!(texts(&b, ids[0])[0], "باء");
    }

    #[test]
    fn new_lines_of_two_people_never_share_a_number() {
        let (_dir, mut a, mut b, ids) = team();
        ids.iter().for_each(|&p| {
            have(&mut a, p);
            have(&mut b, p)
        });
        let add = |p: &mut Project, page: i64| {
            let mut lines = p.page(page).unwrap().lines;
            lines.push(line("جديد"));
            p.arrange_lines(page, &lines).unwrap();
            p.page(page).unwrap().lines.last().unwrap().id
        };
        let (x, y) = (add(&mut a, ids[0]), add(&mut b, ids[1]));
        assert_eq!((x >> 32, y >> 32), (0, 1));
        let z = add(&mut b, ids[1]);
        assert_eq!(z, y + 1);
        pass(&mut a, &mut b);
        pass(&mut b, &mut a);
        for p in &ids {
            assert_eq!(a.page(*p).unwrap(), b.page(*p).unwrap());
        }
        // Not even after a number is free again.
        b.take_in(ids[1], 9, &json!({}), &json!({ "settled": [], "lines": [] }), None).unwrap();
        have(&mut b, ids[1]);
        assert_eq!(add(&mut b, ids[1]), z + 1);
    }

    #[test]
    fn late_work_is_kept_beside_what_others_did() {
        let (_dir, mut a, mut b, ids) = team();
        have(&mut a, ids[0]);
        have(&mut b, ids[0]);
        let id = b.page(ids[0]).unwrap().lines[0].id;
        a.edit_line(id, "ألف").unwrap();
        b.edit_line(id, "باء").unwrap();
        pass(&mut a, &mut b);
        assert_eq!((texts(&b, ids[0])[0].as_str(), b.unsent().unwrap().len()), ("ألف", 0));
        let late = b.late().unwrap();
        assert_eq!((late.len(), late[0].page), (1, ids[0]));
        let (page, lines) = b.late_lines(late[0].id).unwrap();
        assert_eq!((page, lines[0].text.as_str()), (ids[0], "باء"));
        b.put_text(page, &lines).unwrap();
        b.drop_late(late[0].id).unwrap();
        assert_eq!(texts(&b, ids[0]), ["باء", "ثان"]);
        b.undo().unwrap();
        assert_eq!(texts(&b, ids[0]), ["ألف", "ثان"]);
        // The same work done twice is no difference.
        pass(&mut b, &mut a);
        a.edit_line(a.page(ids[0]).unwrap().lines[0].id, "تاء").unwrap();
        b.edit_line(b.page(ids[0]).unwrap().lines[0].id, "تاء").unwrap();
        pass(&mut a, &mut b);
        assert!(b.late().unwrap().is_empty());
    }

    #[test]
    fn the_shape_the_leader_gives_a_page_reaches_the_others() {
        let (_dir, mut a, mut b, ids) = team();
        b.fill(None, &[(ids[0], picture(b"scan", Shape::default())), (ids[1], picture(b"two", Shape::default()))])
            .unwrap();
        ids.iter().for_each(|&p| have(&mut a, p));
        a.split(&ids[..1], Some(0.5), Shape::default()).unwrap();
        // Nothing is handed in before the pictures are made.
        assert!(a.unsent().unwrap().is_empty());
        let halves: Vec<i64> = a.pages().unwrap().iter().take(2).map(|p| p.id).collect();
        for &id in &halves {
            let shape = a.shape(id).unwrap();
            a.set_drawn(id, &shape, &NewPage { width: 5, ..picture(b"half", shape) }).unwrap();
        }
        let sent = pass(&mut a, &mut b);
        assert_eq!(sent, halves);
        let order: Vec<i64> = a.pages().unwrap().iter().map(|p| p.id).collect();
        b.take_order("كتاب", &order).unwrap();
        let info = b.pages().unwrap();
        assert_eq!(
            info.iter().map(|p| (p.width, p.stale, p.blank)).collect::<Vec<_>>(),
            [(5, true, false), (5, true, false), (10, false, false)]
        );
        // Both are cut from the scan that was here already.
        assert!(halves.iter().all(|&id| b.scan(id).unwrap() == b"scan"));
        assert_eq!(b.shape(halves[1]).unwrap(), a.shape(halves[1]).unwrap());
    }

    #[test]
    fn a_book_goes_back_to_one_person() {
        let (_dir, mut a, mut b, ids) = team();
        b.end_team().unwrap();
        assert_eq!((b.team().unwrap(), b.waits().unwrap()), (None, vec![]));
        b.edit_line(b.page(ids[0]).unwrap().lines[0].id, "حر").unwrap();
        assert_eq!(a.team().unwrap(), Some(0));
        a.end_team().unwrap();
        assert_eq!(a.waits().unwrap(), [Reader::Offline]);
        assert!(a.add_page(b"n", 1, 1, Reader::Lens).is_ok());
        assert_eq!(a.waits().unwrap().len(), 2);
    }

    #[test]
    fn pages_added_later_wait_for_the_team() {
        let (_dir, mut a, mut b, _) = team();
        let pages = [picture(b"n", Shape::default())];
        a.add_pages(&pages, None, Some(&source(5)), Reader::Offline, "x", "y").unwrap();
        assert!(b.add_pages(&pages, None, None, Reader::Offline, "x", "y").is_err());
        let info = a.pages().unwrap().remove(2);
        assert_eq!((info.waiting, info.wanted, a.waiting_in_team().unwrap()), (true, None, 2));
        assert_eq!(a.unsent().unwrap(), [info.id]);
        a.set_page_result(info.id, "e", &[line("س")]).unwrap();
        assert!(!a.pages().unwrap()[2].waiting);
        assert_eq!(pass(&mut a, &mut b), [info.id]);
        b.take_order("كتاب", &a.pages().unwrap().iter().map(|p| p.id).collect::<Vec<_>>()).unwrap();
        assert_eq!(texts(&b, info.id), ["س"]);
    }
}
