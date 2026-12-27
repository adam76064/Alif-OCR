//! The order in which books are read. It knows nothing about reading, so it can be tested alone.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Default)]
pub struct Queue {
    waiting: Vec<PathBuf>,
    now: Option<(PathBuf, Arc<AtomicBool>)>,
    /// The person stopped the reading.
    pub paused: bool,
    /// How many other jobs need the computer for a while.
    pub held: usize,
}

impl Queue {
    pub fn new(waiting: Vec<PathBuf>, paused: bool) -> Self {
        Self { waiting, paused, ..Self::default() }
    }

    /// The books still to be read, with the one being read first.
    pub fn all(&self) -> Vec<PathBuf> {
        let mut all: Vec<PathBuf> = self.waiting.clone();
        if let Some((now, _)) = &self.now {
            all.retain(|p| p != now);
            all.insert(0, now.clone());
        }
        all
    }

    pub fn is_now(&self, path: &Path) -> bool {
        self.now.as_ref().is_some_and(|(now, stop)| now == path && !stop.load(Ordering::Relaxed))
    }

    /// Puts a book at the end, unless it is there already.
    pub fn add(&mut self, path: &Path) {
        if !self.is_now(path) && !self.waiting.iter().any(|p| p == path) {
            self.waiting.push(path.into());
        }
    }

    /// The same, but also when it is being read, as something in it changed that its reader may have passed already.
    pub fn once_more(&mut self, path: &Path) {
        if !self.waiting.iter().any(|p| p == path) {
            self.waiting.insert(0, path.into());
        }
    }

    /// Reads a book before all others. The one being read goes on after it. The same book is started again,
    /// because what it waits for has changed.
    pub fn first(&mut self, path: &Path) {
        self.break_off();
        self.waiting.retain(|p| p != path);
        self.waiting.insert(0, path.into());
        self.paused = false;
    }

    /// Stops the book being read. It stays the next one.
    pub fn break_off(&mut self) {
        if let Some((now, stop)) = &self.now {
            if !stop.swap(true, Ordering::Relaxed) && !self.waiting.contains(now) {
                self.waiting.insert(0, now.clone());
            }
        }
    }

    /// Takes a book out, also when it is being read.
    pub fn remove(&mut self, path: &Path) {
        if self.is_now(path) {
            self.break_off();
        }
        self.waiting.retain(|p| p != path);
    }

    /// The next book to read, with what tells its reader to stop. Nothing while the one before is not done.
    pub fn next(&mut self) -> Option<(PathBuf, Arc<AtomicBool>)> {
        if self.paused || self.held > 0 || self.now.is_some() || self.waiting.is_empty() {
            return None;
        }
        let next = (self.waiting.remove(0), Arc::default());
        self.now = Some(next.clone());
        Some(next)
    }

    /// The reader has let go of its book.
    pub fn done(&mut self) {
        self.now = None;
    }

    /// Whether a reader still has this book open, even if it was told to stop.
    pub fn holds(&self, path: &Path) -> bool {
        self.now.as_ref().is_some_and(|(now, _)| now == path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(q: &Queue) -> Vec<String> {
        q.all().iter().map(|p| p.display().to_string()).collect()
    }

    #[test]
    fn books_are_read_in_order_and_one_can_go_first() {
        let mut q = Queue::default();
        for name in ["a", "b", "a"] {
            q.add(Path::new(name));
        }
        let (a, stop) = q.next().unwrap();
        assert_eq!((a.as_path(), q.next().is_none()), (Path::new("a"), true));
        q.add(Path::new("a"));
        assert_eq!(names(&q), ["a", "b"]);
        q.first(Path::new("c"));
        assert!(stop.load(Ordering::Relaxed) && q.holds(Path::new("a")) && !q.is_now(Path::new("a")));
        q.done();
        assert_eq!(q.next().unwrap().0, Path::new("c"));
        q.done();
        assert_eq!(names(&q), ["a", "b"]);
    }

    #[test]
    fn a_book_that_is_read_can_be_started_again_paused_and_removed() {
        let mut q = Queue::new(vec!["a".into(), "b".into()], false);
        q.next().unwrap();
        q.first(Path::new("a"));
        q.first(Path::new("a"));
        q.done();
        assert_eq!(names(&q), ["a", "b"]);
        q.next().unwrap();
        q.paused = true;
        q.break_off();
        q.done();
        assert!(q.next().is_none());
        assert_eq!(names(&q), ["a", "b"]);
        q.paused = false;
        q.next().unwrap();
        q.once_more(Path::new("a"));
        assert_eq!(names(&q), ["a", "b"]);
        q.remove(Path::new("a"));
        assert!(q.holds(Path::new("a")));
        q.done();
        assert_eq!(names(&q), ["b"]);
    }
}
