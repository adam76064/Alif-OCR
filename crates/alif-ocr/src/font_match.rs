//! Finds which font looks most like the letters of a book. The words are known once they are read, so
//! each is drawn in every font and laid over the page. Nothing has to be trained, and the answer is always
//! a font that is there.

use crate::fonts::Pen;
use crate::image_ops::percentile;
use alif_core::{BBox, Project, Role};
use anyhow::Result;
use image::GrayImage;
use rustybuzz::{ttf_parser, Face, UnicodeBuffer};

/// Words are compared at this height, from the top of their ink to its bottom.
const HIGH: usize = 28;

/// The name of the font a person chose for the saved files, in the notes of the book.
const FONT: &str = "font";
/// So many words are enough, from so many pages spread over the book.
const WORDS: usize = 80;
const PAGES: usize = 6;

/// The Arabic fonts of this computer, by name.
pub struct Fonts {
    all: fontdb::Database,
    list: Vec<(String, fontdb::ID)>,
}

impl Fonts {
    pub fn installed() -> Self {
        let mut all = fontdb::Database::new();
        all.load_system_fonts();
        Self::of(all)
    }

    fn of(all: fontdb::Database) -> Self {
        let mut faces: Vec<&fontdb::FaceInfo> = all.faces().filter(|f| f.style == fontdb::Style::Normal).collect();
        // The plain face of each family. Some call their only one medium or bold.
        faces.sort_by_key(|f| f.weight.0.abs_diff(fontdb::Weight::NORMAL.0));
        let mut list: Vec<(String, fontdb::ID)> = faces
            .into_iter()
            .filter(|f| all.with_face_data(f.id, has_arabic).unwrap_or(false))
            // Hidden system fonts begin with a dot.
            .filter_map(|f| f.families.first().map(|(name, _)| (name.clone(), f.id)))
            .filter(|(name, _)| !name.starts_with('.'))
            .collect();
        list.sort_by(|a, b| a.0.cmp(&b.0));
        list.dedup_by(|a, b| a.0 == b.0);
        Self { all, list }
    }

    pub fn names(&self) -> Vec<String> {
        self.list.iter().map(|(name, _)| name.clone()).collect()
    }

    /// The font that looks most like the book, when one clearly does.
    pub fn closest(&self, book: &Project) -> Result<Option<String>> {
        Ok(self.best(&words_of(book)?))
    }

    fn best(&self, words: &[Sample]) -> Option<String> {
        // Chance decides among fewer words.
        if words.len() < 10 {
            return None;
        }
        let rate = |id, words: &[Sample]| self.all.with_face_data(id, |data, index| likeness(data, index, words))?;
        let ranked = |fonts: &[(String, fontdb::ID)], words: &[Sample]| {
            let mut rated: Vec<(f32, (String, fontdb::ID))> =
                fonts.iter().filter_map(|f| Some((rate(f.1, words)?, f.clone()))).collect();
            rated.sort_by(|a, b| b.0.total_cmp(&a.0));
            rated
        };
        // A few words sort out most fonts, as there can be hundreds.
        let few: Vec<_> = ranked(&self.list, &words[..10]).into_iter().take(8).map(|(_, f)| f).collect();
        let rated = ranked(&few, words);
        let (first, second) = (rated.first()?, rated.get(1).map_or(0.0, |r| r.0));
        // A font the book is set in gave 0.89 or more on clean pages, others 0.81 at the most. Old type gave less.
        (first.0 > 0.85 || first.0 > 0.7 && first.0 - second > 0.08).then(|| first.1 .0.clone())
    }
}

fn has_arabic(data: &[u8], index: u32) -> bool {
    let Ok(face) = ttf_parser::Face::parse(data, index) else { return false };
    "ابةحسعقكمهويىإ".chars().all(|c| face.glyph_index(c).is_some())
}

/// The font chosen for the saved files, if a person chose one.
pub fn chosen_font(book: &Project) -> Result<Option<String>> {
    book.note(FONT)
}

