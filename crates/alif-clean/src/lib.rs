//! Cleans page pictures, for reading or simply to get a better looking scan.
//!
//! Every step looks at the page first and leaves it alone when there is nothing to fix.

mod borders;
mod cover;
mod ink;
mod paper;
mod shape;
mod specks;

pub use cover::is_picture;
use image::RgbImage;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Steps {
    /// Cut a picture of two facing pages in two.
    pub split: bool,
    /// Turn tilted pages straight.
    pub straighten: bool,
    /// Remove dark scan edges and cut wide empty margins.
    pub trim: bool,
    /// Make yellowed or shaded paper evenly white. Coloured ink keeps its colour.
    pub whiten: bool,
    /// Remove lone specks far from any text, so dots and tashkeel are safe.
    pub specks: bool,
    /// Pure black on pure white. The smallest files, but pictures suffer.
    pub black_white: bool,
}

impl Default for Steps {
    fn default() -> Self {
        Self { split: true, straighten: true, trim: true, whiten: true, specks: true, black_white: false }
    }
}

impl Steps {
    /// Before reading, only the page's shape is corrected. The reading models balance the paper
    /// themselves, and on our sample pages whitening first made them misread more letters.
    pub fn for_reading() -> Self {
        Self { whiten: false, specks: false, ..Self::default() }
    }
}

/// Cleans one picture. Two facing pages come back as two pages, the right one first. A page that is one big
/// picture, such as a cover, stays as it is.
pub fn clean(image: RgbImage, steps: &Steps) -> Vec<RgbImage> {
    if image.width() < 64 || image.height() < 64 {
        return vec![image];
    }
    if is_picture(&image::imageops::grayscale(&image)) {
        return vec![image];
    }
    let halves = if steps.split { shape::split(image) } else { vec![image] };
    halves.into_iter().map(|page| clean_page(page, steps)).collect()
}

fn clean_page(mut page: RgbImage, steps: &Steps) -> RgbImage {
    if steps.trim {
        borders::remove(&mut page);
    }
    if steps.straighten {
        page = shape::straighten(page);
    }
    if steps.trim {
        page = shape::crop(page);
    }
    if steps.whiten || steps.black_white {
        paper::whiten(&mut page);
    }
    if steps.specks {
        specks::remove(&mut page);
    }
    if steps.black_white {
        paper::black_white(&mut page);
    }
    page
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ink::Ink;
    use image::Rgb;

    const PAPER: Rgb<u8> = Rgb([232, 222, 190]);
    const INK: Rgb<u8> = Rgb([30, 25, 20]);

    fn block(page: &mut RgbImage, x: u32, y: u32, w: u32, h: u32, colour: Rgb<u8>) {
        (y..y + h).for_each(|y| (x..x + w).for_each(|x| page.put_pixel(x, y, colour)));
    }

    /// Lines of word-like blocks, each with a dot above it.
    fn text(page: &mut RgbImage, x0: u32, x1: u32) {
        for y in (120..page.height() - 120).step_by(40) {
            for x in (x0..x1 - 30).step_by(45) {
                block(page, x, y, 32, 14, INK);
                block(page, x + 14, y - 7, 3, 3, INK);
            }
        }
    }

    fn dark(page: &RgbImage) -> usize {
        page.pixels().filter(|p| p[0] < 110).count()
    }

    #[test]
    fn facing_pages_are_cut_in_two_with_the_right_one_first() {
        let mut page = RgbImage::from_pixel(1300, 900, PAPER);
        text(&mut page, 60, 600);
        text(&mut page, 700, 1240);
        block(&mut page, 760, 30, 60, 14, Rgb([200, 0, 0]));
        let halves = clean(page, &Steps { trim: false, ..Steps::for_reading() });
        assert_eq!(halves.len(), 2);
        assert!(halves[0].pixels().any(|p| p[0] > 150 && p[1] < 50));
        assert!(!halves[1].pixels().any(|p| p[0] > 150 && p[1] < 50));
    }

    #[test]
    fn a_cut_out_line_or_paragraph_is_never_split() {
        for (width, height, lines) in [(1200, 160, 1), (900, 420, 3)] {
            let mut page = RgbImage::from_pixel(width, height, PAPER);
            for line in 0..lines {
                for x in [60, 180, 300, width / 2 + 60, width / 2 + 180, width / 2 + 300] {
                    block(&mut page, x, 50 + line * 110, 90, 50, INK);
                }
            }
            assert_eq!(clean(page, &Steps::for_reading()).len(), 1);
        }
    }

    #[test]
    fn two_columns_on_an_upright_page_stay_together() {
        let mut page = RgbImage::from_pixel(1000, 1400, PAPER);
        text(&mut page, 60, 470);
        text(&mut page, 540, 940);
        assert_eq!(clean(page, &Steps::default()).len(), 1);
    }

    #[test]
    fn a_tilted_page_comes_out_level() {
        let mut page = RgbImage::from_pixel(1000, 1400, PAPER);
        text(&mut page, 100, 900);
        assert_eq!(shape::tilt(&Ink::small(&page)), None);
        let tilted = shape::rotate(&page, -2.0);
        let found = shape::tilt(&Ink::small(&tilted)).unwrap();
        assert!((found - 2.0).abs() < 0.15, "{found}");
        assert_eq!(shape::tilt(&Ink::small(&shape::straighten(tilted))), None);
    }

    #[test]
    fn dark_edges_go_and_text_stays() {
        let mut page = RgbImage::from_pixel(1000, 1400, PAPER);
        text(&mut page, 150, 850);
        let before = dark(&page);
        block(&mut page, 0, 0, 40, 1400, Rgb([10, 10, 10]));
        block(&mut page, 0, 1370, 1000, 30, Rgb([10, 10, 10]));
        let after = &clean(page, &Steps::for_reading())[0];
        assert!(dark(after).abs_diff(before) * 100 < before, "{before} became {}", dark(after));
        assert!(after.width() < 900);
    }

    #[test]
    fn specks_go_but_dots_and_dotted_lines_stay() {
        let mut page = RgbImage::from_pixel(1000, 1400, Rgb([255; 3]));
        text(&mut page, 100, 600);
        (640..940).step_by(12).for_each(|x| block(&mut page, x, 700, 3, 3, INK));
        let before = dark(&page);
        block(&mut page, 800, 300, 3, 3, INK);
        block(&mut page, 750, 1000, 4, 3, INK);
        let steps = Steps { trim: false, straighten: false, ..Steps::default() };
        assert_eq!(dark(&clean(page, &steps)[0]), before);
    }

    #[test]
    fn yellow_paper_turns_white_and_ink_stays_dark() {
        let mut page = RgbImage::from_pixel(1000, 1400, PAPER);
        text(&mut page, 100, 900);
        let page = &clean(page, &Steps { trim: false, ..Steps::default() })[0];
        assert_eq!(page.get_pixel(20, 20), &Rgb([255; 3]));
        assert!(page.get_pixel(110, 126)[0] < 60);
    }

    #[test]
    fn empty_and_tiny_pages_pass_through() {
        for (w, h) in [(1, 1), (70, 70), (1300, 900)] {
            for value in [0, 255] {
                let steps = Steps { black_white: true, ..Steps::default() };
                let out = clean(RgbImage::from_pixel(w, h, Rgb([value; 3])), &steps);
                assert_eq!(out.len(), 1);
            }
        }
    }
}
