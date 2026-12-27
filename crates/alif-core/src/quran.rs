//! Finds verses of the Quran in the text and corrects them from the Tanzil text (Hafs).

use crate::{Line, Role};
use quran_detect::{Config, Detector, EditKind, Match, Preset};
use serde::Serialize;
use std::ops::Range;
use std::sync::OnceLock;

/// Everyday prose shares short phrases with the Quran, so shorter matches need another sign.
const SHOWN_WORDS: usize = 5;
/// From this many words on, a match is corrected without asking.
const SURE_WORDS: usize = 8;

const VERSE_BRACKETS: [char; 4] = ['﴿', '﴾', '{', '}'];
/// The longest stretch of badly read words that is repaired.
const MOST_WORDS: usize = 20;
/// Stands between two kinds of text, which no verse runs over.
const APART: &str = "\n\n";

/// A stretch of text that is from the Quran.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Verse {
    pub surah: u16,
    pub first: u16,
    pub last: u16,
    /// The lines it touches, as places in the list of lines.
    pub lines: Vec<usize>,
    /// Safe to correct without asking a person.
    pub sure: bool,
    /// Whether [`correct`] would change something.
    pub wrong: bool,
    #[serde(skip)]
    parts: Vec<Part>,
}

/// The part of a verse on one line, in bytes of its text.
#[derive(Debug, Clone, PartialEq)]
struct Part {
    line: usize,
    range: Range<usize>,
    /// What to replace, in order.
    edits: Vec<(Range<usize>, String)>,
}

fn detector() -> &'static Detector {
    static DETECTOR: OnceLock<Detector> = OnceLock::new();
    DETECTOR.get_or_init(|| Detector::new(Config::preset(Preset::Balanced)))
}

/// The text of a page, where its lines stand in it, and what is quoted from the Quran.
fn quotes_in(lines: &[Line]) -> (String, Vec<(usize, Range<usize>)>, Vec<Quote>) {
    // One text, so that a verse is found over the ends of lines. An empty line keeps two kinds of text apart.
    let mut text = String::new();
    let mut places: Vec<(usize, Range<usize>)> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if matches!(line.role, Role::Header | Role::PageNumber | Role::Figure) {
            continue;
        }
        if let Some((before, _)) = places.last() {
            text.push_str(if lines[*before].role == line.role && lines[*before].cell == line.cell {
                "\n"
            } else {
                APART
            });
        }
        let start = text.len();
        text.push_str(&line.text);
        places.push((i, start..text.len()));
    }
    let quotes = whole_quotes(&text, detector().identify(&text).iter().map(Quote::new).collect());
    (text, places, quotes)
}

/// A word of the Quran on a page.
#[derive(Debug, Clone, PartialEq)]
pub struct QuranWord {
    pub line: usize,
    /// Which word of the line, counted from 0.
    pub word: usize,
    /// The word with all its tashkeel, when it has the letters of the Quran.
    pub vowelled: Option<String>,
}

/// The words of the verses on a page that are long enough to be sure of.
pub fn quran_words(lines: &[Line]) -> Vec<QuranWord> {
    let (text, places, quotes) = quotes_in(lines);
    let sure = grow(&quotes, |q| q.words.len() >= SURE_WORDS || in_verse_brackets(&text, q));
    let letters = |s: &str| bare(s).chars().filter(|c| c.is_alphabetic()).map(plain).collect::<String>();
    let mut out = Vec::new();
    for (quote, _) in quotes.iter().zip(sure).filter(|(_, sure)| *sure) {
        let inside: Vec<(usize, usize, &str)> = places
            .iter()
            .flat_map(|(line, place)| {
                let all = words(&text[place.clone()]).enumerate();
                all.map(move |(k, w)| (*line, k, place.start + w.start..place.start + w.end))
            })
            .filter(|(_, _, w)| w.start < quote.range.end && quote.range.start < w.end)
            .map(|(line, k, w)| (line, k, &text[w]))
            .filter(|(_, _, w)| w.contains(char::is_alphabetic))
            .collect();
        let right = &quran()[quote.words.clone()];
        let paired = inside.len() == right.len();
        out.extend(inside.iter().enumerate().map(|(n, (line, word, read))| QuranWord {
            line: *line,
            word: *word,
            vowelled: right.get(n).filter(|r| paired && letters(&r.text) == letters(read)).map(|r| r.text.clone()),
        }));
    }
    out
}

