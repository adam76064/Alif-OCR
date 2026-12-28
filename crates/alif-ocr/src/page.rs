//! Reads a whole page: lines, their text, their role, their order and where paragraphs start.

use crate::gutters::split_at_gutters;
use crate::layout::{LayoutFinder, Region};
use crate::lines::{cut_line, line_left, LineFinder};
use crate::persian::mix;
use crate::reader::{LineReader, Reading, Strictness};
use crate::signs::{add_signs, begins_with_dash, between_dashes, is_entry, is_number, plates, tidy};
use crate::small::{looks_english, SmallReader};
use crate::tables::{grid_from_text, ruled_grids, split_at_rules, without_rules, Grid, GridCell};
use crate::words::{fit, Span};
use crate::yeh::settle_final_yeh;
use crate::Runtime;
use alif_clean::is_picture;
use alif_core::bidi::is_rtl;
use alif_core::blocks::blocks;
use alif_core::notes::starts_with_number;
use alif_core::order::{block_order, reading_order, typical_height};
use alif_core::spelling::{arabic_word, is_letter, Guess, Speller};
use alif_core::verse::{find_poems, Verse};
use alif_core::{Align, BBox, Cell, Line, Page, Role, Tongue};
use anyhow::{ensure, Result};
use image::GrayImage;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub struct WaraqaEngine {
    lines: LineFinder,
    reader: LineReader,
    /// For lines in Latin letters.
    latin: SmallReader,
    /// Beside the first reader, in Persian books.
    persian: Option<SmallReader>,
    tongue: Tongue,
    runtime: Runtime,
    models: PathBuf,
    layout: LayoutFinder,
    pub(crate) speller: Speller,
    /// Set when the page is not wanted any more.
    pub(crate) stop: Arc<AtomicBool>,
}

impl WaraqaEngine {
    /// `models` holds `lines.onnx`, `reader.onnx`, `english.onnx`, `layout.onnx` and the dictionary.
    /// The models of other languages are loaded when a book needs them.
    pub fn load(runtime: &Runtime, models: &Path) -> Result<Self> {
        Ok(Self {
            lines: LineFinder::load(runtime, &models.join("lines.onnx"))?,
            reader: LineReader::load(runtime, &models.join("reader.onnx"))?,
            latin: SmallReader::load(runtime, &models.join("english.onnx"))?,
            persian: None,
            tongue: Tongue::Arabic,
            runtime: runtime.clone(),
            models: models.to_owned(),
            layout: LayoutFinder::load(runtime, &models.join("layout.onnx"))?,
            speller: Speller::load(models)?,
            stop: Default::default(),
        })
    }
}

/// No cover has as many lines of text.
const MANY_LINES: usize = 15;

/// A line before its place on the page is known.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Found {
    pub bbox: BBox,
    pub text: String,
    pub confidence: f32,
    pub doubts: Vec<u32>,
    pub guesses: Vec<Guess>,
    /// Where each word stands across the page, or nothing when that is not known.
    pub words: Vec<Span>,
    /// What the line is, when an AI service said so.
    pub role: Option<Role>,
}

/// Lines the reader was less sure of than this, on the whole, came out as nonsense.
const UNREADABLE: f32 = 0.75;

/// An error once `stop` is set.
pub(crate) fn go_on(stop: &AtomicBool) -> Result<()> {
    ensure!(!stop.load(Ordering::Relaxed), "stopped");
    Ok(())
}

impl WaraqaEngine {
    /// The language of the pages read from now on.
    pub(crate) fn speak(&mut self, tongue: Tongue) -> Result<()> {
        if tongue == self.tongue {
            return Ok(());
        }
        let load = |name: &str| SmallReader::load(&self.runtime, &self.models.join(name));
        self.latin = load(if tongue == Tongue::French { "latin.onnx" } else { "english.onnx" })?;
        self.persian = if tongue == Tongue::Persian { Some(load("persian.onnx")?) } else { None };
        self.tongue = tongue;
        Ok(())
    }

    /// How soon words are marked as doubtful.
    pub(crate) fn mark(&mut self, strictness: Strictness) {
        self.reader.strictness = strictness;
    }

    /// The lines of a page, and the tables that have printed lines.
    pub(crate) fn find_lines(&mut self, image: &GrayImage) -> Result<(Vec<Found>, Vec<Grid>)> {
        let boxes = self.lines.find(image)?;
        let size = typical_height(&boxes).max(1.0);
        let grids = if boxes.is_empty() { Vec::new() } else { ruled_grids(image, size) };
        let clean = without_rules(image, &grids);
        let image = clean.as_ref().unwrap_or(image);
        let mut boxes = split_at_gutters(image, split_at_rules(boxes, &grids, size));
        let mut cuts = Vec::with_capacity(boxes.len());
        let all = boxes.clone();
        boxes.retain(|b| cut_line(image, b, &all).map(|c| cuts.push(c)).is_some());
        // The dictionary is an Arabic one.
        let speller = (self.tongue != Tongue::Persian).then_some(&self.speller);
        let mut readings = self.reader.read(&cuts, speller, &|| go_on(&self.stop))?;
        // A box much taller than the others can hold tashkeel of the lines around it, which spoils the reading.
        for i in 0..boxes.len() {
            let b = boxes[i];
            if b.height() < 1.4 * size || readings[i].confidence > UNREADABLE {
                continue;
            }
            let spare = (b.height() - size) / 2.0;
            let middle = BBox::new(b.x0, b.y0 + spare, b.x1, b.y1 - spare);
            let Some(cut) = cut_line(image, &middle, &all) else { continue };
            let again = self.reader.read(&[cut.clone()], speller, &|| go_on(&self.stop))?.remove(0);
            if again.confidence > readings[i].confidence {
                (boxes[i], cuts[i], readings[i]) = (middle, cut, again);
            }
        }
        let mut places: Vec<Vec<Span>> = Vec::with_capacity(readings.len());
        for ((reading, cut), b) in readings.iter_mut().zip(cuts).zip(&boxes) {
            let left = line_left(b) as f32;
            let on_page = |cut: &GrayImage, reading: &Reading| {
                let words = fit(cut, &reading.words).into_iter();
                words.map(|(a, b)| (left + a, left + b)).collect::<Vec<Span>>()
            };
            if let Some(persian) = self.persian.as_mut().filter(|_| is_rtl(&reading.text)) {
                go_on(&self.stop)?;
                *reading = mix(std::mem::take(reading), &persian.read(cut.clone())?);
            }
            places.push(on_page(&cut, reading));
            if looks_english(&reading.text) {
                let latin = self.latin.read(cut.clone())?;
                // Arabic letters or digits inside a Latin line mean the first reader slipped.
                // It is also sure of French words that it reads without their accents.
                let slipped =
                    self.tongue == Tongue::French || reading.text.chars().any(|c| ('\u{600}'..='\u{6FF}').contains(&c));
                if latin.confidence > reading.confidence || (slipped && latin.confidence > 0.7) {
                    *reading = latin;
                    *places.last_mut().expect("just added") = on_page(&cut, reading);
                }
            }
        }
        let strictness = self.reader.strictness;
        let found = boxes
            .into_iter()
            .zip(readings)
            .zip(places)
            // A mark alone is a speck, or the end of a line that was read without it.
            .filter(|((_, r), _)| !r.text.is_empty() && !matches!(&r.text[..], "." | "," | "،" | "'" | "-" | "ـ"))
            .map(|((bbox, r), words)| Found {
                bbox,
                confidence: r.confidence,
                doubts: r.doubts(strictness),
                text: r.text,
                guesses: r.guesses,
                words,
                role: None,
            })
            .collect();
        Ok((found, grids))
    }

