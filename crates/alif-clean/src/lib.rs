//! Cleans page pictures, for reading or simply to get a better looking scan.
//!
//! Every step looks at the page first and leaves it alone when there is nothing to fix.

mod borders;
mod cover;
mod ink;
mod paper;
mod shape;
mod specks;

use alif_core::Shape;
use anyhow::Result;
pub use cover::is_picture;
use image::imageops::{crop_imm, grayscale, rotate180, rotate270, rotate90};
use image::RgbImage;
pub use ink::{Blob, Ink};
pub use shape::{is_sideways, warp};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Steps {
    /// Cut a picture of two facing pages in two.
    pub split: bool,
    /// Make curved pages flat, as in photos of thick books. What stands far out on the margin can be lost.
    pub flatten: bool,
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
        Self {
            split: true,
            flatten: false,
            straighten: true,
            trim: true,
            whiten: true,
            specks: true,
            black_white: false,
        }
    }
}

impl Steps {
    /// Before reading, only the page's shape is corrected. The reading models balance the paper
    /// themselves, and on our sample pages whitening first made them misread more letters.
    pub fn for_reading() -> Self {
        Self { whiten: false, specks: false, ..Self::default() }
    }

    /// The shape these steps give a page. What depends on the page is found out when it is drawn.
    pub fn shape(&self) -> Shape {
        let plain = Shape::default();
        Shape {
            flat: self.flatten,
            tilt: plain.tilt.filter(|_| !self.straighten),
            crop: plain.crop.filter(|_| !self.trim),
            edges: self.trim,
            whiten: self.whiten || self.black_white,
            specks: self.specks,
            black_white: self.black_white,
            ..plain
        }
    }
}

/// Makes a curved page flat. That takes a model, which this crate knows nothing of.
pub type Flatten<'a> = &'a dyn Fn(&RgbImage) -> Result<RgbImage>;

/// Smaller pictures are no pages.
const SMALLEST: u32 = 64;

/// Cleans one picture and tells how. Two facing pages come back as two pages, the right one first. A page that is
/// one big picture, such as a cover, stays as it is.
pub fn clean(scan: &RgbImage, steps: &Steps, flatten: Flatten) -> Result<Vec<(RgbImage, Shape)>> {
    if scan.width() < SMALLEST || scan.height() < SMALLEST || is_picture(&grayscale(scan)) {
        return Ok(vec![(scan.clone(), Shape::default())]);
    }
    let shape = steps.shape();
    let fold = if steps.split { fold(scan, 0) } else { None };
    let parts = match fold {
        // Between the lines of a page that lies on its side is no fold.
        Some(at) if !is_sideways(scan) => vec![(at, 1.0), (0.0, at)],
        _ => vec![shape.part],
    };
    parts.into_iter().map(|part| draw(scan, &Shape { part, ..shape }, flatten)).collect()
}

/// Where a scan of two facing pages has to be cut, as a share of its width once it is turned.
pub fn fold(scan: &RgbImage, turn: u8) -> Option<f32> {
    match turn % 4 {
        0 => shape::fold(scan),
        _ => shape::fold(&turned(scan.clone(), turn)),
    }
}

fn turned(image: RgbImage, quarters: u8) -> RgbImage {
    match quarters % 4 {
        1 => rotate90(&image),
        2 => rotate180(&image),
        3 => rotate270(&image),
        _ => image,
    }
}

/// Cuts out a part given as shares of the width and the height. At least one pixel is left.
fn part_of(image: &RgbImage, [x0, y0, x1, y1]: [f32; 4]) -> RgbImage {
    let (w, h) = image.dimensions();
    let place = |share: f32, whole: u32| ((share.clamp(0.0, 1.0) * whole as f32).round() as u32).min(whole);
    let (left, top) = (place(x0, w).min(w - 1), place(y0, h).min(h - 1));
    let (right, bottom) = (place(x1, w).max(left + 1), place(y1, h).max(top + 1));
    crop_imm(image, left, top, right - left, bottom - top).to_image()
}