/// The verses among the lines of a page, in reading order.
pub fn find_verses(lines: &[Line]) -> Vec<Verse> {
    let (text, places, quotes) = quotes_in(lines);
    let shown = grow(&quotes, |q| q.words.len() >= SHOWN_WORDS || in_verse_brackets(&text, q));
    let sure = grow(&quotes, |q| q.words.len() >= SURE_WORDS || in_verse_brackets(&text, q));
    let verse = |(k, quote): (usize, &Quote)| {
        let parts = parts_of(quote, &places);
        let (first, last) = quote.verses();
        let wrong = parts.iter().any(|p| {
            let line = &lines[p.line];
            let ranges = std::slice::from_ref(&p.range);
            !p.edits.is_empty() || !line.reviewed && settled(line, ranges).len() < line.doubts.len()
        });
        Verse {
            surah: first.0,
            first: first.1,
            last: if last.0 == first.0 { last.1 } else { first.1 },
            lines: parts.iter().map(|p| p.line).collect(),
            sure: sure[k] && quote.same_words,
            wrong,
            parts,
        }
    };
    quotes.iter().enumerate().filter(|(k, _)| shown[*k]).map(verse).collect()
}

/// Puts the right words in the lines and clears the marks of unsure words there. Returns the changed lines.
pub fn correct<'a>(lines: &mut [Line], verses: impl IntoIterator<Item = &'a Verse>) -> Vec<usize> {
    let mut parts: Vec<&Part> = verses.into_iter().flat_map(|v| &v.parts).collect();
    parts.sort_by_key(|p| (p.line, p.range.start));
    let mut changed = Vec::new();
    for parts in parts.chunk_by(|a, b| a.line == b.line) {
        let line = &mut lines[parts[0].line];
        let before = line.clone();
        let ranges: Vec<_> = parts.iter().map(|p| p.range.clone()).collect();
        line.doubts = settled(line, &ranges);
        if words(&line.text).all(|w| is_within(&w, &ranges)) {
            line.confidence = 1.0;
        }
        for (range, new) in parts.iter().flat_map(|p| &p.edits).rev() {
            line.text.replace_range(range.clone(), new);
        }
        if line.text != before.text {
            line.text = line.text.trim().to_owned();
        }
        if *line != before {
            changed.push(parts[0].line);
        }
    }
    changed
}

/// Corrects the verses of a page that was just read, as far as that is safe without a person.
pub fn correct_sure(lines: &mut [Line]) {
    let mut verses = find_verses(lines);
    verses.retain(|v| v.sure);
    if verses.is_empty() || lines.iter().any(|l| speaks_of_readings(&l.text)) {
        return;
    }
    // Clearly read words that differ as the readings of the Quran do may be what the author wrote.
    let mut kept = Vec::new();
    for part in verses.iter_mut().flat_map(|v| &mut v.parts) {
        let line = &lines[part.line];
        part.edits.retain(|(range, new)| {
            let place = words(&line.text).position(|w| w.start < range.end && range.start < w.end);
            let Some(place) = place.map(|p| p as u32).filter(|p| !line.doubts.contains(p)) else { return true };
            let old = &line.text[range.clone()];
            let other_reading =
                spelling(old) != spelling(new) && skeleton(old) == skeleton(new) && !lost_small_alef(old, new);
            if other_reading {
                kept.push((part.line, place));
            }
            !other_reading
        });
    }
    correct(lines, &verses);
    for (line, place) in kept {
        lines[line].doubts.push(place);
        lines[line].doubts.sort_unstable();
    }
}

/// Whether a word differs only by an alef that the Uthmani script writes small, which is easily overlooked. A
/// word that stands elsewhere in the Quran, such as «مَلِكِ» for «مَالِكِ», may be meant as it is.
fn lost_small_alef(read: &str, right: &str) -> bool {
    let word = in_order(read.trim_matches(|c: char| !c.is_alphabetic() && !is_mark(c)));
    let without = |(at, _): (usize, &str)| format!("{}{}", &right[..at], &right[at + 'ا'.len_utf8()..]);
    right.match_indices("\u{64E}ا").any(|(at, m)| without((at + '\u{64E}'.len_utf8(), m)) == word)
        && !quran().iter().any(|w| bare(&w.text) == bare(&word))
}