/// Sets the font of the saved files. Without one, it is the one most like the book.
pub fn choose_font(book: &mut Project, name: Option<&str>) -> Result<()> {
    book.set_note(FONT, name)
}

/// The font for the saved files: the chosen one, or else the one most like the book.
pub fn book_font(book: &Project) -> Result<Option<String>> {
    match chosen_font(book)? {
        Some(name) => Ok(Some(name)),
        None => Fonts::installed().closest(book),
    }
}

/// Words from pages all over the book.
fn words_of(book: &Project) -> Result<Vec<Sample>> {
    let pages = book.pages()?;
    let mut words = Vec::new();
    let step = pages.len().div_ceil(PAGES).max(1);
    for info in pages.iter().skip(step / 2).step_by(step) {
        let page = book.page(info.id)?;
        let lines = page.lines.iter().filter(|l| matches!(l.role, Role::Body | Role::Matn | Role::Table));
        let mut lines = lines.filter(|l| !l.text.is_empty()).peekable();
        if lines.peek().is_none() {
            continue;
        }
        let image = image::load_from_memory(&book.image(info.id)?)?.into_luma8();
        let most = words.len() + WORDS.div_ceil(pages.len().min(PAGES));
        for line in lines {
            words.extend(samples(&image, &line.bbox, &line.text));
            if words.len() >= most {
                break;
            }
        }
    }
    Ok(words)
}

/// A word of the book: its letters and its ink, cut close and made [`HIGH`] pixels high.
struct Sample {
    text: String,
    ink: Ink,
}

#[derive(Clone)]
struct Ink {
    w: usize,
    h: usize,
    /// 1 is ink, 0 paper.
    dark: Vec<f32>,
}

impl Ink {
    /// Cuts away the empty space around the ink.
    fn cut(&self) -> Option<Ink> {
        const SEEN: f32 = 0.4;
        let col = |x: &usize| (0..self.h).any(|y| self.dark[y * self.w + x] > SEEN);
        let row = |y: &usize| (0..self.w).any(|x| self.dark[y * self.w + x] > SEEN);
        let (x0, x1) = ((0..self.w).find(col)?, (0..self.w).rev().find(col)? + 1);
        let (y0, y1) = ((0..self.h).find(row)?, (0..self.h).rev().find(row)? + 1);
        let dark = (y0..y1).flat_map(|y| self.dark[y * self.w + x0..y * self.w + x1].iter().copied()).collect();
        Some(Ink { w: x1 - x0, h: y1 - y0, dark })
    }

    /// Averages the ink into a sheet of another size, which also evens out small differences.
    fn sized(&self, w: usize, h: usize) -> Ink {
        let mut dark = Vec::with_capacity(w * h);
        let (sx, sy) = (self.w as f32 / w as f32, self.h as f32 / h as f32);
        let parts = |i: usize, s: f32, most: usize| {
            let (a, b) = (i as f32 * s, (i + 1) as f32 * s);
            (a as usize..(b.ceil() as usize).min(most))
                .map(move |k| (k, (b.min(k as f32 + 1.0) - a.max(k as f32)).max(0.0)))
        };
        for y in 0..h {
            for x in 0..w {
                let mut sum = 0.0;
                for (j, wy) in parts(y, sy, self.h) {
                    for (i, wx) in parts(x, sx, self.w) {
                        sum += self.dark[j * self.w + i] * wx * wy;
                    }
                }
                dark.push(sum / (sx * sy));
            }
        }
        Ink { w, h, dark }
    }

    fn soft(&self) -> Ink {
        let at = |x: i32, y: i32| {
            if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
                0.0
            } else {
                self.dark[y as usize * self.w + x as usize]
            }
        };
        let dark = (0..self.h as i32)
            .flat_map(|y| (0..self.w as i32).map(move |x| (x, y)))
            .map(|(x, y)| {
                let mut sum = 0.0;
                for (dy, a) in [(-1, 1.0), (0, 2.0), (1, 1.0)] {
                    for (dx, b) in [(-1, 1.0), (0, 2.0), (1, 1.0)] {
                        sum += at(x + dx, y + dy) * a * b;
                    }
                }
                sum / 16.0
            })
            .collect();
        Ink { dark, ..*self }
    }
}