    /// Finds the parts of the page and puts the lines in their place and order.
    pub(crate) fn build_page(&mut self, image: &GrayImage, found: Vec<Found>, mut grids: Vec<Grid>) -> Result<Page> {
        let mut found = join_words(found);
        let size = typical_height(found.iter().map(|f| &f.bbox));
        go_on(&self.stop)?;
        let mut regions = self.layout.find(image)?;
        drop_lone_commentary(&mut regions);
        self.find_missed(image, &regions, size, &mut found)?;
        add_signs(image, &mut found, size);
        // Two columns in a frame can look like a small table.
        let is_table = |g: &Grid| {
            let tables = regions.iter().filter(|r| r.role == Role::Table);
            let framed_page = g.rows == 1 && g.bbox.height() > 0.75 * image.height() as f32;
            g.rows > 2
                || g.cols > 2 && !framed_page
                || tables.map(|r| r.bbox.intersection(&g.bbox)).sum::<f32>() > 0.4 * g.bbox.area()
        };
        grids.retain(is_table);
        let lines: Vec<(Option<usize>, Line)> = found
            .into_iter()
            .map(|f| {
                let region = region_of(&f.bbox, &regions);
                let line = Line {
                    confidence: f.confidence,
                    doubts: f.doubts,
                    guesses: f.guesses,
                    words: f.words,
                    role: role_of(f.role, region.map(|i| regions[i].role)),
                    ..Line::new(f.bbox, f.text)
                };
                (region, line)
            })
            .collect();
        let mut lines = into_tables(in_plain_columns(in_likely_tables(lines, &regions), &grids), grids);
        // A page with many lines is there to be read, whatever is around it, such as the table it lies on.
        let cover = lines.len() < MANY_LINES && is_picture(image);
        if cover {
            // Its words are read, too: they are often the title.
            lines.iter_mut().filter(|(_, l)| l.role == Role::Figure).for_each(|(_, l)| l.role = Role::Body);
        } else {
            add_pictures(&mut lines, &regions, image);
        }
        plain_headings(&mut lines);
        let mut lines = arrange(lines);
        if cover {
            let whole = BBox::new(0.0, 0.0, image.width() as f32, image.height() as f32);
            lines.insert(0, Line { role: Role::Figure, starts_paragraph: true, ..Line::new(whole, "") });
        }
        let mut lines = after_paragraphs(lines);
        doubt_blessings(&mut lines);
        settle_titles(&mut lines);
        if self.tongue != Tongue::Persian {
            settle_final_yeh(&mut lines);
        }
        Ok(Page { index: 0, width: image.width(), height: image.height(), lines })
    }
}

impl WaraqaEngine {
    /// Reads what the line finder passes over but the layout model sees: numbers and titles that stand alone, and
    /// numbers in white on a black plate. Nonsense that was read in small pictures goes.
    fn find_missed(&mut self, image: &GrayImage, regions: &[Region], size: f32, found: &mut Vec<Found>) -> Result<()> {
        if size < 1.0 {
            return Ok(());
        }
        let small = |r: &&Region| r.role == Role::Figure && r.bbox.height() < 6.0 * size && r.bbox.width() < 8.0 * size;
        let plates: Vec<BBox> = regions.iter().filter(small).flat_map(|r| plates(image, &r.bbox, size)).collect();
        let nonsense = |f: &Found| f.confidence < 0.4 && regions.iter().filter(small).any(|r| holds(&r.bbox, &f.bbox));
        found.retain(|f| !nonsense(f));
        for f in found.iter_mut() {
            tidy(f);
            if let Some(number) = between_dashes(&f.text) {
                (f.text, f.words, f.doubts) = (number, Vec::new(), Vec::new());
            }
        }
        for r in regions.iter().filter(|r| r.score >= 0.5 && r.bbox.height() < 3.0 * size) {
            if !matches!(r.role, Role::PageNumber | Role::Header | Role::Heading) {
                continue;
            }
            let inside: Vec<usize> = (0..found.len()).filter(|&i| holds(&r.bbox, &found[i].bbox)).collect();
            match inside[..] {
                [] => found.extend(self.read_alone(image, &r.bbox, false)?),
                // The frame around a number can be read as a part of it.
                [i] if r.role == Role::PageNumber && found[i].confidence < 0.9 && is_number(&found[i].text) => {
                    let again = self.read_alone(image, &r.bbox, true)?;
                    if let Some(again) = again.filter(|a| a.confidence > found[i].confidence) {
                        found[i] = again;
                    }
                }
                _ => {}
            }
        }
        for plate in plates.iter().filter(|p| p.height() < 3.0 * size) {
            if !found.iter().any(|f| holds(plate, &f.bbox)) {
                found.extend(self.read_alone(image, plate, true)?);
            }
        }
        Ok(())
    }

    /// Reads one small place. Only what is clear counts.
    fn read_alone(&mut self, image: &GrayImage, place: &BBox, number: bool) -> Result<Option<Found>> {
        let Some(cut) = cut_line(image, place, &[]) else { return Ok(None) };
        let r = self.reader.read(&[cut], None, &|| go_on(&self.stop))?.remove(0);
        let text = between_dashes(&r.text).unwrap_or_else(|| r.text.clone());
        let clear =
            if is_number(&text) { r.confidence > 0.6 } else { !number && r.confidence > 0.9 && !text.is_empty() };
        let words = text.split_whitespace().count() as u32;
        let doubts = if r.confidence > 0.9 { Vec::new() } else { (0..words).collect() };
        let found = Found {
            bbox: *place,
            text,
            confidence: r.confidence,
            doubts,
            guesses: Vec::new(),
            words: Vec::new(),
            role: is_number(&r.text).then_some(Role::PageNumber).filter(|_| number),
        };
        Ok(clear.then_some(found))
    }
}

/// Whether the middle of a line lies in a place.
fn holds(place: &BBox, line: &BBox) -> bool {
    let (cx, cy) = ((line.x0 + line.x1) / 2.0, line.center_y());
    place.x0 <= cx && cx <= place.x1 && place.y0 <= cy && cy <= place.y1
}

/// What people say in a novel and the entries of a list stand alone like titles, but are none.
fn plain_headings(lines: &mut [(Option<usize>, Line)]) {
    let ends = |l: &Line| l.text.trim_end().ends_with(['.', '!', '؟', '?', ',', '،']);
    let regions: Vec<Option<usize>> = lines.iter().filter(|l| l.1.role == Role::Heading).map(|l| l.0).collect();
    for region in regions {
        let mut own: Vec<&mut Line> =
            lines.iter_mut().filter(|l| l.0 == region && l.1.role == Role::Heading).map(|l| &mut l.1).collect();
        own.sort_by(|a, b| a.bbox.center_y().total_cmp(&b.bbox.center_y()));
        let Some((last, before)) = own.split_last() else { continue };
        let first = before.first().unwrap_or(last);
        let entry = begins_with_dash(&first.text) || is_entry(&first.text);
        if before.iter().any(|l| ends(l)) || entry && ends(last) {
            own.into_iter().for_each(|l| l.role = Role::Body);
        }
    }
}

/// Adds a line without text for every picture. What is mostly text is no picture, and its lines are read as usual.
fn add_pictures(lines: &mut Vec<(Option<usize>, Line)>, regions: &[Region], image: &GrayImage) {
    let page = BBox::new(0.0, 0.0, image.width() as f32, image.height() as f32);
    let mut figures: Vec<&Region> = regions.iter().filter(|r| r.role == Role::Figure && r.score >= 0.5).collect();
    figures.sort_by(|a, b| b.bbox.area().total_cmp(&a.bbox.area()));
    let mut pictures: Vec<BBox> = Vec::new();
    for figure in figures {
        let f = &figure.bbox;
        let place = BBox::new(f.x0.max(page.x0), f.y0.max(page.y0), f.x1.min(page.x1), f.y1.min(page.y1));
        let covers = |b: &BBox| b.intersection(&place);
        let text: f32 = lines.iter().filter(|(_, l)| !l.text.is_empty()).map(|(_, l)| covers(&l.bbox)).sum();
        let table = lines.iter().any(|(_, l)| l.cell.is_some() && covers(&l.bbox) > 0.5 * l.bbox.area());
        let seen = pictures.iter().any(|p| covers(p) > 0.5 * place.area());
        if place.area() > 0.005 * page.area() && text < 0.3 * place.area() && !table && !seen {
            pictures.push(place);
        }
    }
    for (_, l) in lines.iter_mut().filter(|(_, l)| l.role == Role::Figure) {
        if !pictures.iter().any(|p| p.intersection(&l.bbox) > 0.5 * l.bbox.area()) {
            l.role = Role::Body;
        }
    }
    let line = |(k, p): (usize, BBox)| (Some(PICTURES + k), Line { role: Role::Figure, ..Line::new(p, "") });
    lines.extend(pictures.into_iter().enumerate().map(line));
}