/// Whether a text is about the readings of the Quran, which quote verses in other words on purpose.
fn speaks_of_readings(text: &str) -> bool {
    const SIGNS: [&str; 8] = ["قرأ", "وقرأ", "قراءة", "القراءة", "القراءات", "ورش", "قالون", "الكسائي"];
    text.split(|c: char| !c.is_alphabetic() && !is_mark(c)).any(|w| SIGNS.contains(&bare(w).as_str()))
}

/// The letters without what books spell in more than one way: hamza on alef, a small alef, and the final yeh.
fn spelling(word: &str) -> String {
    let word = bare(&word.replace('\u{670}', "ا")).replace(['أ', 'إ', 'آ', 'ٱ'], "ا").replace("ىا", "ى");
    match word.strip_suffix('ي') {
        Some(rest) => format!("{rest}ى"),
        None => word,
    }
}

/// The letters as they were first written, without dots, alef and hamza, in which most readings agree.
fn skeleton(word: &str) -> String {
    let mut out: String = bare(word)
        .chars()
        .filter_map(|c| match c {
            'ا' | 'أ' | 'إ' | 'آ' | 'ٱ' | 'ء' => None,
            'ب' | 'ت' | 'ث' | 'ن' | 'ي' | 'ئ' | 'ى' => Some('ى'),
            'ج' | 'خ' => Some('ح'),
            'ذ' => Some('د'),
            'ز' => Some('ر'),
            'ش' => Some('س'),
            'ض' => Some('ص'),
            'ظ' => Some('ط'),
            'غ' => Some('ع'),
            'ق' => Some('ف'),
            'ؤ' => Some('و'),
            'ة' => Some('ه'),
            c => Some(c),
        })
        .collect();
    // At the end of a word these have their own shapes.
    if bare(word).ends_with('ن') {
        out.pop();
        out.push('ن');
    }
    out
}

/// A stretch of the text and the words of the Quran it stands for.
#[derive(Debug, Clone)]
struct Quote {
    range: Range<usize>,
    words: Range<usize>,
    /// Other places in the Quran with the same words.
    elsewhere: Vec<Range<usize>>,
    edits: Vec<(Range<usize>, String)>,
    /// A book printed without vowel marks stays without them.
    vowelled: bool,
    /// No word is put in or taken out. A quotation may leave words out on purpose.
    same_words: bool,
}

impl Quote {
    fn new(m: &Match) -> Self {
        let marks = m.text.chars().filter(|&c| is_mark(c)).count();
        let letters = m.text.chars().filter(|c| c.is_alphabetic()).count();
        let vowelled = marks * 10 >= letters * 4;
        let edits = m.edits.iter().filter_map(|e| Some((e.start..e.end, replacement(&e.before, &e.after, vowelled)?)));
        Self {
            range: m.start..m.end,
            words: m.reference_start..m.reference_end,
            elsewhere: m.reference_alternatives.iter().map(|r| r.reference_start..r.reference_end).collect(),
            edits: edits.collect(),
            vowelled,
            same_words: !m
                .edits
                .iter()
                .filter(|e| !run_together(&e.before, &e.after))
                .flat_map(|e| &e.kinds)
                .any(|k| matches!(k, EditKind::Missing | EditKind::Extra | EditKind::Substitution)),
        }
    }

    /// The surah and number of its first and last verse.
    fn verses(&self) -> ((u16, u16), (u16, u16)) {
        let of = |word: usize| quran()[word.min(quran().len() - 1)].verse;
        (of(self.words.start), of(self.words.end.saturating_sub(1)))
    }

    fn places(&self) -> impl Iterator<Item = &Range<usize>> {
        std::iter::once(&self.words).chain(&self.elsewhere)
    }
}

struct Word {
    text: String,
    verse: (u16, u16),
}

