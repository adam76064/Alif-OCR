//! Many Arabic PDFs name a font without carrying it. Such text is drawn as nothing, or as wrong letters,
//! on a computer that lacks the font. The letters themselves are known, so they are drawn here with Amiri.

use ab_glyph_rasterizer::{point, Point, Rasterizer};
use image::RgbImage;
use pdfium_render::prelude::*;
use rustybuzz::{ttf_parser, Face, UnicodeBuffer};

static AMIRI: &[u8] = include_bytes!("../fonts/Amiri-Regular.ttf");

/// Gives PDFium a font for the missing ones, the same on every computer. The letters it picks from it are
/// wrong, and [`Missing`] draws them over, but without any font PDFium does not even report some of them.
pub struct StandIn;

impl PdfiumCustomFontProvider for StandIn {
    fn provide(&mut self, request: PdfiumCustomFontProviderRequest) -> Option<PdfiumCustomFontProviderResponse> {
        // PDFium carries its own copies of these.
        const CARRIED: [&str; 5] = ["Times", "Helvetica", "Courier", "Symbol", "ZapfDingbats"];
        if CARRIED.iter().any(|name| request.font_face.starts_with(name)) {
            return None;
        }
        Some(PdfiumCustomFontProviderResponse {
            id: 1,
            font_face: "Amiri".into(),
            character_set: request.character_set,
            data: AMIRI.to_vec(),
        })
    }
}

/// A word to draw: from `start` to `end` along the line it stands on, both in pixels.
#[derive(Debug, Clone, PartialEq)]
struct Word {
    text: String,
    start: (f32, f32),
    end: (f32, f32),
    /// The font's size, in pixels.
    size: f32,
}

/// Hides the text of a page whose Arabic font is missing, and returns what must be drawn in its place.
pub struct Missing(Vec<Word>);

fn is_arabic(c: char) -> bool {
    matches!(c, '\u{600}'..='\u{6ff}' | '\u{750}'..='\u{77f}' | '\u{8a0}'..='\u{8ff}' | '\u{fb50}'..='\u{fdff}' | '\u{fe70}'..='\u{fefc}')
}

impl Missing {
    /// `scale` is pixels to a point, only used for the size of the letters.
    pub fn hide(page: &PdfPage, config: &PdfRenderConfig, scale: f32) -> Result<Self, PdfiumError> {
        let text = page.text()?;
        let chars = text.chars();
        // Text that is already invisible lies behind a scan, whose picture has the letters.
        let shown: Vec<bool> = chars.iter().map(|c| c.text_object().is_ok_and(|o| o.is_visible())).collect();
        let mut found = false;
        for (c, _) in chars.iter().zip(&shown).filter(|(_, shown)| **shown) {
            let object = c.text_object()?;
            if c.unicode_char().is_some_and(is_arabic) && object.is_visible() && !object.font().is_embedded()? {
                found = true;
                hide(object)?;
            }
        }
        if !found {
            return Ok(Self(Vec::new()));
        }
        let mut words: Vec<Word> = Vec::new();
        // The last letter's left side and line, while its word can still go on.
        let mut open: Option<(f32, f32)> = None;
        for (c, shown) in chars.iter().zip(shown) {
            let hidden = shown && c.text_object().is_ok_and(|o| !o.is_visible());
            let letter = c.unicode_char().filter(|c| hidden && !c.is_whitespace() && !c.is_control());
            let (Some(letter), Ok(area), Ok((_, line))) = (letter, c.loose_bounds(), c.origin()) else {
                open = None;
                continue;
            };
            if c.angle_radians().is_ok_and(|a| a.abs() > 0.01) {
                open = None;
                continue;
            }
            let pixel = |x: PdfPoints| page.points_to_pixels(x, line, config).map(|(x, y)| (x as f32, y as f32));
            let (left, right) = (pixel(area.left())?, pixel(area.right())?);
            let size = c.scaled_font_size().value;
            let near = open.is_some_and(|(x, y)| {
                (y - line.value).abs() < size * 0.1
                    && area.right().value > x - size * 0.15
                    && area.left().value <= x + 0.1
            });
            match words.last_mut() {
                Some(word) if near && is_arabic(letter) => {
                    word.text.push(letter);
                    word.start = left;
                }
                _ => words.push(Word { text: letter.into(), start: left, end: right, size: size * scale }),
            }
            open = is_arabic(letter).then_some((area.left().value, line.value));
        }
        Ok(Self(words))
    }

    /// Draws the words, unless the page already shows them, as a scan does with its text hidden beneath it.
    pub fn draw(&self, image: &mut RgbImage) {
        let covered = self.0.iter().filter(|w| has_ink(image, w)).count();
        if covered * 2 > self.0.len() || self.0.is_empty() {
            return;
        }
        let Some(face) = Face::from_slice(AMIRI, 0) else { return };
        self.0.iter().for_each(|word| draw_word(image, &face, word));
    }
}

fn hide(mut object: PdfPageTextObject) -> Result<(), PdfiumError> {
    object.set_render_mode(PdfPageTextRenderMode::Invisible)
}

