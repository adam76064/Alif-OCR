//! Finds where hadiths quoted on a page stand in the hadith books. It only tells the source and shows the
//! differences: authors quote hadiths in many wordings, so nothing is ever corrected from it.

use crate::quran::quran_words;
use crate::spelling::{is_letter, is_mark};
use crate::Line;
use anyhow::{bail, ensure, Context, Result};
use serde::Serialize;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::ops::Range;
use std::sync::Mutex;

/// The books, those most often named first.
pub const BOOKS: [&str; 9] =
    ["bukhari", "muslim", "abu_dawud", "tirmidhi", "nasai", "ibn_maja", "malik", "ahmad", "darimi"];

/// The last line of the file, to know that all of it is there.
pub const WHOLE: &str = "whole\n";

/// Words looked up together.
const RUN: usize = 3;
/// Runs found in more places say nothing: they are names of narrators and set phrases.
const COMMON: usize = 150;
/// Words that may be missing or different between two runs of one quotation.
const GAP: usize = 6;
/// The fewest words that must be the same where the text says that a hadith follows, and elsewhere.
const FEWEST_TOLD: usize = 5;
const FEWEST: usize = 8;
/// Words that tell of a hadith, and how many words after them can still start it.
const TELLING: [&str; 7] = ["النبي", "رسول", "وسلم", "السلام", "حديث", "لحديث", "الحديث"];
const SOON: usize = 8;
/// Words between the names of narrators. The same narrators do not make the same hadith.
const NARRATING: [&str; 14] =
    ["عن", "حدثنا", "حدثني", "أخبرنا", "أخبرني", "أنبأنا", "سمعت", "سمع", "بن", "ابن", "أبي", "أبو", "أبا", "عبد"];

struct Hadith {
    book: u8,
    number: u32,
    /// Where its words are in the file.
    place: u64,
    bytes: u32,
    first_word: usize,
}

/// The hadith books, ready to be searched.
pub struct Hadiths<R> {
    /// The words stay in the file: they are only needed for a hadith that is found.
    file: Mutex<R>,
    list: Vec<Hadith>,
    /// The hash of every word, one hadith after the other.
    words: Vec<u32>,
    /// The place of the first word of each run of words, in the order of their hashes.
    runs: Vec<u32>,
}

/// A hadith found on a page.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Found {
    /// The lines it is on, by their places on the page.
    pub lines: Vec<usize>,
    /// The books that have it, the best known first.
    pub sources: Vec<Source>,
    /// The words as the first source has them. With each: whether the page has it too.
    pub words: Vec<(String, bool)>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Source {
    pub book: &'static str,
    pub number: u32,
}

struct PageWord {
    line: usize,
    hash: u32,
    /// False after something that is not part of the text around it, such as a verse.
    goes_on: bool,
    /// The text around it tells of a hadith.
    told: bool,
    narrating: bool,
}

struct Match {
    hadith: usize,
    page: Range<usize>,
    /// Words of the hadith, counted from its first.
    there: Range<usize>,
    same: usize,
}

/// The lines for `Hadiths::new` from a book with a number and a hadith, both in quotes, on each line.
pub fn book_from_csv(book: usize, csv: &str) -> Result<String> {
    let mut out = String::with_capacity(csv.len());
    for line in csv.trim_start_matches('\u{feff}').lines().filter(|l| !l.trim().is_empty()) {
        let inside = line.trim().strip_prefix('"').and_then(|l| l.strip_suffix('"'));
        let (number, said) = inside.and_then(|l| l.split_once("\",\"")).context("the hadith file is broken")?;
        let number: u32 = number.trim().parse().context("the hadith file is broken")?;
        let said: Vec<&str> = said.split_whitespace().collect();
        out += &format!("{book}\t{number}\t{}\n", said.join(" ").replace("\"\"", "\""));
    }
    Ok(out)
}