/// Every word of the Quran, counted the way the detector counts them.
fn quran() -> &'static [Word] {
    static WORDS: OnceLock<Vec<Word>> = OnceLock::new();
    WORDS.get_or_init(|| {
        let mut words = Vec::with_capacity(78_000);
        for line in include_str!("../data/quran-simple-plain.txt").lines() {
            let mut parts = line.splitn(3, '|');
            let (Some(surah), Some(verse), Some(text)) = (parts.next(), parts.next(), parts.next()) else { continue };
            let (Ok(surah), Ok(verse)) = (surah.parse(), verse.parse()) else { continue };
            // The text gives the opening words of a surah with its first verse, although they are not part of it.
            let opening = if verse == 1 && surah != 1 && surah != 9 { 4 } else { 0 };
            for word in text.split_whitespace().skip(opening) {
                let text = in_order(&word.replace(|c| matches!(c, '\u{6d6}'..='\u{6ed}'), ""));
                if text.chars().any(char::is_alphabetic) {
                    words.push(Word { text, verse: (surah, verse) });
                }
            }
        }
        words
    })
}

/// Joins the quotes that follow each other in the Quran, and takes in badly read words between them, and
/// between them and the brackets around the verse.
fn whole_quotes(text: &str, quotes: Vec<Quote>) -> Vec<Quote> {
    let mut whole: Vec<Quote> = Vec::new();
    for quote in quotes {
        match whole.last_mut().and_then(|before| join(text, before, &quote)) {
            Some(joined) => *whole.last_mut().expect("there was one") = joined,
            None => whole.push(quote),
        }
    }
    let ends: Vec<(usize, usize)> = (0..whole.len())
        .map(|k| {
            let before = if k == 0 { 0 } else { whole[k - 1].range.end };
            (before, whole.get(k + 1).map_or(text.len(), |q| q.range.start))
        })
        .collect();
    for (quote, (from, to)) in whole.iter_mut().zip(ends) {
        // Whole verses more, as many as fit between here and the bracket.
        let verse = |word: usize| quran().get(word).map(|w| w.verse);
        let starts = (0..quote.words.start).rev().filter(|&w| w == 0 || verse(w - 1) != verse(w));
        // Without a bracket, the verse can still begin or end with a line.
        let before = &text[from..quote.range.start];
        let mark = before.rmatch_indices(VERSE_BRACKETS).map(|(at, mark)| from + at + mark.len()).next();
        let line = before.rfind('\n').map(|at| from + at + 1).or((from == 0).then_some(0));
        let found = mark.into_iter().chain(line).find_map(|open| {
            starts.clone().take_while(|w| quote.words.start - w <= MOST_WORDS).find_map(|start| {
                repair(text, open..quote.range.start, start..quote.words.start, quote.vowelled)
                    .map(|e| (open, start, e))
            })
        });
        if let Some((open, start, edits)) = found {
            quote.range.start = open + text[open..].len() - text[open..].trim_start().len();
            quote.words.start = start;
            quote.edits.splice(0..0, edits);
        }
        let ends = (quote.words.end + 1..=quran().len()).filter(|&w| verse(w) != verse(w - 1));
        let after = &text[quote.range.end..to];
        let mark = after.find(VERSE_BRACKETS).map(|at| quote.range.end + at);
        let line = after.find('\n').map(|at| quote.range.end + at).or((to == text.len()).then_some(to));
        let found = mark.into_iter().chain(line).find_map(|close| {
            ends.clone().take_while(|w| w - quote.words.end <= MOST_WORDS).find_map(|end| {
                repair(text, quote.range.end..close, quote.words.end..end, quote.vowelled).map(|e| (close, end, e))
            })
        });
        if let Some((close, end, edits)) = found {
            quote.range.end += text[quote.range.end..close].trim_end().len();
            quote.words.end = end;
            quote.edits.extend(edits);
        }
    }
    whole
}

fn join(text: &str, a: &Quote, b: &Quote) -> Option<Quote> {
    let pairs = a.places().flat_map(|x| b.places().map(move |y| (x, y)));
    let (x, y) = pairs.filter(|(x, y)| x.end <= y.start).min_by_key(|(x, y)| y.start - x.end)?;
    let between = repair(text, a.range.end..b.range.start, x.end..y.start, a.vowelled)?;
    Some(Quote {
        range: a.range.start..b.range.end,
        words: x.start..y.end,
        elsewhere: Vec::new(),
        edits: a.edits.iter().cloned().chain(between).chain(b.edits.iter().cloned()).collect(),
        vowelled: a.vowelled,
        same_words: a.same_words && b.same_words,
    })
}