/// Puts a picture that stands beside a paragraph after its end, with its caption, and not between its lines.
fn after_paragraphs(lines: Vec<Line>) -> Vec<Line> {
    let places: Vec<BBox> = lines.iter().filter(|l| l.is_picture()).map(|l| l.bbox).collect();
    // The last short line can stand just under the edge of the picture.
    let beside = |l: &Line| {
        let (b, size) = (&l.bbox, l.bbox.height());
        places.iter().any(|p| b.y0 < p.y1 + 0.5 * size && b.y1 > p.y0 - 0.5 * size && p.overlap_x(b) < size)
    };
    let mut out: Vec<Line> = Vec::with_capacity(lines.len());
    // Pictures that wait for the end of the paragraph.
    let mut waiting: Vec<Line> = Vec::new();
    let mut lines = lines.into_iter().peekable();
    while let Some(mut line) = lines.next() {
        if !line.is_picture() {
            // Lines get longer or shorter where a picture begins or ends, also in the middle of a sentence.
            let turns = line.starts_paragraph && out.last().is_some_and(|l| beside(l) != beside(&line));
            if turns && is_cut_off(&out, &line, beside) {
                line.starts_paragraph = false;
            }
            if line.starts_paragraph || line.role != Role::Body {
                out.append(&mut waiting);
            }
            out.push(line);
            continue;
        }
        let mut pictures = vec![line];
        while let Some(l) = lines.next_if(|l| l.is_picture() || l.role == Role::Caption) {
            pictures.push(l);
        }
        let goes_on = waiting.is_empty() && lines.peek().is_some_and(|next| is_cut_off(&out, next, beside));
        if goes_on {
            lines.peek_mut().expect("just seen").starts_paragraph = false;
            waiting = pictures;
        } else {
            out.append(&mut waiting);
            out.append(&mut pictures);
        }
    }
    out.append(&mut waiting);
    out
}

/// Whether the text stops in the middle of a sentence, at the end of a full line, and `next` can go on with it.
fn is_cut_off(text: &[Line], next: &Line, beside: impl Fn(&Line) -> bool) -> bool {
    let Some(last) = text.last().filter(|l| l.role == Role::Body && next.role == Role::Body) else { return false };
    let size = last.bbox.height();
    let like_last = |l: &&Line| l.role == Role::Body && beside(l) == beside(last);
    let full = text.iter().rev().take(4).filter(like_last).all(|l| {
        if is_rtl(&last.text) {
            last.bbox.x0 < l.bbox.x0 + 1.5 * size
        } else {
            last.bbox.x1 > l.bbox.x1 - 1.5 * size
        }
    });
    let ended = last.text.trim_end().ends_with(['.', '!', '؟', '?', ':', '؛', '…', '»', '"', '*']);
    full && !ended && last.cell.is_none() && next.cell.is_none() && is_rtl(&last.text) == is_rtl(&next.text)
}

/// Marks «ﷺ» as doubtful after a word it does not follow: small pictures in a line are often read as it.
fn doubt_blessings(lines: &mut [Line]) {
    const BEFORE: [&str; 17] = [
        "نبي", "رسول", "محمد", "الله", "لله", "مصطف", "أحمد", "قال", "قول", "حديث", "هدي", "سنته", "عنه", "إليه",
        "عليه", "خاتم", "حبيب",
    ];
    let mut before = String::new();
    for line in lines.iter_mut().filter(|l| !l.is_picture()) {
        for (k, word) in line.text.split_whitespace().enumerate() {
            let k = k as u32;
            if word.contains('ﷺ') && !line.doubts.contains(&k) && !BEFORE.iter().any(|b| before.contains(b)) {
                line.doubts.push(k);
                line.doubts.sort_unstable();
            }
            before = word.chars().filter(|&c| is_letter(c)).collect();
        }
    }
}

/// «الفصل الرابع» is often printed with letters that ran together, and read as «القصل الرابع». Such a word stays in
/// doubt, but the title is the better guess.
fn settle_titles(lines: &mut [Line]) {
    const TITLES: [&str; 5] = ["الفصل", "الباب", "القسم", "المبحث", "المطلب"];
    const NUMBERS: [&str; 11] =
        ["الأول", "الاول", "الثاني", "الثالث", "الرابع", "الخامس", "السادس", "السابع", "الثامن", "التاسع", "العاشر"];
    for line in lines {
        let mut words: Vec<String> = line.text.split_whitespace().map(str::to_owned).collect();
        let numbered = words.get(1).and_then(|w| arabic_word(w)).is_some_and(|w| NUMBERS.contains(&w));
        let Some(first) = words.first().and_then(|w| arabic_word(w)).map(str::to_owned).filter(|_| numbered) else {
            continue;
        };
        let Some(guess) = line.guesses.iter_mut().find(|g| g.word == first && line.doubts.contains(&0)) else {
            continue;
        };
        let Some(at) = guess.instead.iter().position(|w| TITLES.contains(&w.as_str())) else { continue };
        if !TITLES.contains(&first.as_str()) {
            guess.word = std::mem::replace(&mut guess.instead[at], first.clone());
            words[0] = words[0].replacen(&first, &guess.word, 1);
            line.text = words.join(" ");
            line.ocr_text = line.text.clone();
        }
    }
}

/// Lines in what may be a table count as such when they stand in rows and columns.
fn in_likely_tables(mut lines: Vec<(Option<usize>, Line)>, regions: &[Region]) -> Vec<(Option<usize>, Line)> {
    for (k, region) in regions.iter().enumerate().filter(|(_, r)| r.role == Role::Table && r.score < 0.5) {
        let r = &region.bbox;
        let inside: Vec<usize> =
            (0..lines.len()).filter(|&i| lines[i].1.bbox.intersection(r) > 0.5 * lines[i].1.bbox.area()).collect();
        let boxes: Vec<BBox> = inside.iter().map(|&i| lines[i].1.bbox).collect();
        if grid_from_text(&boxes).is_some_and(|g| g.rows > 2 && g.cols > 2) {
            for i in inside {
                lines[i].0 = Some(k);
                lines[i].1.role = Role::Table;
            }
        }
    }
    lines
}

/// Finds tables without printed lines that the layout model did not see: rows of short pieces of text that stand
/// under each other in three or more columns.
fn in_plain_columns(mut lines: Vec<(Option<usize>, Line)>, grids: &[Grid]) -> Vec<(Option<usize>, Line)> {
    let free = |l: &Line| l.role == Role::Body && !grids.iter().any(|g| g.cell_of(&l.bbox).is_some());
    let mut order: Vec<usize> = (0..lines.len()).filter(|&i| free(&lines[i].1)).collect();
    order.sort_by(|&a, &b| lines[a].1.bbox.center_y().total_cmp(&lines[b].1.bbox.center_y()));
    let height = typical_height(&order.iter().map(|&i| lines[i].1.bbox).collect::<Vec<_>>());
    let middle = |i: usize| lines[i].1.bbox.center_y();
    let rows: Vec<&[usize]> = order.chunk_by(|&a, &b| middle(b) - middle(a) < 0.3 * height).collect();
    let near = |a: &[usize], b: &[usize]| middle(b[0]) - middle(a[0]) < 3.5 * height;
    let mut found: Vec<Vec<usize>> = Vec::new();
    for run in rows.chunk_by(|a, b| (a.len() > 2) == (b.len() > 2) && near(a, b)) {
        let inside: Vec<usize> = run.iter().flat_map(|r| r.iter().copied()).collect();
        let boxes: Vec<BBox> = inside.iter().map(|&i| lines[i].1.bbox).collect();
        // The columns of a newspaper are full of text from side to side.
        let loose = |g: &Grid| {
            let text: f32 = boxes.iter().map(BBox::width).sum();
            text < 0.65 * g.bbox.width() * run.len() as f32
        };
        if run[0].len() > 2 && grid_from_text(&boxes).is_some_and(|g| g.rows > 2 && g.cols > 2 && loose(&g)) {
            found.push(inside);
        }
    }
    for (k, inside) in found.into_iter().enumerate() {
        for i in inside {
            lines[i] = (Some(PLAIN_TABLES + k), Line { role: Role::Table, ..lines[i].1.clone() });
        }
    }
    lines
}

/// Makes a table of some lines of a page, by where they stand. Returns all lines of the page, or `None` when
/// the lines do not stand in rows and columns.
pub fn make_table(lines: &[Line], chosen: &[usize]) -> Option<Vec<Line>> {
    let (inside, mut out): (Vec<_>, Vec<_>) = lines.iter().cloned().enumerate().partition(|(i, _)| chosen.contains(i));
    let boxes: Vec<BBox> = inside.iter().map(|(_, l)| l.bbox).collect();
    let grid = grid_from_text(&boxes)?;
    let table = lines.iter().filter_map(|l| Some(l.cell?.table + 1)).max().unwrap_or(0);
    let first = inside.first()?.0;
    let cells = into_cells(inside.into_iter().map(|(_, l)| l).collect(), &grid, table);
    let at = out.iter().take_while(|(i, _)| *i < first).count();
    let after = out.split_off(at);
    let own = |lines: Vec<(usize, Line)>| lines.into_iter().map(|(_, l)| l);
    let mut table = Vec::new();
    put_table(cells, typical_height(&boxes), &mut table);
    Some(own(out).chain(table).chain(own(after)).collect())
}