impl<R: Read + Seek> Hadiths<R> {
    /// `file` has one hadith on each line: the place of its book in `BOOKS`, its number and its words, with a tab
    /// between them. Its last line is `WHOLE`.
    pub fn new(file: R) -> Result<Self> {
        let mut list = Vec::new();
        let mut words = Vec::new();
        let mut file = BufReader::new(file);
        let mut line = String::new();
        let mut at = 0;
        loop {
            line.clear();
            let start = at;
            at += file.read_line(&mut line).context("the hadith file is broken")? as u64;
            if line == WHOLE {
                break;
            }
            let mut parts = line.trim_end().splitn(3, '\t');
            let (Some(book), Some(number), Some(said)) = (parts.next(), parts.next(), parts.next()) else {
                bail!("the hadith file is broken");
            };
            let book: u8 = book.parse().context("the hadith file is broken")?;
            ensure!(usize::from(book) < BOOKS.len(), "the hadith file is broken");
            let number = number.parse().context("the hadith file is broken")?;
            let place = start + (said.as_ptr() as usize - line.as_ptr() as usize) as u64;
            list.push(Hadith { book, number, place, bytes: said.len() as u32, first_word: words.len() });
            words.extend(said.split_whitespace().filter_map(hash));
        }
        ensure!(!list.is_empty(), "the hadith file is empty");
        let mut runs = Vec::with_capacity(words.len());
        for (i, h) in list.iter().enumerate() {
            let end = list.get(i + 1).map_or(words.len(), |h| h.first_word);
            runs.extend((h.first_word..end).take((end - h.first_word).saturating_sub(RUN - 1)).map(|at| at as u32));
        }
        words.shrink_to_fit();
        runs.sort_unstable_by_key(|&at| (run_at(&words, at), at));
        Ok(Self { file: Mutex::new(file.into_inner()), list, words, runs })
    }

    /// The hadiths quoted on a page.
    pub fn find(&self, lines: &[Line]) -> Result<Vec<Found>> {
        let page = page_words(lines);
        let mut matches = self.matches(&page);
        matches.sort_by_key(|m| (std::cmp::Reverse(m.same), self.list[m.hadith].book, m.hadith));
        let mut groups: Vec<Vec<Match>> = Vec::new();
        for m in matches {
            let shared = |g: &&mut Vec<Match>| {
                let best = &g[0].page;
                let both = best.end.min(m.page.end).saturating_sub(best.start.max(m.page.start));
                both * 2 > m.page.len()
            };
            match groups.iter_mut().find(shared) {
                Some(g) => g.push(m),
                None => groups.push(vec![m]),
            }
        }
        groups.sort_by_key(|g| g[0].page.start);
        groups.iter().map(|g| self.found(g, &page)).collect()
    }

    fn matches(&self, page: &[PageWord]) -> Vec<Match> {
        // For every hadith, where runs of the page stand in it.
        let mut hits: HashMap<usize, Vec<(usize, usize)>> = HashMap::new();
        for (i, w) in page.windows(RUN).enumerate() {
            if w[1..].iter().any(|w| !w.goes_on) {
                continue;
            }
            let hash = run(&[w[0].hash, w[1].hash, w[2].hash]);
            let from = self.runs.partition_point(|&at| run_at(&self.words, at) < hash);
            let places = self.runs[from..].iter().take_while(|&&at| run_at(&self.words, at) == hash).take(COMMON + 1);
            if places.clone().count() > COMMON {
                continue;
            }
            for &at in places {
                let at = at as usize;
                let hadith = self.list.partition_point(|h| h.first_word <= at) - 1;
                hits.entry(hadith).or_default().push((i, at - self.list[hadith].first_word));
            }
        }
        let mut out = Vec::new();
        for (hadith, hits) in hits {
            // Hits come in page order. One goes on a quotation when it is near its end on both sides.
            let mut open: Vec<Match> = Vec::new();
            for (i, at) in hits {
                let near = |m: &&mut Match| {
                    let (here, there) =
                        ((i + RUN) as isize - m.page.end as isize, (at + RUN) as isize - m.there.end as isize);
                    here > 0
                        && there > 0
                        && here <= (GAP + RUN) as isize
                        && there <= (GAP + RUN) as isize
                        && (i..=m.page.end + GAP)
                            .all(|k| page.get(k).is_none_or(|w| w.goes_on || k >= i + RUN || k <= m.page.start))
                };
                match open.iter_mut().filter(near).max_by_key(|m| m.same) {
                    Some(m) => {
                        m.same += (i + RUN - m.page.end).min(at + RUN - m.there.end).min(RUN);
                        m.page.end = i + RUN;
                        m.there.end = at + RUN;
                    }
                    None => open.push(Match { hadith, page: i..i + RUN, there: at..at + RUN, same: RUN }),
                }
            }
            out.extend(open.into_iter().filter(|m| {
                let words = &page[m.page.clone()];
                // As many names stand between those words.
                let narrators = 2 * words.iter().filter(|w| w.narrating).count();
                let fewest = if words[0].told { FEWEST_TOLD } else { FEWEST };
                m.same >= fewest + narrators && m.same * 3 >= words.len() * 2
            }));
        }
        out
    }