/// The changes that turn a stretch of text into `right`, or `None` if it does not look like those words at all.
fn repair(text: &str, range: Range<usize>, right: Range<usize>, vowelled: bool) -> Option<Vec<(Range<usize>, String)>> {
    let part = &text[range.clone()];
    if right.len() > MOST_WORDS || part.contains(APART) {
        return None;
    }
    // Marks around the words, such as verse numbers, stay where they are.
    let read: Vec<Range<usize>> = words(part)
        .filter_map(|w| {
            let word = &part[w.clone()];
            let from = word.find(char::is_alphabetic)?;
            let to = word.trim_end_matches(|c: char| !c.is_alphabetic() && !is_mark(c)).len();
            Some(range.start + w.start + from..range.start + w.start + to)
        })
        .collect();
    let right = &quran()[right];
    if read.is_empty() && right.is_empty() {
        return Some(Vec::new());
    }
    if read.is_empty() || right.is_empty() || read.len() > MOST_WORDS {
        return None;
    }
    let letters = |s: &str| -> Vec<char> { bare(s).chars().filter(|c| c.is_alphabetic()).map(plain).collect() };
    let a: Vec<Vec<char>> = read.iter().map(|r| letters(&text[r.clone()])).collect();
    let b: Vec<Vec<char>> = right.iter().map(|w| letters(&w.text)).collect();
    // The cheapest way to pair the words. A word can also be cut in two, or two can run together.
    const STEPS: [(usize, usize); 5] = [(1, 1), (1, 2), (2, 1), (1, 0), (0, 1)];
    let mut best = vec![vec![(usize::MAX, (0, 0)); b.len() + 1]; a.len() + 1];
    best[0][0].0 = 0;
    for i in 0..=a.len() {
        for j in 0..=b.len() {
            for (x, y) in STEPS {
                if x > i || y > j || best[i - x][j - y].0 == usize::MAX {
                    continue;
                }
                let cost = best[i - x][j - y].0 + distance(&a[i - x..i].concat(), &b[j - y..j].concat());
                if cost < best[i][j].0 {
                    best[i][j] = (cost, (x, y));
                }
            }
        }
    }
    let count = |w: &[Vec<char>]| w.iter().map(Vec::len).sum::<usize>();
    if best[a.len()][b.len()].0 * 2 > count(&a).max(count(&b)) {
        return None;
    }
    let mut edits = Vec::new();
    let (mut i, mut j) = (a.len(), b.len());
    while i + j > 0 {
        let (x, y) = best[i][j].1;
        let new = right[j - y..j].iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
        (i, j) = (i - x, j - y);
        if x == 0 {
            // A lost word goes before the next one, or after the last.
            let new = if vowelled { new } else { bare(&new) };
            edits.push(match read.get(i) {
                Some(next) => (next.start..next.start, new + " "),
                None => (read[i - 1].end..read[i - 1].end, format!(" {new}")),
            });
            continue;
        }
        let old = read[i].start..read[i + x - 1].end;
        if let Some(new) = replacement(&text[old.clone()], &new, vowelled) {
            edits.push((old, new));
        }
    }
    edits.reverse();
    Some(edits)
}

/// How many letters must change to get from one word to the other.
fn distance(a: &[char], b: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut corner = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let new = (corner + usize::from(x != y)).min(row[j] + 1).min(row[j + 1] + 1);
            corner = std::mem::replace(&mut row[j + 1], new);
        }
    }
    row[b.len()]
}

/// Copies of the Quran write «يَا بُنَيَّ» as one word, with a small alef that is easily overlooked.
fn run_together(old: &str, new: &str) -> bool {
    let letters = |s: &str| -> Vec<char> { bare(s).chars().filter(|c| c.is_alphabetic()).map(plain).collect() };
    let (old, new) = (letters(old), letters(new));
    old.len() > 2 && distance(&old, &new) <= 1
}

/// What to write instead of `old`, or `None` if it can stay.
fn replacement(old: &str, new: &str, vowelled: bool) -> Option<String> {
    if vowelled {
        return (in_order(old) != in_order(new)).then(|| new.to_owned());
    }
    (bare(old) != bare(new)).then(|| bare(new))
}

