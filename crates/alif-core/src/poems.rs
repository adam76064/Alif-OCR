//! Finds the verses of a page in collections of poetry that the person added, to show who wrote them and where the
//! page differs. A collection can be larger than the memory of a small computer, so it stays in its file.

use crate::hadith::{in_both, plain};
use crate::paragraphs::part_halves;
use crate::spelling::is_mark;
use crate::{Line, Role};
use anyhow::{ensure, Context, Result};
use serde::Serialize;
use std::fs::File;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Mutex;

/// A verse is looked up by the letters at the start and at the end of its halves. Spaces are often wrong in
/// collections, and one misread letter leaves the other three keys whole.
const KEY: usize = 7;
/// Verses with the same key that are compared at most.
const MOST: usize = 200;
/// How much of a half must be the same.
const ALIKE: f32 = 0.7;
/// Keys between two of those that are held in memory.
const STEP: usize = 512;
/// A key and the place of its verse.
const ENTRY: usize = 8;
/// The end of the file: how many bytes of verses, how many keys, how many verses, and `MARK`.
const END: usize = 32;
const MARK: &[u8; 8] = b"alifpoem";
const BROKEN: &str = "the poetry collection is broken";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Poem {
    pub poet: String,
    pub title: String,
    pub verses: Vec<[String; 2]>,
}

impl Poem {
    /// From lines that each hold a verse, its halves parted by stars, dots or a tab, or half a verse.
    pub fn new<'a>(poet: &str, title: &str, lines: impl IntoIterator<Item = &'a str>) -> Self {
        let mut verses = Vec::new();
        let mut first: Option<String> = None;
        for line in lines {
            let mut line = tidy(line);
            part_halves(&mut line);
            match (line.split_once('\t'), first.take()) {
                (Some((a, b)), _) => verses.push([a.trim().to_owned(), b.trim().to_owned()]),
                (None, before) if line.is_empty() => first = before,
                (None, Some(before)) => verses.push([before, line]),
                (None, None) => first = Some(line),
            }
        }
        Self { poet: tidy(poet).replace('\t', " "), title: tidy(title).replace('\t', " "), verses }
    }
}

/// Without what websites leave in a text: marks in square brackets, stretched letters and spaces.
fn tidy(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut inside = false;
    for c in text.chars() {
        match c {
            '[' => inside = true,
            ']' => inside = false,
            'ـ' => {}
            c if !inside => out.push(c),
            _ => {}
        }
    }
    let halves = out.split('\t').map(|h| h.split_whitespace().collect::<Vec<_>>().join(" "));
    halves.collect::<Vec<_>>().join("\t").trim().to_owned()
}

fn letters(text: &str) -> Vec<char> {
    text.chars().filter_map(plain).collect()
}

fn keys(halves: [&[char]; 2]) -> impl Iterator<Item = u32> + '_ {
    let long = halves.into_iter().filter(|h| h.len() >= KEY);
    long.flat_map(|h| [&h[..KEY], &h[h.len() - KEY..]]).enumerate().map(|(i, part)| {
        // The start of a half is not looked for at an end.
        part.iter().fold(0x811c_9dc5 ^ (i as u32 % 2), |hash, c| (hash ^ *c as u32).wrapping_mul(0x0100_0193))
    })
}

/// Writes a collection file, and tells how many verses it has.
pub fn write_poems(poems: impl Iterator<Item = Result<Poem>>, to: &Path) -> Result<usize> {
    let part = to.with_extension("part");
    let written = write_to(poems, &part);
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    let verses = written?;
    std::fs::rename(&part, to).with_context(|| format!("cannot save {}", to.display()))?;
    Ok(verses)
}

