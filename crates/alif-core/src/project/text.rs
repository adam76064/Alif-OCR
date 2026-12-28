//! The flowing text of a book beside its pages.

use super::{NotHeld, Project};
use crate::flow::{build, merge, Block, Flow, PictureLook};
use crate::Description;
use anyhow::Result;

/// The notes that keep the text as a person changed it, and the text of the pages it was made from.
const FLOW: &str = "flow";
const FLOW_BASE: &str = "flow_base";

impl Project {
    /// The whole book as flowing text: what a person made of it on the book screen, with what was corrected on the
    /// pages since.
    pub fn flow(&self) -> Result<Flow> {
        Ok(self.flows()?.0)
    }

    /// The same, for changing it. What is corrected on the pages from here on is brought in the next time.
    pub fn open_flow(&mut self) -> Result<Flow> {
        let (flow, pages, changed) = self.flows()?;
        let pages = serde_json::to_string(&pages)?;
        if self.note(FLOW_BASE)?.as_ref() != Some(&pages) {
            if changed {
                self.set_note(FLOW, Some(&serde_json::to_string(&flow)?))?;
            }
            self.set_note(FLOW_BASE, Some(&pages))?;
        }
        Ok(flow)
    }

    /// Keeps the text as the person changed it; without one, it is made from the pages again.
    /// What it says about pictures is kept with their pages. Tells whether that changed anything there.
    pub fn set_flow(&mut self, flow: Option<&Flow>) -> Result<bool> {
        let Some(flow) = flow else {
            self.set_note(FLOW, None)?;
            return Ok(false);
        };
        let mut flow = flow.clone();
        for block in &mut flow.content {
            if let Block::Picture { attrs } = block {
                attrs.description = attrs.description.take().and_then(Description::checked);
            }
        }
        let kept = self.keep_descriptions(&flow)?;
        self.set_note(FLOW, Some(&serde_json::to_string(&flow)?))?;
        Ok(kept)
    }

    fn keep_descriptions(&mut self, flow: &Flow) -> Result<bool> {
        let Some(base) = self.note(FLOW_BASE)? else { return Ok(false) };
        let mut base: Flow = serde_json::from_str(&base)?;
        let mut kept = false;
        for new in pictures(flow) {
            let old = base.content.iter_mut().find_map(|b| match b {
                Block::Picture { attrs } if attrs.line.is_some() && attrs.line == new.line => Some(attrs),
                _ => None,
            });
            let (Some(old), Some(line)) = (old, new.line) else { continue };
            if old.description == new.description {
                continue;
            }
            match self.describe(line, new.description.clone()) {
                Ok(()) => (old.description, kept) = (new.description.clone(), true),
                // Its page is somebody else's in the team. Then it stays in this person's text.
                Err(e) if e.is::<NotHeld>() => {}
                Err(e) => return Err(e),
            }
        }
        if kept {
            self.set_note(FLOW_BASE, Some(&serde_json::to_string(&base)?))?;
        }
        Ok(kept)
    }

    /// Whether a person changed the text on the book screen.
    pub fn has_own_flow(&self) -> Result<bool> {
        Ok(self.note(FLOW)?.is_some())
    }

    /// The text of the book, the text of its pages alone, and whether a person changed it.
    fn flows(&self) -> Result<(Flow, Flow, bool)> {
        let pages = self.pages()?.iter().map(|p| Ok((p.id, self.page(p.id)?))).collect::<Result<Vec<_>>>()?;
        let now = build(pages.iter().map(|(id, page)| (*id, page)));
        let read = |key| -> Result<Option<Flow>> { Ok(self.note(key)?.map(|n| serde_json::from_str(&n)).transpose()?) };
        Ok(match (read(FLOW)?, read(FLOW_BASE)?) {
            (Some(mine), Some(base)) => (merge(&base, now.clone(), mine), now, true),
            (Some(mine), None) => (mine, now, true),
            (None, _) => (now.clone(), now, false),
        })
    }
}