/// The quotes that `good` accepts, and those from the verses next to an accepted one.
fn grow(quotes: &[Quote], good: impl Fn(&Quote) -> bool) -> Vec<bool> {
    let accepted: Vec<bool> = quotes.iter().map(good).collect();
    let near = |a: &Quote, b: &Quote| {
        let ((a0, a1), (b0, b1)) = (a.verses(), b.verses());
        a0.0 == b0.0 && b0.1 <= a1.1 + 1 && a0.1 <= b1.1 + 1
    };
    let follows = |q: &Quote| quotes.iter().zip(&accepted).any(|(a, &ok)| ok && near(a, q));
    quotes.iter().zip(&accepted).map(|(q, &ok)| ok || follows(q)).collect()
}

/// Books print verses between ﴿ ﴾, and some between braces.
fn in_verse_brackets(text: &str, q: &Quote) -> bool {
    let before = text[..q.range.start].trim_end();
    let after = text[q.range.end..].trim_start();
    before.ends_with(VERSE_BRACKETS) || after.starts_with(VERSE_BRACKETS)
}

fn parts_of(quote: &Quote, places: &[(usize, Range<usize>)]) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut done = 0;
    for (line, place) in places {
        let (start, end) = (quote.range.start.max(place.start), quote.range.end.min(place.end));
        if start >= end {
            continue;
        }
        let mut edits = Vec::new();
        for (k, (range, new)) in quote.edits.iter().enumerate() {
            let (a, b) = (range.start.max(start), range.end.min(end));
            let inserted = range.is_empty() && k >= done && (start..=end).contains(&a);
            if a < b || inserted {
                // A word broken over two lines goes whole on the first.
                let new = if k >= done { new.clone() } else { String::new() };
                edits.push((a - place.start..b.max(a) - place.start, new));
                done = done.max(k + 1);
            }
        }
        parts.push(Part { line: *line, range: start - place.start..end - place.start, edits });
    }
    parts
}

/// The unsure words of a line that are still unsure when the words in `ranges` are known to be right.
/// Unsure words that are no longer in the text count as settled.
fn settled(line: &Line, ranges: &[Range<usize>]) -> Vec<u32> {
    let mut now = words(&line.text);
    let mut left = Vec::new();
    for (i, word) in line.ocr_text.split_whitespace().enumerate() {
        let rest = now.clone();
        let Some(found) = now.find(|r| &line.text[r.clone()] == word) else {
            now = rest;
            continue;
        };
        if line.doubts.contains(&(i as u32)) && !is_within(&found, ranges) {
            left.push(i as u32);
        }
    }
    left
}

fn is_within(word: &Range<usize>, ranges: &[Range<usize>]) -> bool {
    ranges.iter().any(|r| r.start < word.end && word.start < r.end)
}

fn words(text: &str) -> impl Iterator<Item = Range<usize>> + Clone + '_ {
    text.split_whitespace().map(move |w| {
        let start = w.as_ptr() as usize - text.as_ptr() as usize;
        start..start + w.len()
    })
}

fn is_mark(c: char) -> bool {
    matches!(c, '\u{64b}'..='\u{65f}' | '\u{670}' | '\u{6d6}'..='\u{6ed}')
}

fn bare(text: &str) -> String {
    text.chars().filter(|&c| !is_mark(c) && c != 'ـ').collect()
}

/// Puts the marks on each letter in the usual order, vowels before the shadda.
fn in_order(text: &str) -> String {
    let mut chars: Vec<char> = text.chars().collect();
    chars.chunk_by_mut(|a, b| is_mark(*a) && is_mark(*b)).for_each(<[char]>::sort_unstable);
    chars.into_iter().collect()
}