fn write_to(poems: impl Iterator<Item = Result<Poem>>, to: &Path) -> Result<usize> {
    let mut out = BufWriter::new(File::create(to).with_context(|| format!("cannot save {}", to.display()))?);
    let mut index: Vec<(u32, u32)> = Vec::new();
    let (mut at, mut verses) = (0u64, 0u64);
    for poem in poems {
        let poem = poem?;
        if poem.verses.is_empty() {
            continue;
        }
        let head = at;
        let mut put = |line: String| -> Result<u32> {
            let place = u32::try_from(at).context("the poetry collection is too large")?;
            out.write_all(line.as_bytes())?;
            at += line.len() as u64;
            Ok(place)
        };
        put(format!("{}\t{}\n", poem.poet, poem.title))?;
        for [first, second] in &poem.verses {
            let place = put(format!("{first}\t{second}\t{head}\n"))?;
            index.extend(keys([&letters(first), &letters(second)]).map(|key| (key, place)));
            verses += 1;
        }
    }
    ensure!(verses > 0, "no poems were found in the file");
    index.sort_unstable();
    for (key, place) in &index {
        out.write_all(&key.to_le_bytes())?;
        out.write_all(&place.to_le_bytes())?;
    }
    for number in [at, index.len() as u64, verses] {
        out.write_all(&number.to_le_bytes())?;
    }
    out.write_all(MARK)?;
    out.flush()?;
    Ok(verses as usize)
}

/// A collection, ready to be searched.
pub struct Poems {
    file: Mutex<File>,
    /// Where the index begins, after the verses.
    index: u64,
    entries: usize,
    /// Every key at a multiple of `STEP`.
    some_keys: Vec<u32>,
    pub verses: usize,
}

/// A verse of a page that is in a collection.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FoundVerse {
    /// The one or two lines it is on, by their places on the page.
    pub lines: Vec<usize>,
    pub poet: String,
    pub title: String,
    /// The words of its halves in the collection. With each: whether the page has it too.
    pub halves: [Vec<(String, bool)>; 2],
    /// The page has the same letters.
    pub same: bool,
    #[serde(skip)]
    alike: f32,
}

impl Poems {
    pub fn open(path: &Path) -> Result<Self> {
        let mut file = File::open(path).context(BROKEN)?;
        let size = file.metadata()?.len();
        ensure!(size >= END as u64, BROKEN);
        file.seek(SeekFrom::End(-(END as i64)))?;
        let mut end = [0; END];
        file.read_exact(&mut end)?;
        let number = |i: usize| u64::from_le_bytes(end[i * 8..i * 8 + 8].try_into().expect("eight bytes"));
        let (index, entries, verses) = (number(0), number(1), number(2));
        let whole = entries.checked_mul(ENTRY as u64).and_then(|n| n.checked_add(index)?.checked_add(END as u64));
        ensure!(&end[24..] == MARK && whole == Some(size), BROKEN);
        let mut poems = Self {
            file: Mutex::new(file),
            index,
            entries: entries as usize,
            some_keys: Vec::new(),
            verses: verses as usize,
        };
        poems.some_keys =
            (0..poems.entries).step_by(STEP).map(|at| Ok(poems.entries_at(at, 1)?[0].0)).collect::<Result<_>>()?;
        Ok(poems)
    }

