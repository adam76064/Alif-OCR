//! The pages of a book as sheets of paper: their order, and how their pictures are made from the scans.

use super::{NewPage, Project, Scope};
use crate::Shape;
use anyhow::{ensure, Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;
use std::collections::BTreeMap;

/// A page as this file sees it.
struct Sheet {
    scan: Option<i64>,
    shape: Shape,
}

impl Project {
    /// Puts the pages in another order and takes those in `out` out of the book, until undo brings them back. Pages
    /// that are named nowhere came into the book meanwhile and stay at its end.
    pub fn set_order(&mut self, pages: &[i64], out: &[i64]) -> Result<()> {
        self.step(Scope::Book(&[]), |db| {
            let there = order(db)?;
            let mut all: Vec<i64> = pages.iter().copied().filter(|p| there.contains(p) && !out.contains(p)).collect();
            let new: Vec<i64> = there.into_iter().filter(|p| !all.contains(p) && !out.contains(p)).collect();
            all.extend(new);
            ensure!(!all.is_empty(), "a book needs at least one page");
            write_order(db, &all)
        })
    }

    /// Gives pages another shape, in one step that undo takes back whole. A page whose text would not stand in its
    /// place any more loses it and waits to be read.
    pub fn set_shapes(&mut self, new: &[(i64, Shape)]) -> Result<()> {
        let ids: Vec<i64> = new.iter().map(|n| n.0).collect();
        self.step(Scope::Book(&ids), |db| new.iter().try_for_each(|(id, shape)| set_shape(db, *id, shape)))
    }

    /// Cuts the scans of some pages in two at a share of their width, or with `None` makes one page of them again.
    /// Where a scan is cut already, only the cut moves. Every changed page gets the shape `new` apart from that.
    pub fn split(&mut self, pages: &[i64], cut: Option<f32>, new: Shape) -> Result<()> {
        let mut ids = pages.to_vec();
        for id in pages {
            ids.extend(facing(&self.db, *id)?);
        }
        self.step(Scope::Book(&ids), |db| {
            let mut done = Vec::new();
            for id in pages.iter().filter(|id| ids.contains(id)) {
                if !done.contains(id) {
                    done.push(*id);
                    done.extend(split_one(db, *id, cut, new)?);
                }
            }
            Ok(())
        })
    }

    /// The scan of a page, as it was before anything was done to it.
    pub fn scan(&self, page_id: i64) -> Result<Vec<u8>> {
        let query = "SELECT COALESCE(scan.image, page.image) FROM page LEFT JOIN scan ON scan.id = page.scan
                     WHERE page.id = ?1";
        Ok(self.db.query_row(query, [page_id], |r| r.get(0))?)
    }

    pub fn shape(&self, page_id: i64) -> Result<Shape> {
        Ok(sheet(&self.db, page_id)?.shape)
    }

    /// Whether the picture of a page has to be made from its scan again.
    pub fn is_stale(&self, page_id: i64) -> Result<bool> {
        Ok(self.db.query_row("SELECT stale FROM page WHERE id = ?1", [page_id], |r| r.get(0))?)
    }

    /// Stores the picture made for a page. `asked` is the shape it was made for; when the page has another one by
    /// now, nothing changes and the answer is `false`.
    pub fn set_drawn(&mut self, page_id: i64, asked: &Shape, new: &NewPage) -> Result<bool> {
        let changed = self.db.execute(
            "UPDATE page SET image = ?3, width = ?4, height = ?5, shape = ?6, sideways = ?7, stale = 0, thumb = NULL
             WHERE id = ?1 AND shape = ?2",
            params![page_id, asked.text(), new.image, new.width, new.height, new.shape.text(), new.sideways],
        )?;
        Ok(changed > 0)
    }
}

pub(super) fn keep_scan(db: &Connection, scan: &NewPage) -> Result<i64> {
    db.execute(
        "INSERT INTO scan (width, height, image) VALUES (?1, ?2, ?3)",
        params![scan.width, scan.height, scan.image],
    )?;
    Ok(db.last_insert_rowid())
}

fn sheet(db: &Connection, id: i64) -> Result<Sheet> {
    let query = "SELECT scan, shape FROM page WHERE id = ?1";
    let found = db.query_row(query, [id], |r| Ok((r.get(0)?, r.get::<_, String>(1)?))).optional()?;
    let (scan, shape) = found.context("the page is not in this book")?;
    Ok(Sheet { scan, shape: Shape::parse(&shape) })
}

/// Other pages made from the same scan, also those out of use, in the order they were made.
fn facing(db: &Connection, id: i64) -> Result<Vec<i64>> {
    let query = "SELECT id FROM page WHERE scan = (SELECT scan FROM page WHERE id = ?1) AND id <> ?1 ORDER BY id";
    let mut q = db.prepare(query)?;
    let ids = q.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(ids)
}

/// The pages in use, in order.
pub(super) fn order(db: &Connection) -> Result<Vec<i64>> {
    let mut q = db.prepare("SELECT id FROM page WHERE position >= 0 ORDER BY position")?;
    let ids = q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(ids)
}

pub(super) fn write_order(db: &Connection, pages: &[i64]) -> Result<()> {
    // Two pages can never share a position, so all step aside first.
    db.execute("UPDATE page SET position = -id", [])?;
    let mut put = db.prepare("UPDATE page SET position = ?2 WHERE id = ?1")?;
    for (k, id) in pages.iter().enumerate() {
        put.execute(params![id, k as i64])?;
    }
    Ok(())
}

pub(super) fn shape_of(db: &Connection, id: i64) -> Result<Shape> {
    Ok(sheet(db, id)?.shape)
}

/// Keeps the picture of a page as its scan, if it has none yet, before another picture is made from it.
pub(super) fn own_scan(db: &Connection, id: i64) -> Result<()> {
    if sheet(db, id)?.scan.is_none() {
        db.execute(
            "INSERT INTO scan (width, height, image) SELECT width, height, image FROM page WHERE id = ?1",
            [id],
        )?;
        db.execute("UPDATE page SET scan = ?2 WHERE id = ?1", params![id, db.last_insert_rowid()])?;
    }
    Ok(())
}

fn set_shape(db: &Connection, id: i64, new: &Shape) -> Result<()> {
    let old = sheet(db, id)?;
    if old.shape == *new {
        return Ok(());
    }
    own_scan(db, id)?;
    put_shape(db, id, new)?;
    if !old.shape.same_place(new) {
        db.execute("UPDATE line SET position = -1 WHERE page_id = ?1", [id])?;
        // A page is never sent to a service only because its shape changed.
        db.execute(
            "UPDATE page SET engine = NULL, error = NULL, done = 0, settled = '[]',
                 wanted = COALESCE(wanted, CASE engine WHEN 'screen-ai' THEN 'screen_ai' ELSE 'offline' END)
             WHERE id = ?1",
            [id],
        )?;
    }
    Ok(())
}

fn put_shape(db: &Connection, id: i64, new: &Shape) -> Result<()> {
    db.execute("UPDATE page SET shape = ?2, stale = 1, thumb = NULL WHERE id = ?1", params![id, new.text()])?;
    Ok(())
}

/// Returns the other page of the scan, which needs no further care.
fn split_one(db: &Connection, id: i64, cut: Option<f32>, new: Shape) -> Result<Option<i64>> {
    let here = sheet(db, id)?.shape;
    let new = Shape { turn: here.turn, ..new };
    let mut pages = order(db)?;
    let others = facing(db, id)?;
    let there = others.iter().copied().find(|o| pages.contains(o));
    let Some(cut) = cut else {
        if !here.is_whole() {
            set_shape(db, id, &new)?;
            pages.retain(|p| !others.contains(p));
            write_order(db, &pages)?;
        }
        return Ok(there);
    };
    // The right one of two facing pages comes first in an Arabic book.
    let (right, left) = (Shape { part: (cut, 1.0), ..new }, Shape { part: (0.0, cut), ..new });
    let is_left = here.part.0 == 0.0 && !here.is_whole();
    set_shape(db, id, if is_left { &left } else { &right })?;
    let (other, shape) = if here.is_whole() {
        let other = match others.first() {
            Some(other) => *other,
            None => copy(db, id)?,
        };
        let at = pages.iter().position(|p| *p == id).context("the page is not in this book")?;
        pages.insert(at + 1, other);
        write_order(db, &pages)?;
        (other, &left)
    } else {
        // When the person took the other half out, it stays out.
        let Some(other) = there else { return Ok(None) };
        (other, if is_left { &right } else { &left })
    };
    set_shape(db, other, shape)?;
    Ok(Some(other))
}

/// Makes another page of the same scan. It is out of use until it gets its place.
fn copy(db: &Connection, id: i64) -> Result<i64> {
    db.execute(
        "INSERT INTO page (position, width, height, image, wanted, scan, shape, source)
         SELECT -(SELECT MAX(id) + 1 FROM page), width, height, image, COALESCE(wanted, 'offline'), scan, '{}', source
         FROM page WHERE id = ?1",
        [id],
    )?;
    Ok(db.last_insert_rowid())
}

/// Brings a page from one state to another one, as far as they differ. Its place is only noted in `places`.
pub(super) fn put_page(
    db: &Connection,
    id: i64,
    from: Option<&str>,
    to: Option<&str>,
    places: &mut BTreeMap<i64, i64>,
) -> Result<usize> {
    let parse =
        |s: Option<&str>| -> Result<Vec<Value>> { Ok(s.map(serde_json::from_str).transpose()?.unwrap_or_default()) };
    let (from, to) = (parse(from)?, parse(to)?);
    if to.is_empty() {
        places.insert(id, -1);
        return Ok(1);
    }
    let new = |k: usize| to.get(k).filter(|v| from.get(k) != Some(v));
    let text = |k: usize| new(k).and_then(Value::as_str);
    if let Some(place) = new(2).and_then(Value::as_i64) {
        places.insert(id, place);
    }
    if from.is_empty() {
        // It was made with this state, and nothing but its place was taken from it.
        return Ok(1);
    }
    if let Some(shape) = text(3).map(Shape::parse) {
        let moved = !shape.same_place(&Shape::parse(from[3].as_str().unwrap_or_default()));
        put_shape(db, id, &shape)?;
        if moved {
            // What was read since stands elsewhere. The lines from before are put back after this.
            db.execute("DELETE FROM line WHERE page_id = ?1 AND position >= 0 AND NOT touched", [id])?;
            db.execute("UPDATE line SET position = -1 WHERE page_id = ?1", [id])?;
            db.execute(
                "UPDATE page SET engine = ?2, error = ?3,
                     wanted = CASE WHEN ?2 IS NULL AND ?3 IS NULL THEN COALESCE(wanted, 'offline') END WHERE id = ?1",
                params![id, to[4].as_str(), to[5].as_str()],
            )?;
        }
    } else if let Some(engine) = text(4) {
        db.execute("UPDATE page SET engine = ?2 WHERE id = ?1", params![id, engine])?;
    }
    if let Some(done) = new(0) {
        db.execute("UPDATE page SET done = ?2 WHERE id = ?1", params![id, done.as_i64()])?;
    }
    if let Some(settled) = text(1) {
        db.execute("UPDATE page SET settled = ?2 WHERE id = ?1", params![id, settled])?;
    }
    Ok(1)
}

/// Puts pages in the places they had, or out of use where that is below 0. Pages that came into the book since
/// stay in it.
pub(super) fn put_order(db: &Connection, places: &BTreeMap<i64, i64>) -> Result<()> {
    if places.is_empty() {
        return Ok(());
    }
    let mut q = db.prepare("SELECT position, id FROM page WHERE position >= 0")?;
    let now = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<Vec<(i64, i64)>>>()?;
    let stay = now.into_iter().filter(|(_, id)| !places.contains_key(id)).map(|(at, id)| (at, 1, id));
    let back = places.iter().filter(|(_, at)| **at >= 0).map(|(id, at)| (*at, 0, *id));
    let mut all: Vec<(i64, i32, i64)> = stay.chain(back).collect();
    all.sort_unstable();
    write_order(db, &all.iter().map(|p| p.2).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Reader;
    use crate::{BBox, Line};

    fn book(pages: usize) -> (tempfile::TempDir, Project, Vec<i64>) {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Project::create(&dir.path().join("a.alif"), "t").unwrap();
        let ids = (0..pages).map(|k| p.add_page(&[k as u8], 10, 10, Reader::Offline).unwrap()).collect();
        (dir, p, ids)
    }

    fn read(p: &mut Project, id: i64, text: &str) {
        p.set_page_result(id, "waraqa-v1", &[Line::new(BBox::new(1., 1., 5., 5.), text)]).unwrap();
    }

    fn ids(p: &Project) -> Vec<i64> {
        p.pages().unwrap().iter().map(|p| p.id).collect()
    }

    fn texts(p: &Project, id: i64) -> Vec<String> {
        p.page(id).unwrap().lines.into_iter().map(|l| l.text).collect()
    }

    #[test]
    fn pages_are_moved_and_taken_out_and_come_back() {
        let (_dir, mut p, all) = book(4);
        p.set_order(&[all[2], all[0], all[3]], &[all[1]]).unwrap();
        assert_eq!(ids(&p), [all[2], all[0], all[3]]);
        assert_eq!(p.pages().unwrap()[1].position, 1);
        assert_eq!(p.summary().unwrap().pages, 3);
        // A page that came since stays in the book.
        let new = p.add_page(b"n", 1, 1, Reader::Offline).unwrap();
        p.undo().unwrap();
        assert_eq!(ids(&p), [all[0], all[1], all[2], all[3], new]);
        p.redo().unwrap();
        assert_eq!(ids(&p), [all[2], all[0], all[3], new]);
        assert!(p.set_order(&[], &ids(&p)).is_err());
    }

    #[test]
    fn a_page_with_another_shape_is_read_again_and_undo_brings_its_text_back() {
        let (_dir, mut p, all) = book(2);
        let id = all[0];
        read(&mut p, id, "قبل");
        let line = p.page(id).unwrap().lines[0].id;
        p.edit_line(line, "صححه إنسان").unwrap();
        let shape = Shape { crop: Some([0.1, 0.1, 0.9, 0.9]), ..Shape::default() };
        p.set_shapes(&[(id, shape)]).unwrap();
        let info = p.pages().unwrap().remove(0);
        assert_eq!((info.wanted, info.engine, info.stale), (Some(Reader::Offline), None, true));
        assert!(texts(&p, id).is_empty());
        assert_eq!(p.scan(id).unwrap(), [0]);
        let drawn =
            NewPage { image: vec![9], width: 8, height: 8, error: None, printed: vec![], shape, sideways: false };
        assert!(!p.set_drawn(id, &Shape::default(), &drawn).unwrap());
        assert!(p.set_drawn(id, &shape, &drawn).unwrap());
        assert_eq!((p.image(id).unwrap(), p.scan(id).unwrap()), (vec![9], vec![0]));
        read(&mut p, id, "بعد");
        // One step back is the page as it was, with the work done on it.
        p.undo().unwrap();
        let info = p.pages().unwrap().remove(0);
        assert_eq!((info.wanted, info.engine.as_deref(), info.stale), (None, Some("waraqa-v1"), true));
        assert_eq!(texts(&p, id), ["صححه إنسان"]);
        p.redo().unwrap();
        assert!(texts(&p, id).is_empty());
        assert_eq!(p.pages().unwrap()[0].wanted, Some(Reader::Offline));
    }

    #[test]
    fn whiter_paper_keeps_the_text() {
        let (_dir, mut p, all) = book(1);
        read(&mut p, all[0], "نص");
        p.set_shapes(&[(all[0], Shape { whiten: true, ..Shape::default() })]).unwrap();
        let info = p.pages().unwrap().remove(0);
        assert_eq!((texts(&p, all[0]), info.wanted, info.stale), (vec!["نص".into()], None, true));
        p.undo().unwrap();
        assert_eq!(p.shape(all[0]).unwrap(), Shape::default());
    }

    #[test]
    fn a_scan_is_cut_and_joined_again() {
        let (_dir, mut p, all) = book(3);
        let id = all[1];
        read(&mut p, id, "صفحتان");
        p.split(&all[1..2], Some(0.5), Shape::default()).unwrap();
        let pages = p.pages().unwrap();
        assert_eq!(pages.iter().map(|p| p.shape.part).collect::<Vec<_>>(), [(0., 1.), (0.5, 1.), (0., 0.5), (0., 1.)]);
        let left = pages[2].id;
        assert_eq!((pages[1].id, pages[1].scan, pages[2].wanted), (id, pages[2].scan, Some(Reader::Offline)));
        // The cut moves for both, whichever is shown.
        p.split(&[left], Some(0.4), Shape::default()).unwrap();
        assert_eq!((p.shape(id).unwrap().part, p.shape(left).unwrap().part), ((0.4, 1.), (0., 0.4)));
        p.split(&[id, left], None, Shape::default()).unwrap();
        assert_eq!((ids(&p), p.shape(id).unwrap()), (all.clone(), Shape::default()));
        for _ in 0..3 {
            p.undo().unwrap();
        }
        assert_eq!((ids(&p), texts(&p, id)), (all.clone(), vec!["صفحتان".to_owned()]));
        p.redo().unwrap();
        assert_eq!(ids(&p), [all[0], id, left, all[2]]);
    }

    #[test]
    fn a_half_that_was_taken_out_stays_out() {
        let (_dir, mut p, all) = book(1);
        p.split(&all, Some(0.5), Shape::default()).unwrap();
        let left = ids(&p)[1];
        p.set_order(&all, &[left]).unwrap();
        p.split(&all, Some(0.6), Shape::default()).unwrap();
        assert_eq!((ids(&p), p.shape(all[0]).unwrap().part), (all.clone(), (0.6, 1.)));
        p.split(&all, None, Shape::default()).unwrap();
        p.split(&all, Some(0.5), Shape::default()).unwrap();
        assert_eq!(p.pages().unwrap().len(), 2);
    }

    #[test]
    fn turning_one_of_two_facing_pages_leaves_the_other() {
        let whole = Shape { tilt: Some(1.5), ..Shape::default() }.turned();
        assert_eq!((whole.turn, whole.part_turn, whole.tilt, whole.crop), (1, 0, None, Shape::default().crop));
        let half = Shape { part: (0.5, 1.), part_turn: 3, ..Shape::default() }.turned();
        assert_eq!((half.turn, half.part_turn), (0, 0));
    }
}