/// Makes the picture of a page from its scan. The shape that comes back has nothing left to find out.
pub fn draw(scan: &RgbImage, shape: &Shape, flatten: Flatten) -> Result<(RgbImage, Shape)> {
    let part = [shape.part.0, 0.0, shape.part.1, 1.0];
    let part = match shape.turn % 4 {
        0 => part_of(scan, part),
        turn => part_of(&turned(scan.clone(), turn), part),
    };
    let mut page = turned(part, shape.part_turn);
    if shape.flat {
        page = flatten(&page)?;
    }
    let mut shape = *shape;
    // On a picture there are no lines to straighten it by and no margins to cut.
    let open = shape.tilt.is_none() || shape.crop.is_none();
    if open && (page.width().min(page.height()) < SMALLEST || is_picture(&grayscale(&page))) {
        let plain = Shape::default();
        shape = Shape { tilt: shape.tilt.or(plain.tilt), crop: shape.crop.or(plain.crop), edges: false, ..shape };
    }
    if shape.edges {
        borders::remove(&mut page);
    }
    let tilt = shape.tilt.unwrap_or_else(|| shape::find_tilt(&page));
    if tilt != 0.0 {
        page = shape::rotate(&page, tilt);
    }
    let crop = shape.crop.unwrap_or_else(|| shape::margins(&page));
    if crop != [0.0, 0.0, 1.0, 1.0] {
        page = part_of(&page, crop);
    }
    if shape.whiten || shape.black_white {
        paper::whiten(&mut page);
    }
    if shape.specks {
        specks::remove(&mut page);
    }
    if shape.black_white {
        paper::black_white(&mut page);
    }
    Ok((page, Shape { tilt: Some(tilt), crop: Some(crop), ..shape }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ink::Ink;
    use image::Rgb;

    const PAPER: Rgb<u8> = Rgb([232, 222, 190]);

    fn flat(page: &RgbImage) -> Result<RgbImage> {
        Ok(page.clone())
    }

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

    fn pages(scan: RgbImage, steps: &Steps) -> Vec<RgbImage> {
        clean(&scan, steps, &flat).unwrap().into_iter().map(|p| p.0).collect()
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
        let halves = pages(page, &Steps { trim: false, ..Steps::for_reading() });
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
            assert_eq!(pages(page, &Steps::for_reading()).len(), 1);
        }
    }

    #[test]
    fn two_columns_on_an_upright_page_stay_together() {
        let mut page = RgbImage::from_pixel(1000, 1400, PAPER);
        text(&mut page, 60, 470);
        text(&mut page, 540, 940);
        assert_eq!(pages(page, &Steps::default()).len(), 1);
    }

    #[test]
    fn a_tilted_page_comes_out_level() {
        let mut page = RgbImage::from_pixel(1000, 1400, PAPER);
        text(&mut page, 100, 900);
        assert_eq!(shape::tilt(&Ink::small(&page)), None);
        let tilted = shape::rotate(&page, -2.0);
        let found = shape::tilt(&Ink::small(&tilted)).unwrap();
        assert!((found - 2.0).abs() < 0.15, "{found}");
        assert_eq!(
            shape::tilt(&Ink::small(&draw(&tilted, &Shape { tilt: None, ..Shape::default() }, &flat).unwrap().0)),
            None
        );
    }

    #[test]
    fn dark_edges_go_and_text_stays() {
        let mut page = RgbImage::from_pixel(1000, 1400, PAPER);
        text(&mut page, 150, 850);
        let before = dark(&page);
        block(&mut page, 0, 0, 40, 1400, Rgb([10, 10, 10]));
        block(&mut page, 0, 1370, 1000, 30, Rgb([10, 10, 10]));
        let after = &pages(page, &Steps::for_reading())[0];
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
        assert_eq!(dark(&pages(page, &steps)[0]), before);
    }

    #[test]
    fn yellow_paper_turns_white_and_ink_stays_dark() {
        let mut page = RgbImage::from_pixel(1000, 1400, PAPER);
        text(&mut page, 100, 900);
        let page = &pages(page, &Steps { trim: false, ..Steps::default() })[0];
        assert_eq!(page.get_pixel(20, 20), &Rgb([255; 3]));
        assert!(page.get_pixel(110, 126)[0] < 60);
    }

    #[test]
    fn empty_and_tiny_pages_pass_through() {
        for (w, h) in [(1, 1), (70, 70), (1300, 900)] {
            for value in [0, 255] {
                let steps = Steps { black_white: true, ..Steps::default() };
                let out = pages(RgbImage::from_pixel(w, h, Rgb([value; 3])), &steps);
                assert_eq!(out.len(), 1);
            }
        }
    }

    #[test]
    fn a_shape_that_was_found_draws_the_same_page_again() {
        let mut page = RgbImage::from_pixel(1300, 900, PAPER);
        text(&mut page, 60, 600);
        text(&mut page, 700, 1240);
        let scan = shape::rotate(&page, -1.0);
        for (drawn, shape) in clean(&scan, &Steps::for_reading(), &flat).unwrap() {
            assert!(shape.tilt.is_some_and(|t| t != 0.0) && shape.crop.is_some() && !shape.is_whole());
            assert_eq!(draw(&scan, &shape, &flat).unwrap(), (drawn, shape));
        }
    }

    #[test]
    fn turning_and_cutting_by_hand() {
        let mut scan = RgbImage::from_pixel(100, 60, PAPER);
        block(&mut scan, 90, 50, 10, 10, INK);
        let shape = |turn, part, part_turn, crop| {
            draw(&scan, &Shape { turn, part, part_turn, crop: Some(crop), ..Shape::default() }, &flat).unwrap().0
        };
        let whole = [0.0, 0.0, 1.0, 1.0];
        assert_eq!(shape(1, (0.0, 1.0), 0, whole).dimensions(), (60, 100));
        let half = shape(0, (0.5, 1.0), 2, whole);
        assert_eq!((half.dimensions(), half.get_pixel(0, 0)), ((50, 60), &INK));
        assert_eq!(shape(0, (0.0, 1.0), 0, [0.9, 0.5, 1.0, 1.0]).dimensions(), (10, 30));
        assert_eq!(shape(0, (0.0, 1.0), 0, [1.0, 1.0, 1.0, 1.0]).dimensions(), (1, 1));
    }

    #[test]
    fn a_page_on_its_side_is_noticed() {
        let mut page = RgbImage::from_pixel(1000, 1400, PAPER);
        text(&mut page, 100, 900);
        assert!(!is_sideways(&page) && is_sideways(&rotate90(&page)) && is_sideways(&rotate270(&page)));
        assert!(!is_sideways(&RgbImage::from_pixel(300, 300, PAPER)));
    }
}