    fn read(&self, at: u64, bytes: usize) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(bytes);
        let mut file = self.file.lock().unwrap_or_else(|e| e.into_inner());
        file.seek(SeekFrom::Start(at))?;
        Read::by_ref(&mut *file).take(bytes as u64).read_to_end(&mut out)?;
        Ok(out)
    }

    fn entries_at(&self, from: usize, count: usize) -> Result<Vec<(u32, u32)>> {
        let count = count.min(self.entries.saturating_sub(from));
        let bytes = self.read(self.index + (from * ENTRY) as u64, count * ENTRY)?;
        ensure!(bytes.len() == count * ENTRY, BROKEN);
        let number = |b: &[u8]| u32::from_le_bytes(b.try_into().expect("four bytes"));
        Ok(bytes.chunks_exact(ENTRY).map(|e| (number(&e[..4]), number(&e[4..]))).collect())
    }

    /// Where the verses with a key are.
    fn places(&self, key: u32) -> Result<Vec<u32>> {
        // The first of them may stand before the first remembered key that is equal.
        let from = self.some_keys.partition_point(|k| *k < key).saturating_sub(1) * STEP;
        let entries = self.entries_at(from, STEP + MOST)?;
        let first = entries.partition_point(|e| e.0 < key);
        Ok(entries[first..].iter().take_while(|e| e.0 == key).take(MOST).map(|e| e.1).collect())
    }

    /// A line of the file, without its end.
    fn line(&self, at: u64) -> Result<String> {
        let mut bytes = Vec::new();
        while !bytes.contains(&b'\n') {
            let more = self.read(at + bytes.len() as u64, 512)?;
            ensure!(!more.is_empty(), BROKEN);
            bytes.extend(more);
        }
        let end = bytes.iter().position(|b| *b == b'\n').expect("just looked");
        bytes.truncate(end);
        String::from_utf8(bytes).context(BROKEN)
    }

    /// The verse in the collection that is most like one on a page.
    fn look_up(&self, lines: &[usize], halves: &[String; 2]) -> Result<Option<FoundVerse>> {
        let here = halves.each_ref().map(|h| letters(h));
        let mut places = Vec::new();
        for key in keys([&here[0], &here[1]]) {
            places.extend(self.places(key)?);
        }
        places.sort_unstable();
        places.dedup();
        let mut best: Option<(f32, String)> = None;
        for place in places {
            let verse = self.line(place.into())?;
            let mut parts = verse.split('\t');
            let mut alike = 0.0;
            for half in &here {
                let there = letters(parts.next().context(BROKEN)?);
                let ratio = similar::capture_diff_slices(similar::Algorithm::Myers, half, &there);
                let ratio = similar::get_diff_ratio(&ratio, half.len(), there.len());
                alike = if ratio < ALIKE { f32::MIN } else { alike + ratio / 2.0 };
            }
            if alike > best.as_ref().map_or(0.0, |b| b.0) {
                best = Some((alike, verse));
            }
        }
        let Some((alike, verse)) = best else { return Ok(None) };
        let mut parts = verse.split('\t');
        let mut next = || parts.next().context(BROKEN);
        let there = [next()?, next()?];
        let head = self.line(next()?.parse().context(BROKEN)?)?;
        let (poet, title) = head.split_once('\t').context(BROKEN)?;
        // Tashkeel is only offered where the page has it.
        let marks = halves.iter().flat_map(|h| h.chars()).filter(|c| is_mark(*c)).count();
        let vowelled = marks * 5 > here[0].len() + here[1].len();
        let words = |i: usize| {
            let there: Vec<String> = there[i]
                .split_whitespace()
                .map(|w| if vowelled { w.to_owned() } else { w.chars().filter(|c| !is_mark(*c)).collect() })
                .collect();
            let hashes = |words: &mut dyn Iterator<Item = &str>| {
                words.map(|w| crate::hadith::hash(w).unwrap_or(0)).collect::<Vec<_>>()
            };
            let same =
                in_both(&hashes(&mut there.iter().map(String::as_str)), &hashes(&mut halves[i].split_whitespace()));
            there.into_iter().zip(same).collect::<Vec<_>>()
        };
        Ok(Some(FoundVerse {
            lines: lines.to_vec(),
            poet: poet.to_owned(),
            title: title.to_owned(),
            halves: [words(0), words(1)],
            same: letters(there[0]) == here[0] && letters(there[1]) == here[1],
            alike,
        }))
    }
}

/// The verses on a page, each with the lines it is on.
fn verses_of(lines: &[Line]) -> Vec<(Vec<usize>, [String; 2])> {
    let is_verse = |i: usize| lines.get(i).is_some_and(|l| l.role == Role::Verse);
    let mut out = Vec::new();
    for i in (0..lines.len()).filter(|&i| is_verse(i) && lines[i].starts_paragraph) {
        if is_verse(i + 1) && !lines[i + 1].starts_paragraph {
            out.push((vec![i, i + 1], [lines[i].text.clone(), lines[i + 1].text.clone()]));
        } else {
            let mut text = lines[i].text.clone();
            part_halves(&mut text);
            if let Some((a, b)) = text.split_once('\t') {
                out.push((vec![i], [a.to_owned(), b.to_owned()]));
            }
        }
    }
    out
}

/// The verses of a page that are in one of the collections, each from the one that is most like it.
pub fn find_known_verses(collections: &[Poems], lines: &[Line]) -> Result<Vec<FoundVerse>> {
    let mut out = Vec::new();
    for (at, halves) in verses_of(lines) {
        let mut best: Option<FoundVerse> = None;
        for poems in collections {
            let found = poems.look_up(&at, &halves)?;
            if found.as_ref().is_some_and(|f| best.as_ref().is_none_or(|b| f.alike > b.alike)) {
                best = found;
            }
        }
        out.extend(best);
    }
    Ok(out)
}

