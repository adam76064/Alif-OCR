//! What a book is saved with: its text, its look, who made it, and what the person chose for the file.

use alif_core::flow::{BookLook, Flow, PictureLook};
use alif_core::{Project, Tongue};
use anyhow::Result;
use serde::{de::DeserializeOwned, Deserialize, Serialize};

/// The notes in the project file these things are kept under.
const LOOK: &str = "look";
const DETAILS: &str = "details";
const OPTIONS: &str = "export";

/// What stands on the title page beside the title. Empty ones are left out.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Details {
    pub author: String,
    pub editor: String,
    pub publisher: String,
    pub year: String,
    pub volume: String,
}

impl Details {
    /// Those that are filled in, in the order of a title page.
    pub fn lines(&self) -> impl Iterator<Item = &str> {
        [&self.author, &self.editor, &self.volume, &self.publisher, &self.year]
            .into_iter()
            .map(|t| t.trim())
            .filter(|t| !t.is_empty())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Digits {
    /// As they are in the book.
    #[default]
    Printed,
    /// ٠١٢٣
    Arabic,
    /// 0123
    Latin,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// Every page of the scan gets a page of its own.
    pub same_pages: bool,
    pub title_page: bool,
    /// The table of contents, when there are a few headings.
    pub contents: bool,
    /// The first page of the scan is the cover of an EPUB.
    pub cover: bool,
    pub tashkeel: bool,
    pub digits: Digits,
    /// The first and the last page, counted from 1; all of them without it.
    pub range: Option<(u32, u32)>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            same_pages: false,
            title_page: false,
            contents: true,
            cover: false,
            tashkeel: true,
            digits: Digits::Printed,
            range: None,
        }
    }
}

impl Options {
    /// Whether a page is wanted, told by its place counted from 1.
    pub fn has(&self, page: u32) -> bool {
        self.range.is_none_or(|(first, last)| (first..=last).contains(&page))
    }

    pub fn text(&self, text: &str) -> String {
        text.chars().filter(|c| self.tashkeel || !is_tashkeel(*c)).map(|c| self.digits.of(c)).collect()
    }
}

impl Digits {
    fn of(self, c: char) -> char {
        let value = match c {
            '0'..='9' => c as u32 - '0' as u32,
            '٠'..='٩' => c as u32 - '٠' as u32,
            '۰'..='۹' => c as u32 - '۰' as u32,
            _ => return c,
        };
        let zero = match self {
            Self::Printed => return c,
            Self::Arabic => '٠',
            Self::Latin => '0',
        };
        char::from_u32(zero as u32 + value).unwrap_or(c)
    }
}

fn is_tashkeel(c: char) -> bool {
    matches!(c, '\u{64B}'..='\u{652}' | '\u{670}')
}

fn note<T: DeserializeOwned + Default>(project: &Project, key: &str) -> Result<T> {
    // What another version wrote and this one does not know counts as not chosen.
    Ok(project.note(key)?.and_then(|n| serde_json::from_str(&n).ok()).unwrap_or_default())
}

fn set_note(project: &mut Project, key: &str, value: &impl Serialize) -> Result<()> {
    project.set_note(key, Some(&serde_json::to_string(value)?))
}

pub fn look(project: &Project) -> Result<BookLook> {
    note(project, LOOK)
}

pub fn set_look(project: &mut Project, look: &BookLook) -> Result<()> {
    set_note(project, LOOK, look)
}

pub fn details(project: &Project) -> Result<Details> {
    note(project, DETAILS)
}

pub fn set_details(project: &mut Project, details: &Details) -> Result<()> {
    set_note(project, DETAILS, details)
}

/// What the person chose for this book the last time, if they did.
pub fn options(project: &Project) -> Result<Option<Options>> {
    note(project, OPTIONS)
}

pub fn set_options(project: &mut Project, options: &Options) -> Result<()> {
    set_note(project, OPTIONS, options)
}

/// A book as Word and EPUB files need it.
pub(crate) struct Book {
    pub title: String,
    pub details: Details,
    pub look: BookLook,
    pub options: Options,
    pub tongue: Tongue,
    /// The font of the text that has no font of its own.
    pub font: Option<String>,
    /// With the choices about tashkeel, digits and pages already carried out.
    pub flow: Flow,
}

impl Book {
    pub fn load(project: &Project, options: &Options, font: Option<&str>) -> Result<Self> {
        Ok(Self {
            title: project.title()?,
            details: details(project)?,
            look: look(project)?,
            options: options.clone(),
            tongue: project.tongue()?,
            font: font.map(str::to_owned),
            flow: ready(project.flow()?, options),
        })
    }
}

/// With fewer headings there is no table of contents. The window shows it by the same rule.
const FEW_HEADINGS: usize = 3;

impl Book {
    pub fn has_contents(&self) -> bool {
        self.options.contents && self.flow.headings().count() >= FEW_HEADINGS
    }
}

/// The text with the choices of the person carried out.
pub(crate) fn ready(flow: Flow, options: &Options) -> Flow {
    let mut flow = if options.range.is_some() { flow.only(|n| options.has(n)) } else { flow };
    if !options.tashkeel || options.digits != Digits::Printed {
        flow.content.iter_mut().for_each(|b| b.each_text(&mut |t| *t = options.text(t)));
    }
    flow
}

/// The picture for its place in the text, as a JPEG.
pub(crate) fn picture(project: &Project, look: &PictureLook) -> Result<Vec<u8>> {
    match look.better {
        Some(id) => project.picture(id),
        None => crate::pictures::cut(&project.image(look.page)?, &look.place),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use alif_core::flow::build;
    use alif_core::Page;

    pub fn book(pages: &[Page]) -> Book {
        Book {
            title: "كتاب".into(),
            details: Details::default(),
            look: BookLook::default(),
            options: Options { contents: false, ..Options::default() },
            tongue: Tongue::Arabic,
            font: None,
            flow: build(pages.iter().enumerate().map(|(i, p)| (i as i64 + 1, p))),
        }
    }

    #[test]
    fn digits_and_tashkeel_are_changed_when_asked() {
        let mut options = Options { tashkeel: false, digits: Digits::Latin, ..Options::default() };
        assert_eq!(options.text("كَتَبَ ١٢ و۳"), "كتب 12 و3");
        (options.tashkeel, options.digits) = (true, Digits::Arabic);
        assert_eq!(options.text("كَتَبَ 12"), "كَتَبَ ١٢");
        assert_eq!(Options::default().text("كَ 1٢"), "كَ 1٢");
    }
}