/// Whether something dark stands in the middle of where the word goes.
fn has_ink(image: &RgbImage, word: &Word) -> bool {
    let along = (word.end.0 - word.start.0, word.end.1 - word.start.1);
    let length = along.0.hypot(along.1).max(1.0);
    let up = (along.1 / length, -along.0 / length);
    let steps = length.ceil() as usize;
    (0..=steps).any(|i| {
        let t = i as f32 / steps as f32;
        let p = |high: f32| (word.start.0 + along.0 * t + up.0 * high, word.start.1 + along.1 * t + up.1 * high);
        [0.05, 0.15, 0.25].iter().any(|h| {
            let (x, y) = p(h * word.size);
            x >= 0.0 && y >= 0.0 && image.get_pixel_checked(x as u32, y as u32).is_some_and(|p| p.0[1] < 128)
        })
    })
}

fn draw_word(image: &mut RgbImage, face: &Face, word: &Word) {
    let mut buffer = UnicodeBuffer::new();
    buffer.push_str(&word.text);
    buffer.guess_segment_properties();
    let shaped = rustybuzz::shape(face, &[], buffer);
    let width: i32 = shaped.glyph_positions().iter().map(|p| p.x_advance).sum();
    if width <= 0 {
        return;
    }
    let along = (word.end.0 - word.start.0, word.end.1 - word.start.1);
    let length = along.0.hypot(along.1);
    // One font unit along the line fits the word to its place; upwards it keeps the font's size.
    let right = (along.0 / width as f32, along.1 / width as f32);
    let high = word.size / face.units_per_em() as f32;
    let up = (along.1 / length.max(1.0) * high, -along.0 / length.max(1.0) * high);
    // The part of the page the word can reach, so that each word needs only a small drawing.
    let reach = word.size * 2.0;
    let x0 = (word.start.0.min(word.end.0) - reach).floor();
    let y0 = (word.start.1.min(word.end.1) - reach).floor();
    let (w, h) = ((along.0.abs() + reach * 2.0).ceil() as usize + 1, (along.1.abs() + reach * 2.0).ceil() as usize + 1);
    let mut pen = Pen::new(w, h);
    let mut x = 0;
    for (glyph, position) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
        let (gx, gy) = ((x + position.x_offset) as f32, position.y_offset as f32);
        let from = (word.start.0 - x0 + gx * right.0 + gy * up.0, word.start.1 - y0 + gx * right.1 + gy * up.1);
        pen.place = [right.0, up.0, from.0, right.1, up.1, from.1];
        face.outline_glyph(ttf_parser::GlyphId(glyph.glyph_id as u16), &mut pen);
        x += position.x_advance;
    }
    pen.ink.for_each_pixel_2d(|px, py, ink| {
        let (px, py) = (x0 + px as f32, y0 + py as f32);
        if ink > 0.0 && px >= 0.0 && py >= 0.0 {
            if let Some(pixel) = image.get_pixel_mut_checked(px as u32, py as u32) {
                pixel.0 = pixel.0.map(|v| (v as f32 * (1.0 - ink.min(1.0))) as u8);
            }
        }
    });
}

pub(crate) struct Pen {
    pub ink: Rasterizer,
    at: Point,
    begun: Point,
    /// Turns the font's units into pixels.
    pub place: [f32; 6],
}

impl Pen {
    /// Draws on a sheet of this size.
    pub fn new(w: usize, h: usize) -> Self {
        Pen { ink: Rasterizer::new(w, h), at: point(0.0, 0.0), begun: point(0.0, 0.0), place: [0.0; 6] }
    }

    fn pixel(&self, x: f32, y: f32) -> Point {
        let [a, b, c, d, e, f] = self.place;
        point(a * x + b * y + c, d * x + e * y + f)
    }
}

impl ttf_parser::OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.at = self.pixel(x, y);
        self.begun = self.at;
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let to = self.pixel(x, y);
        self.ink.draw_line(self.at, to);
        self.at = to;
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let to = self.pixel(x, y);
        self.ink.draw_quad(self.at, self.pixel(x1, y1), to);
        self.at = to;
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let to = self.pixel(x, y);
        self.ink.draw_cubic(self.at, self.pixel(x1, y1), self.pixel(x2, y2), to);
        self.at = to;
    }
    fn close(&mut self) {
        self.ink.draw_line(self.at, self.begun);
        self.at = self.begun;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    fn word() -> Word {
        Word { text: "كتاب".into(), start: (40.0, 60.0), end: (140.0, 60.0), size: 40.0 }
    }

    #[test]
    fn a_word_fills_its_place() {
        let mut image = RgbImage::from_pixel(200, 100, Rgb([255; 3]));
        Missing(vec![word()]).draw(&mut image);
        let dark: Vec<u32> = image.enumerate_pixels().filter(|p| p.2 .0[0] < 128).map(|p| p.0).collect();
        let (left, right) = (*dark.iter().min().unwrap(), *dark.iter().max().unwrap());
        assert!((36..=50).contains(&left) && (130..=144).contains(&right), "{left} to {right}");
    }

    #[test]
    fn a_page_that_shows_its_words_is_left_alone() {
        let mut image = RgbImage::from_pixel(200, 100, Rgb([255; 3]));
        (60..70).for_each(|x| (40..60).for_each(|y| image.put_pixel(x, y, Rgb([0; 3]))));
        let before = image.clone();
        Missing(vec![word()]).draw(&mut image);
        assert_eq!(image, before);
    }
}