/// Puts the words of the collection in the lines of a verse. The number of a footnote after a half stays.
pub fn use_verse(found: &FoundVerse, lines: &mut [Line]) {
    let half = |i: usize, old: &str| {
        let words: Vec<&str> = found.halves[i].iter().map(|w| w.0.as_str()).collect();
        let after = old.rfind(|c| plain(c).is_some() || is_mark(c));
        let after = after.map_or("", |i| old[i..].trim_start_matches(|c| plain(c).is_some() || is_mark(c)));
        let has_number = after.chars().any(|c| c.is_numeric() || c == '*');
        words.join(" ") + if has_number { after } else { "" }
    };
    if let [a, b] = found.lines[..] {
        for (i, at) in [a, b].into_iter().enumerate() {
            lines[at].text = half(i, &lines[at].text);
        }
    } else if let Some(line) = found.lines.first().map(|&i| &mut lines[i]) {
        line.text = format!("{} *** {}", half(0, ""), half(1, &line.text));
    }
    for &at in &found.lines {
        lines[at].reviewed = true;
        lines[at].vowelled = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BBox;

    fn line(starts_paragraph: bool, text: &str) -> Line {
        Line { role: Role::Verse, starts_paragraph, ..Line::new(BBox::new(0., 0., 1., 1.), text) }
    }

    fn collection(folder: &Path) -> Poems {
        let mutanabbi = [
            "[CENTER]عَلى قَدرِ أَهلِ العَزمِ تَأتي العَزائِمُ[/CENTER]",
            "وَتَأتي عَلى قَدرِ الكِرامِ المَكارِمُ",
            "",
            "وَتَعظُمُ في عَينِ الصَغيرِ صِغارُها *** وَتَصغُرُ في عَينِ العَظيمِ العَظائِمُ",
        ];
        let others = (0..3000).map(|i| {
            let word: String =
                i.to_string().chars().map(|c| char::from_u32('ب' as u32 + c as u32 - 48).unwrap()).collect();
            Ok(Poem::new("شاعر", "", [format!("{word} بيت من الشعر {word}\tوهذا شطره الثاني {word}").as_str()]))
        });
        let poems = others.chain([Ok(Poem::new("المتنبي", "على قدر أهل العزم", mutanabbi))]);
        let file = folder.join("a.poems");
        assert_eq!(write_poems(poems, &file).unwrap(), 3002);
        Poems::open(&file).unwrap()
    }

    #[test]
    fn a_misread_verse_is_found_and_put_right() {
        let folder = tempfile::tempdir().unwrap();
        let poems = [collection(folder.path())];
        let mut lines = vec![
            line(true, "على قدر أهل العزم تاتى الغزائم"),
            line(false, "وتأتي على قدر الكرام المكارم (٣)"),
            line(true, "وتعظم في عين الصغير صغارها ... وتصغر في عين العظيم العظائم"),
            line(true, "هذا بيت ليس في المجموعة أبدا ... ولم يقله شاعر من الشعراء"),
        ];
        let found = find_known_verses(&poems, &lines).unwrap();
        assert_eq!(
            found.iter().map(|f| (f.lines.clone(), f.same)).collect::<Vec<_>>(),
            [(vec![0, 1], false), (vec![2], true)]
        );
        assert_eq!((found[0].poet.as_str(), found[0].title.as_str()), ("المتنبي", "على قدر أهل العزم"));
        assert_eq!(found[0].halves[0].iter().filter(|w| !w.1).map(|w| w.0.as_str()).collect::<Vec<_>>(), ["العزائم"]);
        use_verse(&found[0], &mut lines);
        assert_eq!(lines[0].text, "على قدر أهل العزم تأتي العزائم");
        assert_eq!(lines[1].text, "وتأتي على قدر الكرام المكارم (٣)");
    }

    #[test]
    fn every_verse_is_found_and_a_cut_file_is_not_opened() {
        let folder = tempfile::tempdir().unwrap();
        let poems = [collection(folder.path())];
        for i in ["ب", "حخد", "تبثج"] {
            let text = format!("{i} بيت من الشعر {i} ... وهذا شطره الثاني {i}");
            assert_eq!(find_known_verses(&poems, &[line(true, &text)]).unwrap().len(), 1, "{i}");
        }
        let file = folder.path().join("a.poems");
        let bytes = std::fs::read(&file).unwrap();
        std::fs::write(&file, &bytes[..bytes.len() - 9]).unwrap();
        assert!(Poems::open(&file).is_err());
    }
}