/// Adds a picture that a person marked on a page. It stands after the text above it, and the words in it become
/// part of it.
pub fn make_picture(lines: &[Line], place: BBox) -> Vec<Line> {
    let mut out = lines.to_vec();
    let words = |l: &Line| l.cell.is_none() && !l.text.is_empty();
    for l in out.iter_mut().filter(|l| words(l) && l.bbox.intersection(&place) > 0.5 * l.bbox.area()) {
        l.role = Role::Figure;
    }
    let at = place_for(&out, &place);
    out.insert(at, Line { role: Role::Figure, starts_paragraph: true, ..Line::new(place, "") });
    out
}

/// Where something new that stands at this place on the page comes in the reading order.
fn place_for(out: &[Line], place: &BBox) -> usize {
    let last = |l: &Line| matches!(l.role, Role::Footnote | Role::PageNumber);
    let above = |l: &Line| l.role == Role::Header || !last(l) && l.bbox.center_y() < place.center_y();
    let beside = |l: &Line| l.role == Role::Header || l.bbox.overlap_x(place) > 0.0;
    let before = |l: &Line| above(l) && beside(l);
    let mut at = out.iter().rposition(before).or_else(|| out.iter().rposition(above)).map_or(0, |i| i + 1);
    // Not inside a paragraph or a table.
    while at > 0 && at < out.len() {
        let (a, b) = (&out[at - 1], &out[at]);
        let one_table = a.cell.zip(b.cell).is_some_and(|(a, b)| a.table == b.table);
        if !one_table && (b.starts_paragraph || a.role != b.role) {
            break;
        }
        at += 1;
    }
    at
}

/// The page with only one part of it left, so that this part alone is read, at its own size and place.
pub(crate) fn only_part(image: &GrayImage, area: &BBox) -> GrayImage {
    // What most of the page looks like is paper.
    let mut count = [0usize; 256];
    image.as_raw().iter().step_by(7).for_each(|&v| count[v as usize] += 1);
    let paper = (0..256).max_by_key(|&v| count[v]).unwrap_or(255) as u8;
    let mut out = GrayImage::from_pixel(image.width(), image.height(), image::Luma([paper]));
    let inside = |v: f32, most: u32| (v.max(0.0) as u32).min(most);
    let (x0, y0) = (inside(area.x0, image.width()), inside(area.y0, image.height()));
    let (x1, y1) = (inside(area.x1.ceil(), image.width()), inside(area.y1.ceil(), image.height()));
    for y in y0..y1 {
        for x in x0..x1 {
            out.put_pixel(x, y, *image.get_pixel(x, y));
        }
    }
    out
}

/// Puts what was read in a part of the page in the place of one of its blocks, or where it belongs when there was
/// none before. A block of text keeps its kind.
pub fn put_read(lines: &[Line], block: Option<usize>, read: Vec<Line>, area: BBox) -> Vec<Line> {
    let mut read: Vec<Line> = read.into_iter().filter(|l| !l.is_picture()).collect();
    let mut out = lines.to_vec();
    let old = block.and_then(|b| blocks(lines).get(b).cloned());
    let next_table = lines.iter().filter_map(|l| Some(l.cell?.table + 1)).max().unwrap_or(0);
    for l in &mut read {
        l.id = 0;
        if let Some(cell) = &mut l.cell {
            cell.table += next_table;
        }
    }
    let kind = old.as_ref().map(|o| &lines[o.start]).filter(|l| l.cell.is_none() && !l.is_picture());
    for l in read.iter_mut().filter(|l| l.cell.is_none()) {
        match kind {
            Some(k) if k.role != Role::Table => l.role = k.role,
            // Alone on the page, a few lines are easily taken for a header.
            _ if matches!(l.role, Role::Header | Role::PageNumber) => l.role = Role::Body,
            _ => {}
        }
    }
    if let Some(first) = read.first_mut() {
        first.starts_paragraph = true;
    }
    let at = match old {
        Some(old) => {
            out.drain(old.clone());
            old.start
        }
        None => place_for(&out, &area),
    };
    if let Some(next) = out.get_mut(at).filter(|_| !read.is_empty()) {
        next.starts_paragraph = true;
    }
    out.splice(at..at, read);
    out
}

/// A line of a page beside what another reader sees in the same place.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Other {
    /// The line on the page, or `None` when only the other reader has one there.
    pub line: Option<i64>,
    pub bbox: BBox,
    pub text: String,
}

/// The lines in which another reading of the page differs.
pub fn differences(lines: &[Line], other: &[Line]) -> Vec<Other> {
    let mut left: Vec<&Line> = other.iter().filter(|l| !l.text.trim().is_empty()).collect();
    let mut out = Vec::new();
    for line in lines.iter().filter(|l| !l.is_picture()) {
        let b = &line.bbox;
        let beside = |o: &&Line| {
            let o = &o.bbox;
            b.overlap_y(o) > 0.5 * b.height().min(o.height()) && b.overlap_x(o) > 0.5 * o.width().min(b.width())
        };
        let (mut here, rest): (Vec<&Line>, Vec<&Line>) = left.into_iter().partition(beside);
        left = rest;
        here.sort_by(|x, y| x.bbox.x0.total_cmp(&y.bbox.x0));
        if here.iter().any(|l| is_rtl(&l.text)) {
            here.reverse();
        }
        let text = here.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(" ");
        if !text.is_empty() && !text.split_whitespace().eq(line.text.split_whitespace()) {
            out.push(Other { line: Some(line.id), bbox: *b, text });
        }
    }
    out.extend(left.into_iter().map(|l| Other { line: None, bbox: l.bbox, text: l.text.clone() }));
    out.sort_by(|a, b| a.bbox.y0.total_cmp(&b.bbox.y0));
    out
}

/// Takes the lines a person chose from another reading. Returns the page as it is then.
pub fn take_lines(lines: &[Line], chosen: Vec<Other>) -> Vec<Line> {
    let mut out = lines.to_vec();
    for o in chosen {
        match out.iter().position(|l| o.line.is_some_and(|id| l.id == id)) {
            Some(i) => {
                out[i] = Line { text: o.text, reviewed: true, ..out[i].clone() };
            }
            None => {
                let at = place_for(&out, &o.bbox);
                let new = Line { starts_paragraph: true, reviewed: true, ..Line::new(o.bbox, o.text) };
                out.insert(at, new);
            }
        }
    }
    out
}

/// Gives the lines in tables their cells, and adds an empty line for every empty cell.
fn into_tables(lines: Vec<(Option<usize>, Line)>, mut grids: Vec<Grid>) -> Vec<(Option<usize>, Line)> {
    let mut members: Vec<Vec<Line>> = vec![Vec::new(); grids.len()];
    let mut others: BTreeMap<usize, Vec<Line>> = BTreeMap::new();
    let mut out = Vec::with_capacity(lines.len());
    for (region, line) in lines {
        match (grids.iter().position(|g| g.cell_of(&line.bbox).is_some()), region) {
            (Some(k), _) => members[k].push(line),
            (None, Some(r)) if line.role == Role::Table => others.entry(r).or_default().push(line),
            _ => out.push((region, line)),
        }
    }
    // Tables without printed lines.
    for (region, mut lines) in others {
        lines.iter_mut().for_each(|l| l.role = Role::Body);
        let boxes: Vec<BBox> = lines.iter().map(|l| l.bbox).collect();
        match grid_from_text(&boxes).filter(|_| find_poems(&lines).is_empty()) {
            Some(grid) => {
                grids.push(grid);
                members.push(lines);
            }
            None => out.extend(lines.into_iter().map(|l| (Some(region).filter(|r| *r < PLAIN_TABLES), l))),
        }
    }
    for (k, (grid, lines)) in grids.iter().zip(members).enumerate() {
        // A drawing made of boxes, or a form nobody filled in.
        if lines.is_empty() {
            continue;
        }
        out.extend(into_cells(lines, grid, k as u16).into_iter().map(|l| (Some(TABLES + k), l)));
    }
    out
}