fn pictures(flow: &Flow) -> impl Iterator<Item = &PictureLook> {
    flow.content.iter().filter_map(|b| match b {
        Block::Picture { attrs } => Some(attrs),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::Inline;
    use crate::{project::Reader, BBox, Line, Role};

    #[test]
    fn descriptions_are_kept_with_the_page_from_both_screens() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = Project::create(&dir.path().join("a.alif"), "t").unwrap();
        let page = book.add_page(b"", 100, 100, Reader::Offline).unwrap();
        let picture = Line { role: Role::Figure, ..Line::new(BBox::new(0., 0., 50., 10.), "") };
        book.set_page_result(page, "test", &[picture]).unwrap();
        let on_page = |book: &Project| book.page(page).unwrap().lines[0].description.clone();
        let said = |text: &str| Some(Description { text: text.into(), decoration: false });
        let in_text = |flow: &Flow| pictures(flow).next().unwrap().clone();
        let change = |flow: &mut Flow, work: &dyn Fn(&mut PictureLook)| match &mut flow.content[0] {
            Block::Picture { attrs } => work(attrs),
            other => panic!("{other:?}"),
        };
        // Written in the text, it is on the page too, and a wider picture stays as wide.
        let mut flow = book.open_flow().unwrap();
        change(&mut flow, &|p| (p.description, p.width) = (said(" امرأة  تغسل "), 0.9));
        book.set_flow(Some(&flow)).unwrap();
        assert_eq!(on_page(&book), said("امرأة تغسل"));
        // Then written on the page, it is in the text.
        let line = book.page(page).unwrap().lines[0].id;
        book.describe(line, said("امرأة وطفل")).unwrap();
        let now = in_text(&book.flow().unwrap());
        assert_eq!((now.description, now.width), (said("امرأة وطفل"), 0.9));
        book.undo().unwrap();
        assert_eq!(in_text(&book.flow().unwrap()).description, said("امرأة تغسل"));
        book.undo().unwrap();
        assert_eq!(on_page(&book), None);
        // Nothing said is no description, but decoration is one.
        book.describe(line, said("  ")).unwrap();
        assert_eq!(on_page(&book), None);
        book.describe(line, Some(Description { text: "x".into(), decoration: true })).unwrap();
        assert_eq!(on_page(&book), Some(Description { text: String::new(), decoration: true }));
    }

    #[test]
    fn corrections_on_the_pages_reach_the_changed_text() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = Project::create(&dir.path().join("a.alif"), "t").unwrap();
        let page = book.add_page(b"", 100, 100, Reader::Offline).unwrap();
        book.set_page_result(page, "test", &[Line::new(BBox::new(0., 0., 50., 10.), "قال الرحل نعم")]).unwrap();
        let correct = |book: &mut Project, text: &str| {
            let mut line = book.page(page).unwrap().lines[0].clone();
            line.text = text.into();
            book.correct_lines(&[&line]).unwrap();
        };
        let text = |flow: &Flow| match &flow.content[0] {
            Block::Paragraph { content, .. } => crate::flow::plain(content),
            other => panic!("{other:?}"),
        };
        // Without changes of its own, it is always the text of the pages.
        let mut flow = book.open_flow().unwrap();
        correct(&mut book, "قال الرجل نعم");
        assert_eq!(text(&book.open_flow().unwrap()), "قال الرجل نعم");
        assert!(!book.has_own_flow().unwrap());
        correct(&mut book, "قال الرحل نعم");
        book.open_flow().unwrap();
        // The person adds a word, then corrects the page twice.
        let Block::Paragraph { content, .. } = &mut flow.content[0] else { panic!() };
        content.push(Inline::plain(" سيدي"));
        book.set_flow(Some(&flow)).unwrap();
        for word in ["الرجل", "الراجل"] {
            correct(&mut book, &format!("قال {word} نعم"));
            assert_eq!(text(&book.flow().unwrap()), format!("قال {word} نعم سيدي"));
            assert_eq!(book.open_flow().unwrap(), book.flow().unwrap());
        }
        book.set_flow(None).unwrap();
        assert_eq!(text(&book.flow().unwrap()), "قال الراجل نعم");
    }
}