/// The words of a line that can be told apart on its picture. `text` is the line as read.
fn samples(page: &GrayImage, place: &BBox, text: &str) -> Vec<Sample> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let arabic = |w: &str| w.chars().all(|c| matches!(c, '\u{621}'..='\u{652}'));
    if words.len() < 2 {
        return Vec::new();
    }
    let (x0, y0) = (place.x0.max(0.0) as u32, place.y0.max(0.0) as u32);
    let (x1, y1) = ((place.x1 as u32).min(page.width()), (place.y1 as u32).min(page.height()));
    if x1 <= x0 + 8 || y1 <= y0 + 8 {
        return Vec::new();
    }
    let line = image::imageops::crop_imm(page, x0, y0, x1 - x0, y1 - y0).to_image();
    let (black, white) = (percentile(&line, 2.0) as f32, percentile(&line, 80.0) as f32);
    if white - black < 60.0 {
        return Vec::new();
    }
    let (w, h) = (line.width() as usize, line.height() as usize);
    let dark = line.as_raw().iter().map(|&p| ((white - p as f32) / (white - black)).clamp(0.0, 1.0)).collect();
    let ink = Ink { w, h, dark };
    let filled: Vec<bool> = (0..w).map(|x| (0..h).any(|y| ink.dark[y * w + x] > 0.4)).collect();
    let (Some(first), Some(last)) = (filled.iter().position(|f| *f), filled.iter().rposition(|f| *f)) else {
        return Vec::new();
    };
    let mut gaps: Vec<(usize, usize)> = Vec::new();
    let mut from = first;
    for x in first..=last {
        if filled[x] {
            if x > from + 1 {
                gaps.push((from + 1, x));
            }
            from = x;
        }
    }
    gaps.sort_by_key(|g| std::cmp::Reverse(g.1 - g.0));
    // The spaces between words must be clearly wider than those between letters.
    let wide = |k: usize| gaps.get(k).map_or(0, |g| g.1 - g.0) as f32;
    if gaps.len() < words.len() - 1 || wide(words.len() - 2) < 1.25 * wide(words.len() - 1) {
        return Vec::new();
    }
    gaps.truncate(words.len() - 1);
    gaps.sort();
    let starts = std::iter::once(first).chain(gaps.iter().map(|g| g.1));
    let ends = gaps.iter().map(|g| g.0).chain([last + 1]);
    let places: Vec<(usize, usize)> = starts.zip(ends).collect();
    let cut = |(word, (a, b)): (&&str, &(usize, usize))| {
        let dark = (0..h).flat_map(|y| ink.dark[y * w + a..y * w + b].iter().copied()).collect();
        let ink = Ink { w: b - a, h, dark }.cut()?;
        let wide = (ink.w * HIGH).div_ceil(ink.h);
        (ink.h > 8 && wide >= HIGH / 2 && wide < 12 * HIGH)
            .then(|| Sample { text: word.to_string(), ink: ink.sized(wide, HIGH).soft() })
    };
    words.iter().zip(places.iter().rev()).filter(|(w, _)| w.chars().count() >= 3 && arabic(w)).filter_map(cut).collect()
}

