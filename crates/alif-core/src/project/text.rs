//! The flowing text of a book beside its pages.

use super::Project;
use crate::flow::{build, merge, Flow};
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
    pub fn set_flow(&mut self, flow: Option<&Flow>) -> Result<()> {
        self.set_note(FLOW, flow.map(serde_json::to_string).transpose()?.as_deref())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::{Block, Inline};
    use crate::{project::Reader, BBox, Line};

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