fn into_cells(lines: Vec<Line>, grid: &Grid, table: u16) -> Vec<Line> {
    let rtl = lines.iter().filter(|l| is_rtl(&l.text)).count() * 3 >= lines.len();
    let place = |c: &GridCell| Cell {
        table,
        row: c.row as u16,
        col: if rtl { grid.cols - c.col - c.cols } else { c.col } as u16,
        rows: c.rows as u16,
        cols: c.cols as u16,
    };
    let empty = |c: &&GridCell| !lines.iter().any(|l| grid.cell_of(&l.bbox) == Some(*c));
    let blank = |c: &GridCell| Line { role: Role::Table, cell: Some(place(c)), ..Line::new(c.bbox, "") };
    let empties: Vec<Line> = grid.cells.iter().filter(empty).map(blank).collect();
    let full = lines.into_iter().map(|l| {
        let cell = grid.cell_of(&l.bbox).map(place);
        Line { role: Role::Table, cell, ..l }
    });
    full.chain(empties).collect()
}

/// An AI service knows titles and notes from their words, but it is not asked about the other kinds.
fn role_of(told: Option<Role>, seen: Option<Role>) -> Role {
    match (told, seen) {
        (
            None | Some(Role::Body),
            Some(r @ (Role::Table | Role::Figure | Role::Matn | Role::Sharh | Role::Marginalia)),
        ) => r,
        (Some(told), _) => told,
        (None, seen) => seen.unwrap_or(Role::Body),
    }
}

/// Joins the words of an English line that is spread so wide that each was taken for a line of its own.
/// A line above or below that runs on through the space between them shows that they are not in columns.
fn join_words(mut found: Vec<Found>) -> Vec<Found> {
    let height = typical_height(found.iter().map(|f| &f.bbox));
    let english: Vec<BBox> = found.iter().filter(|f| !is_rtl(&f.text)).map(|f| f.bbox).collect();
    found.sort_by(|a, b| a.bbox.x0.total_cmp(&b.bbox.x0));
    let mut out: Vec<Found> = Vec::with_capacity(found.len());
    for f in found {
        let before = out.iter_mut().filter(|o| goes_on(o, &f, &english, height));
        match before.max_by(|a, b| a.bbox.x1.total_cmp(&b.bbox.x1)) {
            Some(o) => {
                let words = o.text.split_whitespace().count() as u32;
                let (a, b) = (o.text.chars().count() as f32, f.text.chars().count() as f32);
                o.confidence = (o.confidence * a + f.confidence * b) / (a + b);
                o.doubts.extend(f.doubts.iter().map(|d| d + words));
                if o.words.len() == words as usize && f.words.len() == f.text.split_whitespace().count() {
                    o.words.extend(f.words);
                } else {
                    o.words.clear();
                }
                o.guesses.extend(f.guesses);
                o.text = format!("{} {}", o.text, f.text);
                o.bbox = o.bbox.union(&f.bbox);
            }
            None => out.push(f),
        }
    }
    out
}

fn goes_on(before: &Found, after: &Found, english: &[BBox], height: f32) -> bool {
    let (a, b) = (&before.bbox, &after.bbox);
    let same_row = a.overlap_y(b) > 0.6 * a.height().min(b.height()) && b.x0 > a.x1 - 0.5 * height;
    let latin = |f: &Found| !is_rtl(&f.text) && f.text.chars().any(|c| c.is_ascii_alphabetic());
    same_row
        && latin(before)
        && latin(after)
        && english.iter().any(|c| {
            let near = (c.center_y() - a.center_y()).abs();
            near > 0.6 * height && near < 2.5 * height && c.x0 < a.x1 - height && c.x1 > b.x0 + height
        })
}

/// A commentary only makes sense beside the text it explains.
fn drop_lone_commentary(regions: &mut [Region]) {
    let has = |role| regions.iter().any(|r| r.role == role);
    if !(has(Role::Matn) && has(Role::Sharh)) {
        for r in regions.iter_mut().filter(|r| matches!(r.role, Role::Matn | Role::Sharh)) {
            r.role = Role::Body;
        }
    }
}

/// The smallest region that holds the middle of the line.
fn region_of(line: &BBox, regions: &[Region]) -> Option<usize> {
    (0..regions.len())
        .filter(|&i| !matches!(regions[i].role, Role::Table | Role::Figure) || regions[i].score >= 0.5)
        .filter(|&i| holds(&regions[i].bbox, line))
        .min_by(|&a, &b| regions[a].bbox.area().total_cmp(&regions[b].bbox.area()))
}

/// Puts lines in reading order: running header, text, footnotes, page number. Lines of one region
/// stay together, and so do the verses of a poem.
fn arrange(lines: Vec<(Option<usize>, Line)>) -> Vec<Line> {
    let height = typical_height(lines.iter().filter(|(_, l)| !l.is_picture()).map(|(_, l)| &l.bbox));
    let (regions, mut lines): (Vec<Option<usize>>, Vec<Line>) = lines.into_iter().unzip();
    let poems = find_poems(&lines);
    let areas: Vec<BBox> = poems.iter().map(|p| poem_area(p, &lines)).collect();
    // Every line's poem, or the number of poems above it, which part the text around them.
    let mut poem_of: Vec<Option<usize>> = vec![None; lines.len()];
    for (k, poem) in poems.iter().enumerate() {
        for &(first, second) in poem {
            for i in [first, second] {
                poem_of[i] = Some(k);
                lines[i].role = Role::Verse;
            }
            lines[first].starts_paragraph = true;
        }
    }
    // A region can lie inside another one and part its lines, too.
    let mut inside: BTreeMap<usize, Vec<BBox>> = BTreeMap::new();
    for (region, l) in regions.iter().zip(&lines).filter(|(_, l)| part_of(l) == 1 && l.role != Role::Verse) {
        inside.entry(region.unwrap_or(LOOSE)).or_default().push(l.bbox);
    }
    inside.remove(&LOOSE);
    let parting: BTreeMap<usize, Vec<BBox>> = inside.keys().map(|&r| (r, parting(r, &inside))).collect();
    let above = |r: usize, l: &Line| {
        let areas = areas.iter().chain(parting.get(&r).into_iter().flatten());
        areas.filter(|a| a.center_y() < l.bbox.center_y() && a.overlap_x(&l.bbox) > 0.0).count()
    };
    let column = column(&lines);
    let mut parts: [BTreeMap<(usize, usize), Vec<Line>>; 4] = Default::default();
    for (n, (region, l)) in regions.into_iter().zip(lines).enumerate() {
        let part = part_of(&l);
        // A line outside every region is a block of its own.
        let key = match (poem_of[n], region) {
            (Some(k), _) => (POEMS + k, 0),
            (None, Some(r)) if l.cell.is_some() => (r, 0),
            (None, Some(r)) => (r, above(r, &l)),
            (None, None) => (LOOSE, n),
        };
        parts[part].entry(key).or_default().push(l);
    }
    let mut out = Vec::new();
    for part in parts {
        let is_loose: Vec<bool> = part.keys().map(|k| k.0 == LOOSE).collect();
        let mut blocks: Vec<Vec<Line>> = part.into_values().collect();
        let boxes: Vec<BBox> = blocks.iter().map(|b| edges(b.iter().map(|l| l.bbox).collect())).collect();
        // Lines outside every region that follow each other are treated as one block.
        let mut loose: Vec<Line> = Vec::new();
        for i in reading_order(&boxes, height) {
            if is_loose[i] {
                loose.append(&mut blocks[i]);
                continue;
            }
            out.append(&mut read_loose(&mut loose, height, column));
            let block = std::mem::take(&mut blocks[i]);
            if block[0].role == Role::Verse {
                out.append(&mut in_rows(block));
                continue;
            }
            if block[0].cell.is_some() {
                put_table(block, height, &mut out);
                continue;
            }
            let mut block = in_order(block, height, block_order);
            mark_paragraphs(&mut block, column);
            out.extend(block);
        }
        out.append(&mut read_loose(&mut loose, height, column));
    }
    mark_centered(&mut out);
    out
}

/// Adds the lines of a table row by row.
fn put_table(lines: Vec<Line>, height: f32, out: &mut Vec<Line>) {
    let mut cells: BTreeMap<(u16, u16), Vec<Line>> = BTreeMap::new();
    for l in lines {
        cells.entry(l.cell.map_or((0, 0), |c| (c.row, c.col))).or_default().push(l);
    }
    for cell in cells.into_values() {
        let mut cell = in_order(cell, height, block_order);
        mark_paragraphs(&mut cell, None);
        out.extend(cell);
    }
}