    fn found(&self, group: &[Match], page: &[PageWord]) -> Result<Found> {
        let best = &group[0];
        let mut sources: Vec<Source> = Vec::new();
        for m in group.iter().filter(|m| m.same * 10 >= best.same * 8) {
            let h = &self.list[m.hadith];
            let book = BOOKS[usize::from(h.book)];
            if sources.iter().all(|s| s.book != book) {
                sources.push(Source { book, number: h.number });
            }
        }
        sources.sort_by_key(|s| BOOKS.iter().position(|b| *b == s.book));
        let first = group
            .iter()
            .find(|m| {
                let h = &self.list[m.hadith];
                BOOKS[usize::from(h.book)] == sources[0].book && h.number == sources[0].number
            })
            .unwrap_or(best);
        let h = &self.list[first.hadith];
        let hashes = &self.words[h.first_word + first.there.start..h.first_word + first.there.end];
        let here: Vec<u32> = page[first.page.clone()].iter().map(|w| w.hash).collect();
        let same = in_both(hashes, &here);
        let mut said = vec![0; h.bytes as usize];
        {
            let mut file = self.file.lock().unwrap_or_else(|e| e.into_inner());
            file.seek(SeekFrom::Start(h.place))
                .and_then(|_| file.read_exact(&mut said))
                .context("the hadith file is broken")?;
        }
        let said = std::str::from_utf8(&said).context("the hadith file is broken")?;
        let text = said.split_whitespace().filter(|w| hash(w).is_some());
        let mut words: Vec<_> = text.skip(first.there.start).zip(same).map(|(w, same)| (w.to_owned(), same)).collect();
        // The end of "may God bless him and grant him peace" is not where a hadith starts.
        if let Some(end) = words.iter().take(4).position(|w| w.0 == "وسلم") {
            words.drain(..=end);
        }
        let mut lines: Vec<usize> = page[best.page.clone()].iter().map(|w| w.line).collect();
        lines.dedup();
        Ok(Found { lines, sources, words })
    }
}

/// Which words of `a` are also in `b`, in the same order.
pub(crate) fn in_both(a: &[u32], b: &[u32]) -> Vec<bool> {
    let mut most = vec![vec![0u16; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            most[i][j] = if a[i] == b[j] { most[i + 1][j + 1] + 1 } else { most[i + 1][j].max(most[i][j + 1]) };
        }
    }
    let mut same = vec![false; a.len()];
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            same[i] = true;
            (i, j) = (i + 1, j + 1);
        } else if most[i + 1][j] >= most[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    same
}

fn page_words(lines: &[Line]) -> Vec<PageWord> {
    let verses: HashMap<(usize, usize), ()> = quran_words(lines).into_iter().map(|w| ((w.line, w.word), ())).collect();
    let mut out: Vec<PageWord> = Vec::new();
    let telling = TELLING.map(hash);
    let narrating = NARRATING.map(hash);
    let mut goes_on = false;
    // Words left in which a hadith can start.
    let mut soon = 0;
    for (i, line) in lines.iter().enumerate() {
        goes_on &= i > 0 && line.role == lines[i - 1].role && line.cell == lines[i - 1].cell;
        for (k, word) in line.text.split_whitespace().enumerate() {
            if verses.contains_key(&(i, k)) {
                goes_on = false;
                continue;
            }
            if word.contains(['«', '{', '"', '“', 'ﷺ']) {
                soon = SOON;
            }
            if let Some(hash) = hash(word) {
                let narrating = narrating.contains(&Some(hash));
                out.push(PageWord { line: i, hash, goes_on, told: soon > 0, narrating });
                goes_on = true;
                soon = if telling.contains(&Some(hash)) { SOON } else { soon.saturating_sub(1) };
            }
        }
    }
    out
}