fn draw(face: &Face, text: &str) -> Option<Ink> {
    let mut buffer = UnicodeBuffer::new();
    buffer.push_str(text);
    buffer.guess_segment_properties();
    let shaped = rustybuzz::shape(face, &[], buffer);
    if shaped.glyph_infos().iter().any(|g| g.glyph_id == 0) {
        return None;
    }
    const SIZE: f32 = 64.0;
    let scale = SIZE / face.units_per_em() as f32;
    let width: i32 = shaped.glyph_positions().iter().map(|p| p.x_advance).sum();
    let (w, h) = ((width as f32 * scale) as usize + 2 * SIZE as usize, 4 * SIZE as usize);
    let mut pen = Pen::new(w, h);
    let (mut x, mut y) = (0, 0);
    for (glyph, p) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
        let left = SIZE + (x + p.x_offset) as f32 * scale;
        pen.place = [scale, 0.0, left, 0.0, -scale, 2.4 * SIZE - (y + p.y_offset) as f32 * scale];
        face.outline_glyph(ttf_parser::GlyphId(glyph.glyph_id as u16), &mut pen);
        x += p.x_advance;
        y += p.y_advance;
    }
    let mut dark = vec![0.0; w * h];
    pen.ink.for_each_pixel_2d(|x, y, ink| dark[y as usize * w + x as usize] = ink.min(1.0));
    Ink { w, h, dark }.cut()
}

/// How much a font looks like the words, up to 1. Nothing when it lacks letters.
fn likeness(font: &[u8], index: u32, samples: &[Sample]) -> Option<f32> {
    let face = Face::from_slice(font, index)?;
    let mut all = Vec::with_capacity(samples.len());
    for s in samples {
        let drawn = draw(&face, &s.text)?;
        let stretch = (drawn.w as f32 / drawn.h as f32) / (s.ink.w as f32 / s.ink.h as f32);
        let drawn = drawn.sized(s.ink.w, s.ink.h).soft();
        let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
        let same = dot(&drawn.dark, &s.ink.dark)
            / (dot(&drawn.dark, &drawn.dark) * dot(&s.ink.dark, &s.ink.dark)).sqrt().max(1e-6);
        all.push(same - 0.5 * stretch.ln().abs().min(1.0));
    }
    all.sort_by(f32::total_cmp);
    all.get(all.len() / 2).copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Luma;

    static AMIRI: &[u8] = include_bytes!("../fonts/Amiri-Regular.ttf");

    /// A line set in Amiri, as a scan would show it.
    fn line(words: &[&str]) -> (GrayImage, BBox) {
        let face = Face::from_slice(AMIRI, 0).unwrap();
        let mut page = GrayImage::from_pixel(900, 160, Luma([230]));
        let mut right = 880;
        for word in words {
            let ink = draw(&face, word).unwrap();
            right -= ink.w as u32 + 24;
            for (i, dark) in ink.dark.iter().enumerate() {
                let (x, y) = (right + (i % ink.w) as u32, 20 + (i / ink.w) as u32);
                page.put_pixel(x, y, Luma([(230.0 - 200.0 * dark) as u8]));
            }
        }
        (page, BBox::new(right as f32 - 4.0, 10.0, 890.0, 150.0))
    }

    #[test]
    fn words_are_cut_apart_and_look_like_their_own_font() {
        let words = ["خرج", "الرجل", "من", "بيته", "صباحا"];
        let (page, place) = line(&words);
        let cut = samples(&page, &place, &words.join(" "));
        let texts: Vec<&str> = cut.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(texts, ["خرج", "الرجل", "بيته", "صباحا"]);
        assert!(likeness(AMIRI, 0, &cut).unwrap() > 0.95);
        // The words do not fit when they are not those of the line.
        let wrong = samples(&page, &place, "القاهرة في سنة كبيرة مضت");
        assert!(likeness(AMIRI, 0, &wrong).unwrap() < 0.6);
    }

    #[test]
    fn a_font_is_only_named_when_there_are_enough_words() {
        let mut all = fontdb::Database::new();
        all.load_font_data(AMIRI.to_vec());
        let fonts = Fonts::of(all);
        assert_eq!(fonts.names(), ["Amiri"]);
        let words = ["خرج", "الرجل", "بيته", "صباحا"];
        let (page, place) = line(&words);
        let cut = || samples(&page, &place, &words.join(" "));
        assert_eq!(fonts.best(&cut()), None);
        let many: Vec<Sample> = (0..3).flat_map(|_| cut()).collect();
        assert_eq!(fonts.best(&many).as_deref(), Some("Amiri"));
    }
}