/// Puts the lines of a block in order. Arabic beside English is a translation, read one column
/// after the other.
fn in_order(block: Vec<Line>, height: f32, usual: fn(&[BBox], f32) -> Vec<usize>) -> Vec<Line> {
    let boxes: Vec<BBox> = block.iter().map(|l| l.bbox).collect();
    let rtl = block.iter().filter(|l| is_rtl(&l.text)).count();
    let translation = rtl >= 2 && block.len() - rtl >= 2 && in_two_columns(&block);
    let order = if translation { reading_order(&boxes, height) } else { usual(&boxes, height) };
    let mut block: Vec<Option<Line>> = block.into_iter().map(Some).collect();
    order.into_iter().filter_map(|k| block[k].take()).collect()
}

/// Takes the lines gathered so far, which are in reading order already.
fn read_loose(loose: &mut Vec<Line>, height: f32, column: Option<BBox>) -> Vec<Line> {
    let mut lines = in_order(std::mem::take(loose), height, |boxes, _| (0..boxes.len()).collect());
    mark_paragraphs(&mut lines, column);
    lines
}

/// Block numbers that no region of the layout has.
const LOOSE: usize = usize::MAX;
const POEMS: usize = usize::MAX / 2;
const TABLES: usize = usize::MAX / 4;
const PLAIN_TABLES: usize = usize::MAX / 8;
const PICTURES: usize = usize::MAX / 16;

fn poem_area(poem: &[Verse], lines: &[Line]) -> BBox {
    let boxes = poem.iter().map(|&(a, b)| lines[a].bbox.union(&lines[b].bbox));
    boxes.reduce(|a, b| a.union(&b)).expect("a poem has verses")
}

/// Orders a poem verse by verse. Its lines come in pairs: each first half has one second half.
fn in_rows(lines: Vec<Line>) -> Vec<Line> {
    let (mut firsts, mut seconds): (Vec<Line>, Vec<Line>) = lines.into_iter().partition(|l| l.starts_paragraph);
    for half in [&mut firsts, &mut seconds] {
        half.sort_by(|a, b| a.bbox.center_y().total_cmp(&b.bbox.center_y()));
    }
    firsts.into_iter().zip(seconds).flat_map(|(a, b)| [a, b]).collect()
}

/// Marks headings and short lines that stand in the middle of the text's width.
fn mark_centered(lines: &mut [Line]) {
    let text = |l: &&Line| matches!(l.role, Role::Body | Role::Heading | Role::Verse | Role::Footnote);
    let Some(area) = lines.iter().filter(text).map(|l| l.bbox).reduce(|a, b| a.union(&b)) else { return };
    let alone = |i: usize| {
        let b = &lines[i].bbox;
        lines.iter().enumerate().all(|(k, l)| k == i || l.bbox.overlap_y(b) < 0.3 * b.height())
    };
    let centered: Vec<bool> = (0..lines.len())
        .map(|i| {
            let b = &lines[i].bbox;
            let (right, left) = (area.x1 - b.x1, b.x0 - area.x0);
            matches!(lines[i].role, Role::Body | Role::Heading)
                && lines[i].starts_paragraph
                && lines.get(i + 1).is_none_or(|n| n.starts_paragraph || n.role != lines[i].role)
                && right.min(left) > 0.15 * area.width()
                && (right - left).abs() < 0.06 * area.width()
                && alone(i)
        })
        .collect();
    for (l, centered) in lines.iter_mut().zip(centered) {
        if centered {
            l.align = Some(Align::Center);
        }
    }
}

/// Header, text, footnotes and page number follow each other.
fn part_of(line: &Line) -> usize {
    match line.role {
        Role::Header => 0,
        Role::Footnote => 2,
        Role::PageNumber => 3,
        _ => 1,
    }
}

/// The regions that lie between the lines of region `r`, with nothing of it at their side.
fn parting(r: usize, regions: &BTreeMap<usize, Vec<BBox>>) -> Vec<BBox> {
    let own = &regions[&r];
    let between = |a: &BBox| {
        let under = |b: &&BBox| b.overlap_x(a) > 0.0;
        own.iter().filter(under).any(|b| b.center_y() < a.y0)
            && own.iter().filter(under).any(|b| b.center_y() > a.y1)
            && !own.iter().any(|b| b.overlap_y(a) > 0.3 * b.height().min(a.height()))
    };
    let others = regions.iter().filter(|(k, _)| **k != r).map(|(_, boxes)| edges(boxes.clone()));
    others.filter(between).collect()
}

/// The place of a block. One line in ten may stick out, as where a stain was taken for a part of it.
fn edges(boxes: Vec<BBox>) -> BBox {
    let all = boxes[1..].iter().fold(boxes[0], |a, b| a.union(b));
    let skip = if boxes.len() < 5 { 0 } else { boxes.len().div_ceil(10) };
    let nth = |mut sides: Vec<f32>| {
        sides.sort_by(f32::total_cmp);
        sides[skip]
    };
    let x0 = nth(boxes.iter().map(|b| b.x0).collect());
    let x1 = -nth(boxes.iter().map(|b| -b.x1).collect());
    BBox { x0, x1, ..all }
}

/// The place of the text, where it runs in one column down the page.
fn column(lines: &[Line]) -> Option<BBox> {
    let text: Vec<BBox> = lines.iter().filter(|l| l.role == Role::Body).map(|l| l.bbox).collect();
    let beside = |a: &BBox| text.iter().any(|b| b != a && b.overlap_y(a) > 0.5 * b.height().min(a.height()));
    (text.len() >= 8 && !text.iter().any(beside)).then(|| edges(text.clone()))
}

/// Whether Arabic stands on one side and another script on the other. In a dictionary their lines mix.
fn in_two_columns(block: &[Line]) -> bool {
    let middle = |rtl: bool| {
        let mut at: Vec<f32> =
            block.iter().filter(|l| is_rtl(&l.text) == rtl).map(|l| (l.bbox.x0 + l.bbox.x1) / 2.0).collect();
        at.sort_by(f32::total_cmp);
        at[at.len() / 2]
    };
    let gap = (middle(true) + middle(false)) / 2.0;
    let across = |l: &&Line| l.bbox.x0 < gap - l.bbox.height() && l.bbox.x1 > gap + l.bbox.height();
    block.iter().filter(across).count() * 5 <= block.len()
}

/// Inside a block, a paragraph starts after a short last line, at an indented first line, after a
/// wide gap or where the column changes.
///
/// `column` is where the text of the whole page stands, which tells what a short line is in a small block.
fn mark_paragraphs(block: &mut [Line], column: Option<BBox>) {
    if block.is_empty() {
        return;
    }
    // Left-to-right text is measured as if seen in a mirror.
    let rtl = block.iter().filter(|l| is_rtl(&l.text)).count() * 2 >= block.len();
    let seen = |b: BBox| if rtl { b } else { BBox::new(-b.x1, b.y0, -b.x0, b.y1) };
    let boxes: Vec<BBox> = block.iter().map(|l| seen(l.bbox)).collect();
    // A quotation stands in from both sides of the column.
    let column = column.map(seen).filter(|_| boxes.len() < 6);
    // The later lines of a numbered note are often set in from its number, not new paragraphs.
    let set_in = |b: &BBox| b.x1 < boxes[0].x1 - 0.5 * b.height();
    let entry = |l: &Line| begins_with_dash(&l.text) || is_entry(&l.text);
    let entries = entry(&block[0]) && boxes.iter().filter(|b| set_in(b)).count() * 2 >= boxes.len() - 1;
    let numbered = block.iter().any(begins_with_number) || entries && boxes.len() > 1;
    let mut from = 0;
    for i in 1..=boxes.len() {
        if i < boxes.len() && !changes_column(&boxes, i) {
            continue;
        }
        let edges = boxes[from..i].iter().skip(1).fold(boxes[from], |a, b| a.union(b));
        let wide = column.map_or(edges, |c| edges.union(&c));
        block[from].starts_paragraph = true;
        for k in from + 1..i {
            let (a, b) = (&boxes[k - 1], &boxes[k]);
            let size = a.height().min(b.height());
            let ended = block[k - 1].text.trim_end().ends_with(['.', '!', '؟', '?', ':']);
            let short = a.x0 > wide.x0 + 1.2 * size;
            let speaks = ended && begins_with_dash(&block[k].text);
            let set_in = ended && short && (b.x1 < wide.x1 - 0.5 * size) && !numbered;
            block[k].starts_paragraph = block[k - 1].role != block[k].role
                || is_rtl(&block[k - 1].text) != is_rtl(&block[k].text) && a.overlap_x(b) < size
                || a.overlap_y(b) <= 0.5 * size
                    && (speaks
                        || set_in
                        || b.y0 - a.y1 > 1.2 * size
                        || !numbered && b.x1 < edges.x1 - 0.9 * size
                        || a.x0 > edges.x0 + 2.5 * size
                        || begins_with_number(&block[k])
                        || entries && entry(&block[k]));
        }
        from = i;
    }
}