/// A letter in one form for the ways it is often written. `None` for tashkeel, signs and other things.
pub(crate) fn plain(c: char) -> Option<char> {
    match c {
        'أ' | 'إ' | 'آ' | 'ٱ' => Some('ا'),
        'ى' | 'ئ' => Some('ي'),
        'ؤ' => Some('و'),
        'ة' => Some('ه'),
        'ء' => None,
        c => (is_letter(c) && !is_mark(c)).then_some(c),
    }
}

/// A number for the letters of a word, the same for the ways it is often written. `None` for other things.
pub(crate) fn hash(word: &str) -> Option<u32> {
    let mut letters = word.chars().filter_map(plain).peekable();
    letters.peek()?;
    Some(letters.fold(0x811c_9dc5, |hash, c| (hash ^ c as u32).wrapping_mul(0x0100_0193)))
}

fn run_at(words: &[u32], at: u32) -> u32 {
    run(&words[at as usize..][..RUN])
}

fn run(words: &[u32]) -> u32 {
    words.iter().fold(17, |h: u32, &w| (h.rotate_left(11) ^ w).wrapping_mul(0x9E37_79B1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BBox;
    use std::io::Cursor;

    const INTENTIONS: &str = "حدثنا سفيان قال سمعت عمر بن الخطاب يقول سمعت رسول الله صلى الله عليه وسلم يقول إنما الأعمال بالنيات وإنما لكل امرئ ما نوى فمن كانت هجرته إلى دنيا يصيبها";

    fn hadiths() -> Hadiths<Cursor<String>> {
        let mut text = book_from_csv(0, &format!("\u{feff}\"1\",\" {INTENTIONS} \"\n")).unwrap();
        text += &book_from_csv(1, &format!("\"3530\",\" حدثنا مالك {} \"\r\n", &INTENTIONS[13..])).unwrap();
        text += &book_from_csv(7, "\"5\",\"حدثنا سفيان عن نافع عن ابن عمر عن عمر بن الخطاب \"").unwrap();
        Hadiths::new(Cursor::new(text + WHOLE)).unwrap()
    }

    #[test]
    fn a_file_that_is_cut_short_is_refused() {
        let text = book_from_csv(0, "\"1\",\"إنما الأعمال بالنيات\"\n\"2\",\"الدين النصيحة\"\n").unwrap();
        assert!(Hadiths::new(Cursor::new(text.clone() + WHOLE)).is_ok());
        assert!(Hadiths::new(Cursor::new(text)).is_err());
    }

    fn lines(text: &[&str]) -> Vec<Line> {
        text.iter().map(|t| Line::new(BBox::new(0., 0., 1., 1.), *t)).collect()
    }

    #[test]
    fn a_quoted_hadith_is_found_with_its_differences() {
        let page = lines(&["وقال النبي ﷺ: «انما الأعمالُ بالنيّة،", "وإنما لكل امرىءٍ ما نوى» متفق عليه."]);
        let found = hadiths().find(&page).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].lines, [1]);
        let page = lines(&["وقال النبي ﷺ: «انما الأعمالُ بالنياتِ،", "وإنما لكل امرىءٍ ما هوى فمن كانت هجرته» متفق عليه."]);
        let found = hadiths().find(&page).unwrap();
        assert_eq!(found[0].lines, [0, 1]);
        let sources: Vec<_> = found[0].sources.iter().map(|s| (s.book, s.number)).collect();
        assert_eq!(sources, [("bukhari", 1), ("muslim", 3530)]);
        let different: Vec<_> = found[0].words.iter().filter(|w| !w.1).map(|w| w.0.as_str()).collect();
        assert_eq!((found[0].words[0].0.as_str(), different), ("إنما", vec!["نوى"]));
    }

    #[test]
    fn narrators_and_common_phrases_are_no_hadith() {
        let page =
            lines(&["حدثنا سفيان عن نافع عن ابن عمر عن عمر بن الخطاب", "رأى أن لكل امرئ ما نوى فمن كانت له حاجة"]);
        assert_eq!(hadiths().find(&page).unwrap(), []);
    }
}