/// Folds the ways of writing the same letter.
fn plain(c: char) -> char {
    match c {
        'أ' | 'إ' | 'آ' | 'ٱ' => 'ا',
        'ى' | 'ئ' | 'ی' => 'ي',
        'ة' => 'ه',
        'ؤ' => 'و',
        c => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BBox;

    fn lines(texts: &[&str]) -> Vec<Line> {
        texts.iter().map(|t| Line::new(BBox::new(0., 0., 1., 1.), *t)).collect()
    }

    fn corrected(texts: &[&str]) -> Vec<String> {
        let mut l = lines(texts);
        correct_sure(&mut l);
        l.into_iter().map(|l| l.text).collect()
    }

    #[test]
    fn a_vowelled_verse_over_two_lines_is_corrected() {
        let read = ["ثم قال تعالى وَنَادَى نُوعُ رَّبَُّ فقَالَ رَبِّ إِنَّ أَبْنِي مِنْ أَهْلِي وَإِنَّ وَعْدَكَ الْحَقُّ وَأَنتَ أَحْكَمُ", "الْحَٰكِمِينَ، أي أعدلهم"];
        let right =
            ["ثم قال تعالى وَنَادَىٰ نُوحٌ رَبَّهُ فَقَالَ رَبِّ إِنَّ ابْنِي مِنْ أَهْلِي وَإِنَّ وَعْدَكَ الْحَقُّ وَأَنْتَ أَحْكَمُ", "الْحَاكِمِينَ، أي أعدلهم"];
        assert_eq!(corrected(&read), right);
        let l = lines(&right);
        let found = find_verses(&l);
        assert_eq!((found[0].surah, found[0].first, found[0].last, found[0].wrong), (11, 45, 45, false));
        assert_eq!(found[0].lines, [0, 1]);
    }

    #[test]
    fn a_plain_verse_stays_plain() {
        let read = "وقيل يا أرض ابلعي ماءك ويا سماء أقلعي وغيض الماء وقضي الأمر واستوت علي الجودي";
        assert_eq!(corrected(&[read]), [read.replace("علي ", "على ")]);
    }

    #[test]
    fn a_word_broken_over_two_lines_goes_on_the_first() {
        let read = ["إن الله يأمر بالعدل والإحسان وإيتاء ذي القر", "بى وينهى عن الفحشاء والمنكر والبغي"];
        let right = ["إن الله يأمر بالعدل والإحسان وإيتاء ذي القربى", "وينهى عن الفحشاء والمنكر والبغي"];
        assert_eq!(corrected(&read), right);
    }

    #[test]
    fn everyday_phrases_are_left_alone() {
        let prose = ["فَإِذَا كَانَ يَوْمَ", "الْقِيَامَةِ مِنْ كُلِّ أُمَّةٍ", "ما كان ينبغي له على أن لا يفعل"];
        assert!(find_verses(&lines(&prose)).is_empty());
    }

    #[test]
    fn another_reading_is_not_changed_without_asking() {
        let read = "الْحَمْدُ لِلَّهِ رَبِّ الْعَالَمِينَ الرَّحْمَٰنِ الرَّحِيمِ مَلِكِ يَوْمِ الدِّينِ إِيَّاكَ نَعْبُدُ وَإِيَّاكَ نَسْتَعِينُ";
        let mut l = lines(&[read]);
        correct_sure(&mut l);
        assert_eq!((l[0].text.as_str(), &l[0].doubts[..]), (read, &[6][..]));
        assert!(find_verses(&l)[0].wrong);
        // A word that was hard to read is more likely misread.
        l[0].doubts = vec![6];
        correct_sure(&mut l);
        assert_eq!((l[0].text.as_str(), l[0].doubts.len()), (&*read.replace("مَلِكِ", "مَالِكِ"), 0));
        // The small alef of the Uthmani script was overlooked.
        let right = "قُلْ يَا أَيُّهَا الْكَافِرُونَ لَا أَعْبُدُ مَا تَعْبُدُونَ وَلَا أَنْتُمْ عَابِدُونَ مَا أَعْبُدُ";
        assert_eq!(corrected(&[&right.replace("الْكَافِرُونَ", "الْكَفِرُونَ")]), [right]);
        let about = ["وقرأ نافع", &read.replace("نَعْبُدُ", "يُعْبَدُ")];
        assert_eq!(corrected(&about), about);
    }

    #[test]
    fn the_words_of_a_verse_come_with_their_tashkeel() {
        let l = lines(&["قال تعالى: ﴿قل يا أيها الكافرون", "لا أعبد ما تعبدون﴾ صدق الله"]);
        let found = quran_words(&l);
        assert_eq!(found.len(), 8);
        assert_eq!((found[3].line, found[3].word, found[3].vowelled.as_deref()), (0, 5, Some("الْكَافِرُونَ")));
        assert_eq!((found[7].line, found[7].word, found[7].vowelled.as_deref()), (1, 3, Some("تَعْبُدُونَ")));
    }

    #[test]
    fn a_word_printed_together_is_not_a_lost_one() {
        let mut lines = lines(&[
            "﴿ وَقَالَ أَرْكَبُواْ فِيهَا بِسْرِ اللَّهِ يَجْرِنَهَا وَمُرْسَهَا إِنَّ رَبِّي لَغَفُورٌ رَّحِيمٌ وَهِىَ تَجْرِى بِهِمْ فِي",
            "مَوْجٍ كَالْجِبَالِ وَنَادَى نُوحُ ابْنَهُ وَكَانَ فِي مَعْزِلٍ يَبُنَيَّ أَرْكَب مَّعَنَا وَلَا تَكُن مَّعَ الْكَفِرِينَ ﴾",
        ]);
        correct_sure(&mut lines);
        assert!(lines[0].text.contains("بِسْمِ اللَّهِ مَجْرَاهَا وَمُرْسَاهَا"), "{}", lines[0].text);
        assert!(lines[1].text.contains("مَعْزِلٍ يَا بُنَيَّ ارْكَبْ"), "{}", lines[1].text);
    }

    #[test]
    fn short_verses_need_their_brackets() {
        assert!(find_verses(&lines(&["قل هو الله أحد"])).is_empty());
        let found = find_verses(&lines(&["قال ﴿قل هو الله أحد﴾ وسكت"]));
        assert_eq!((found[0].surah, found[0].sure, found[0].wrong), (112, true, false));
    }

    #[test]
    fn words_left_out_are_not_put_in_without_asking() {
        let read = "وقيل يا أرض ابلعي ماءك ويا سماء وغيض الماء وقضي الأمر واستوت على الجودي";
        let mut l = lines(&[read]);
        let found = find_verses(&l);
        assert!(found[0].wrong && !found[0].sure, "{found:?}");
        correct(&mut l, &found);
        assert_eq!(l[0].text, read.replace("ويا سماء ", "ويا سماء أقلعي "));
    }

    #[test]
    fn unsure_words_in_a_verse_are_settled() {
        let mut l = lines(&["قال صلى إن الله يأمر بالعدل والإحسان وإيتاء ذي القربى"]);
        l[0].doubts = vec![1, 4, 9];
        assert!(find_verses(&l)[0].wrong);
        correct_sure(&mut l);
        assert_eq!(l[0].doubts, [1]);
        assert!(!find_verses(&l)[0].wrong);
    }

    #[test]
    fn words_are_counted_as_the_detector_counts_them() {
        assert_eq!(quran().len(), 77_800);
        for words in (0..quran().len()).step_by(997).map(|w| w..w + 6).chain([quran().len() - 6..quran().len()]) {
            let text = quran()[words.clone()].iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
            let found = detector().identify(&text);
            assert!(found.iter().any(|m| Quote::new(m).places().any(|p| *p == words)), "{words:?} {text}");
        }
    }

    #[test]
    fn badly_read_words_inside_a_verse_are_repaired() {
        let read = [
            "الْحَاكِمِينَ﴿) قَالَ يَنُوحُ إِنَّهُ َيْسَ مِنْ أَهْلِلكَ إِنَّهمُ عَمَلُ َيْرُ َاِج",
            "فَلا تَتَلْن مَا لَيْسَ لَكَ بِهِ عِلْمٌ إِنِّي أَعِظُكَ أَنْ تَكُونَ مِنَ الْجَاهِلِينَ",
        ];
        let right = [
            "الْحَاكِمِينَ﴿) قَالَ يَا نُوحُ إِنَّهُ لَيْسَ مِنْ أَهْلِكَ إِنَّهُ عَمَلٌ غَيْرُ صَالِحٍ",
            "فَلَا تَسْأَلْنِ مَا لَيْسَ لَكَ بِهِ عِلْمٌ إِنِّي أَعِظُكَ أَنْ تَكُونَ مِنَ الْجَاهِلِينَ",
        ];
        assert_eq!(corrected(&read), right);
    }

    #[test]
    fn words_between_two_parts_of_a_verse_stay() {
        let read = "قال وقيل يا أرض ابلعي ماءك ويا سماء إلى قوله واستوت على الجودي وقيل بعدا للقوم الظالمين";
        assert_eq!(corrected(&[read]), [read]);
        let read = "وقضي الأمر أي هلك من هلك منهم واستوت على الجودي وقيل بعدا للقوم الظالمين";
        assert_eq!(corrected(&[read]), [read]);
    }
}