/// Whether line `i` starts well to the side of the line before it, and not only by an indent.
fn changes_column(boxes: &[BBox], i: usize) -> bool {
    let (a, b) = (&boxes[i - 1], &boxes[i]);
    let far = 3.0 * a.height().min(b.height());
    if a.overlap_y(b) > 0.5 * a.height().min(b.height()) {
        return false;
    }
    let narrower = boxes.get(i + 1).is_some_and(|c| b.x0 > a.x0 + far && c.x0 > a.x0 + far);
    (a.x1 - b.x1).abs() > far || narrower
}

/// A footnote such as `(1) ...` always starts its own paragraph.
fn begins_with_number(line: &Line) -> bool {
    line.role == Role::Footnote && starts_with_number(&line.text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_read_again_takes_the_place_of_its_block() {
        let line = |id, y: f32, role, text: &str| Line {
            id,
            role,
            starts_paragraph: true,
            ..Line::new(BBox::new(0., y, 100., y + 15.), text)
        };
        let page = [
            line(1, 0., Role::Heading, "عنوان"),
            line(2, 40., Role::Footnote, "حاشيه"),
            line(3, 80., Role::Body, "نص"),
        ];
        let area = BBox::new(0., 40., 100., 55.);
        let texts = |l: &[Line]| l.iter().map(|l| (l.text.clone(), l.role)).collect::<Vec<_>>();
        let out = put_read(&page, Some(1), vec![line(7, 40., Role::Body, "حاشية")], area);
        assert_eq!(texts(&out)[1], ("حاشية".into(), Role::Footnote));
        assert_eq!((out.len(), out[1].id), (3, 0));
        let new = BBox::new(0., 20., 100., 35.);
        let out = put_read(&page, None, vec![line(0, 20., Role::Header, "جديد")], new);
        assert_eq!(texts(&out)[1], ("جديد".into(), Role::Body));
    }

    #[test]
    fn two_readings_are_compared_line_by_line() {
        let line = |id, x: f32, y: f32, text: &str| Line { id, ..Line::new(BBox::new(x, y, x + 40., y + 15.), text) };
        let mut page = vec![line(1, 0., 0., "سطر أول"), line(2, 0., 20., "سطر ثان")];
        page[1].bbox.x1 = 100.;
        let other =
            [line(0, 0., 1., "سطر  أول"), line(0, 60., 21., "سطر"), line(0, 0., 21., "ثانٍ"), line(0, 0., 60., "ثالث")];
        let found = differences(&page, &other);
        let seen: Vec<_> = found.iter().map(|o| (o.line, o.text.as_str())).collect();
        assert_eq!(seen, [(Some(2), "سطر ثانٍ"), (None, "ثالث")]);
        let out = take_lines(&page, found);
        assert_eq!(out.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["سطر أول", "سطر ثانٍ", "ثالث"]);
    }

    fn line(x0: f32, y0: f32, x1: f32, role: Role, text: &str) -> (Option<usize>, Line) {
        let line = Line { role, ..Line::new(BBox::new(x0, y0, x1, y0 + 20.0), text) };
        (Some(role as usize), line)
    }

    #[test]
    fn a_title_with_a_number_is_known() {
        let guess =
            |word: &str, instead: &str| Guess { word: word.into(), instead: vec!["التصل".into(), instead.into()] };
        let line = |text: &str| Line {
            doubts: vec![0],
            guesses: vec![guess("القصل", "الفصل")],
            ..Line::new(BBox::new(0., 0., 9., 9.), text)
        };
        let mut lines = [line("القصل الرابع:"), line("القصل من كتابه")];
        settle_titles(&mut lines);
        assert_eq!(lines[0].text, "الفصل الرابع:");
        assert_eq!((&lines[0].doubts[..], &lines[0].guesses[0]), (&[0][..], &guess("الفصل", "القصل")));
        assert_eq!(lines[1].text, "القصل من كتابه");
    }

    #[test]
    fn a_sentence_goes_on_under_a_picture_at_its_right() {
        let new = |x1: f32, y: f32, text: &str| {
            let (_, l) = line(0., y, x1, Role::Body, text);
            Line { starts_paragraph: true, ..l }
        };
        let picture = Line { role: Role::Figure, ..Line::new(BBox::new(300., 0., 500., 50.), "") };
        let lines = |end: &str| {
            vec![picture.clone(), new(280., 0., "خرج الرجل"), new(280., 25., end), new(500., 60., "الباكر")]
        };
        let starts = |end: &str| after_paragraphs(lines(end)).last().unwrap().starts_paragraph;
        assert!(!starts("في الصباح"));
        assert!(starts("في الصباح."));
    }

    #[test]
    fn a_region_inside_a_column_is_read_in_its_place() {
        let body = |region, x0, y, x1| (Some(region), line(x0, y, x1, Role::Body, "نص").1);
        // The paragraphs 1 and 2 are regions of their own in the right column, 0. A stain makes a line of the left
        // column, 3, reach into the right one.
        let mut lines: Vec<_> = (0..4).map(|k| body(1, 420., 30. * k as f32, 800.)).collect();
        lines.extend((4..8).map(|k| body(0, 420., 30. * k as f32, 800.)));
        lines.extend((8..10).map(|k| body(2, 420., 30. * k as f32, 800.)));
        lines.extend((10..14).map(|k| body(0, 420., 30. * k as f32, 800.)));
        lines.extend((0..14).map(|k| body(3, 0., 30. * k as f32 + 12., if k == 9 { 430. } else { 400. })));
        let mut mixed = lines.clone();
        mixed.reverse();
        let places = |l: Vec<Line>| l.iter().map(|l| (l.bbox.x0, l.bbox.y0)).collect::<Vec<_>>();
        assert_eq!(places(arrange(mixed)), places(lines.into_iter().map(|l| l.1).collect()));
    }

    #[test]
    fn a_dictionary_is_read_row_by_row() {
        let mut lines = Vec::new();
        for k in 0..4 {
            let y = 60. * k as f32;
            lines.push(line(200., y, 400., Role::Body, "معنى"));
            lines.push(line(0., y, 180., Role::Body, "word"));
            lines.push(line(0., y + 30., 400., Role::Body, "شرح طويل"));
        }
        let texts = |l: Vec<Line>| l.into_iter().map(|l| l.text).collect::<Vec<_>>();
        assert_eq!(texts(arrange(lines.clone()))[..4], ["معنى", "word", "شرح طويل", "معنى"]);
        lines.retain(|(_, l)| l.bbox.width() < 300.);
        assert_eq!(texts(arrange(lines))[..5], ["معنى", "معنى", "معنى", "معنى", "word"]);
    }

    #[test]
    fn what_people_say_is_no_title() {
        let roles = |texts: &[&str]| {
            let mut lines: Vec<_> =
                texts.iter().enumerate().map(|(k, t)| line(0., 30. * k as f32, 90., Role::Heading, t)).collect();
            plain_headings(&mut lines);
            lines.into_iter().map(|l| l.1.role).collect::<Vec<_>>()
        };
        assert_eq!(roles(&["- وعد بأن يعود.", "فقال جارود:"]), [Role::Body, Role::Body]);
        assert_eq!(roles(&["د - إعداد تصميم الإنشاءات."]), [Role::Body]);
        assert_eq!(roles(&["- في عقد البيع:"]), [Role::Heading]);
        assert_eq!(roles(&["باب ما جاء في الصلاة."]), [Role::Heading]);
    }

    #[test]
    fn a_new_speaker_begins_a_paragraph() {
        let speech = ["فقالت جان:", "- لقد خرج.", "- إذا فأنت التي فتحت له الباب؟", "فأحنت رأسها."];
        let lines = speech.iter().enumerate().map(|(k, t)| line(300., 26. * k as f32, 700., Role::Body, t)).collect();
        assert_eq!(arrange(lines).iter().map(|l| l.starts_paragraph).collect::<Vec<_>>(), [true, true, true, false]);
    }

    #[test]
    fn the_lines_of_an_entry_that_are_set_in_belong_to_it() {
        let text = ["(f) one", "two", "three", "(g) four", "five"];
        let at = |k: usize| if text[k].starts_with('(') { 0. } else { 30. };
        let lines = (0..5).map(|k| line(at(k), 26. * k as f32, 400., Role::Body, text[k])).collect();
        assert_eq!(
            arrange(lines).iter().map(|l| l.starts_paragraph).collect::<Vec<_>>(),
            [true, false, false, true, false]
        );
    }

    #[test]
    fn header_and_footnotes_go_around_the_text() {
        let out = arrange(vec![
            line(100., 900., 120., Role::PageNumber, "٥"),
            line(0., 800., 400., Role::Footnote, "(١) حاشية"),
            line(0., 100., 400., Role::Body, "أول"),
            line(0., 10., 400., Role::Header, "رأس"),
        ]);
        let texts: Vec<_> = out.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["رأس", "أول", "(١) حاشية", "٥"]);
    }

    #[test]
    fn paragraphs_start_at_indents_and_after_short_lines() {
        let out = arrange(vec![
            line(0., 0., 370., Role::Body, "أ"), // indented first line
            line(0., 26., 400., Role::Body, "ب"),
            line(200., 52., 400., Role::Body, "ج"), // short last line
            line(0., 78., 400., Role::Body, "د"),
            line(0., 104., 400., Role::Body, "هـ"),
        ]);
        let starts: Vec<_> = out.iter().map(|l| l.starts_paragraph).collect();
        assert_eq!(starts, [true, false, false, true, false]);
    }

    #[test]
    fn numbered_footnotes_are_separate() {
        let out = arrange(vec![
            line(0., 0., 400., Role::Footnote, "(١) انظر"),
            line(0., 26., 400., Role::Footnote, "تتمة"),
            line(0., 52., 400., Role::Footnote, "(٢) انظر"),
        ]);
        let starts: Vec<_> = out.iter().map(|l| l.starts_paragraph).collect();
        assert_eq!(starts, [true, false, true]);
    }

    #[test]
    fn a_poem_is_read_verse_by_verse_between_its_text() {
        let verse = |y: f32, region, x: f32, text: &str| {
            let (_, l) = line(x, y, x + 180., Role::Body, text);
            (Some(region), l)
        };
        // The text above and below is one region; the halves were taken for two columns.
        let out = arrange(vec![
            line(0., 0., 400., Role::Body, "وقال في صباه وهو يذكر أيام الشباب"),
            verse(30., 90, 220., "محبي قيامي"),
            verse(60., 90, 220., "أرى من فرندي"),
            verse(30., 91, 0., "سليما من القتل"),
            verse(60., 91, 0., "جودة الصقل"),
            line(0., 90., 400., Role::Body, "ثم قال بعد ذلك في موضع آخر من الكتاب"),
        ]);
        let got: Vec<_> = out.iter().map(|l| (l.text.as_str(), l.role, l.starts_paragraph)).collect();
        assert_eq!(got[1], ("محبي قيامي", Role::Verse, true));
        assert_eq!(got[2], ("سليما من القتل", Role::Verse, false));
        assert_eq!(got[3], ("أرى من فرندي", Role::Verse, true));
        assert_eq!(got[4], ("جودة الصقل", Role::Verse, false));
        assert_eq!((got[5].1, got[5].2), (Role::Body, true));
    }

    #[test]
    fn the_words_of_a_wide_line_are_joined_but_not_columns() {
        let word = |x0: f32, y: f32, x1: f32, text: &str| Found {
            bbox: BBox::new(x0, y, x1, y + 20.),
            text: text.into(),
            confidence: 1.0,
            doubts: vec![0],
            guesses: vec![],
            words: vec![],
            role: None,
        };
        let words =
            [word(320., 30., 400., "during"), word(0., 30., 80., "venture"), word(160., 30., 240., "presented")];
        let mut spread = vec![word(0., 0., 400., "maintain the composition of the joint")];
        spread.extend(words.clone());
        let joined = join_words(spread);
        assert_eq!(joined.len(), 2);
        let line = joined.iter().find(|f| f.bbox.y0 == 30.).unwrap();
        assert_eq!((line.text.as_str(), &line.doubts), ("venture presented during", &vec![0, 1, 2]));
        // Without a line that runs through, they can be columns.
        assert_eq!(join_words(words.to_vec()).len(), 3);
    }

    #[test]
    fn a_lone_heading_in_the_middle_is_centered() {
        let out = arrange(vec![
            line(150., 0., 250., Role::Heading, "عنوان"),
            line(0., 40., 400., Role::Body, "سطر طويل"),
            line(300., 70., 400., Role::Body, "آخر"),
        ]);
        assert_eq!(out.iter().map(|l| l.align).collect::<Vec<_>>(), [Some(Align::Center), None, None]);
    }

    #[test]
    fn a_picture_beside_a_paragraph_stands_after_it() {
        let text = |y: f32, starts: bool, text: &str| Line {
            starts_paragraph: starts,
            ..Line::new(BBox::new(0., y, 400., y + 20.), text)
        };
        let figure = || Line { role: Role::Figure, ..Line::new(BBox::new(0., 60., 100., 160.), "") };
        let caption = || Line { role: Role::Caption, ..text(160., true, "شكل ١") };
        let order = |last: &str| {
            let first = text(0., true, last);
            let lines = vec![
                first,
                figure(),
                caption(),
                text(180., true, "تتمة"),
                text(210., false, "آخر"),
                text(240., true, "جديدة"),
            ];
            after_paragraphs(lines).into_iter().map(|l| (l.text, l.starts_paragraph)).collect::<Vec<_>>()
        };
        let got = order("جملة لم");
        let texts: Vec<_> = got.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(texts, ["جملة لم", "تتمة", "آخر", "", "شكل ١", "جديدة"]);
        assert!(!got[1].1);
        assert_eq!(order("جملة تمت.")[1].0, "");
    }

    #[test]
    fn a_marked_picture_stands_after_the_paragraph_above_it() {
        let text = |y: f32, starts: bool, role: Role, text: &str| Line {
            starts_paragraph: starts,
            role,
            ..Line::new(BBox::new(0., y, 400., y + 20.), text)
        };
        let lines = [
            text(0., true, Role::Body, "أول"),
            text(30., false, Role::Body, "تتمة"),
            text(60., true, Role::Body, "كلمة في الصورة"),
            text(200., true, Role::Footnote, "(١) حاشية"),
        ];
        let texts = |lines: &[Line]| lines.iter().map(|l| (l.text.clone(), l.role)).collect::<Vec<_>>();
        let got = texts(&make_picture(&lines, BBox::new(0., 55., 400., 150.)));
        let new = (String::new(), Role::Figure);
        assert_eq!((got.len(), &got[2]), (5, &("كلمة في الصورة".to_owned(), Role::Figure)));
        assert!(got[1].0 == "تتمة" && got[3] == new && got[4].1 == Role::Footnote);
        // Beside the first line: not inside its paragraph.
        assert_eq!(texts(&make_picture(&lines, BBox::new(0., 0., 60., 22.)))[2], new);
        assert_eq!(make_picture(&[], BBox::new(0., 0., 9., 9.)).len(), 1);
    }

    #[test]
    fn a_blessing_after_another_word_is_doubtful() {
        let line = |text: &str| Line::new(BBox::new(0., 0., 1., 1.), text);
        let mut lines = [line("ينظر ﷺ إلى الماء"), line("قال رَسُولَ اللَّهِ"), line("ﷺ إن النبيّ ﷺ")];
        doubt_blessings(&mut lines);
        assert_eq!(lines.map(|l| l.doubts), [vec![1], vec![], vec![]]);
    }

    #[test]
    fn chosen_lines_become_a_table() {
        let texts = ["قبل", "ب١", "أ١", "أ٢", "ب٢", "بعد"];
        let places = [(0., 0.), (0., 30.), (200., 30.), (200., 60.), (0., 60.), (0., 90.)];
        let lines: Vec<Line> =
            texts.iter().zip(places).map(|(t, (x, y))| Line::new(BBox::new(x, y, x + 100., y + 20.), *t)).collect();
        let out = make_table(&lines, &[1, 2, 3, 4]).unwrap();
        let got: Vec<_> = out.iter().map(|l| (l.text.as_str(), l.cell.map(|c| (c.row, c.col)))).collect();
        let cell = |r, c| Some((r, c));
        assert_eq!(
            got,
            [
                ("قبل", None),
                ("أ١", cell(0, 0)),
                ("ب١", cell(0, 1)),
                ("أ٢", cell(1, 0)),
                ("ب٢", cell(1, 1)),
                ("بعد", None)
            ]
        );
        assert!(make_table(&lines, &[1]).is_none());
    }
}
