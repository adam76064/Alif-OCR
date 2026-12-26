//! Tells pages that are one big picture, such as covers, from pages of text.

use image::GrayImage;

/// Side of the squares that are looked at, on a page made this long.
const SQUARE: u32 = 16;
const LONG: u32 = 800;
/// How far the brightness of paper may be from that of most of the page.
const NEAR: i32 = 15;
/// Darker than this is the bed of the scanner, unless nearly the whole page is.
const BED: i32 = 40;
/// The page is cut into this many parts down and across, to see whether some hold only text.
const PARTS: (usize, usize) = (6, 3);

/// So many squares beside each other, at least, does a line of text run through. Towers and trees are narrower.
const LINE: usize = 4;

/// What is seen in a small square of the page.
#[derive(Clone, Copy)]
struct Square {
    /// The brightness of its paper, also where there is text on it.
    paper: i32,
    /// Dark strokes on even paper.
    text: bool,
    /// Nothing but even paper, whatever its brightness.
    flat: bool,
}

impl Square {
    fn new(mut inside: Vec<u8>) -> Square {
        inside.sort_unstable();
        let at = |percent: usize| i32::from(inside[inside.len() * percent / 100]);
        let (low, paper, high) = (at(4), at(85), at(97));
        let lit = paper >= BED;
        let text = lit && low * 100 < 72 * paper && high - paper <= 12;
        Square { paper, text, flat: lit && high - low <= 14 }
    }
}

/// Whether a page has neither paper of one brightness nor parts that hold only text. Light that falls unevenly
/// changes the first, but in a small square paper stays even. A page with a photo and some text is not a picture.
pub fn is_picture(page: &GrayImage) -> bool {
    let long = page.width().max(page.height());
    let small = |side: u32| (side * LONG.min(long) / long).max(1);
    let page = image::imageops::thumbnail(page, small(page.width()), small(page.height()));
    let (wide, high) = ((page.width() / SQUARE) as usize, (page.height() / SQUARE) as usize);
    let square = |k: usize| {
        let (x, y) = ((k % wide) as u32 * SQUARE, (k / wide) as u32 * SQUARE);
        Square::new((0..SQUARE * SQUARE).map(|i| page.get_pixel(x + i % SQUARE, y + i / SQUARE).0[0]).collect())
    };
    let mut squares: Vec<Square> = (0..wide * high).map(square).collect();
    let lit: Vec<Square> = squares.iter().filter(|s| s.paper >= BED).copied().collect();
    if lit.len() * 10 < squares.len() * 3 {
        return !squares.is_empty();
    }
    let as_bright = |v: i32| lit.iter().filter(|s| (s.paper - v).abs() <= NEAR).count();
    if (0..=255).map(as_bright).max().unwrap_or(0) * 10 >= lit.len() * 7 {
        return false;
    }
    // A line of text runs through more than one square.
    let beside = |k: usize| k % wide > 0 && squares[k - 1].text || (k + 1) % wide > 0 && squares[k + 1].text;
    let paper = (0..squares.len()).filter(|&k| squares[k].flat || squares[k].text && beside(k)).count();
    if paper * 100 >= lit.len() * 93 {
        return false;
    }
    for row in squares.chunks_mut(wide) {
        for run in row.chunk_by_mut(|a, b| a.text == b.text).filter(|run| run.len() < LINE) {
            run.iter_mut().for_each(|s| (s.text, s.flat) = (false, s.flat || s.text));
        }
    }
    let (rows, cols) = PARTS;
    let of_text = |part: &usize| {
        let (r, c) = (part / cols, part % cols);
        let ys = r * high / rows..(r + 1) * high / rows;
        let inside = ys.flat_map(|y| (c * wide / cols..(c + 1) * wide / cols).map(move |x| y * wide + x));
        let (mut all, mut text, mut paper) = (0, 0, 0);
        for s in inside.map(|k| squares[k]) {
            all += 1;
            text += usize::from(s.text);
            paper += usize::from(s.text || s.flat);
        }
        all > 0 && text * 100 >= all * 16 && paper * 100 >= all * 85
    };
    (0..rows * cols).filter(of_text).count() < 2
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Luma;

    /// Lines of words on white paper.
    fn text(x: u32, y: u32) -> bool {
        y % 30 < 10 && x % 9 < 4 && (60..540).contains(&x)
    }

    fn photo(x: u32, y: u32) -> u8 {
        (40 + y / 5 + (x * 7 + y * 3) % 23) as u8
    }

    #[test]
    fn a_photo_is_a_picture_and_a_yellowed_page_with_dark_edges_is_not() {
        assert!(is_picture(&GrayImage::from_fn(600, 900, |x, y| Luma([photo(x, y)]))));
        let page = GrayImage::from_fn(600, 900, |x, y| {
            Luma([if x < 40 {
                12
            } else if text(x, y) {
                40
            } else {
                (185 + x / 60) as u8
            }])
        });
        assert!(!is_picture(&page));
    }

    #[test]
    fn towers_on_an_even_sky_are_no_text() {
        let night = GrayImage::from_fn(600, 900, |x, y| {
            let tower = [30, 280, 530].iter().any(|t| (*t..t + 40).contains(&x)) && (x / 4 + y / 5) % 3 == 0;
            Luma([if y > 700 {
                photo(x, y)
            } else if tower {
                60
            } else {
                (100 + y / 10) as u8
            }])
        });
        assert!(is_picture(&night));
    }

    #[test]
    fn text_in_uneven_light_or_beside_a_photo_is_no_picture() {
        let ink = |x: u32, y: u32| if text(x, y) { 40 } else { 230 };
        let shaded = GrayImage::from_fn(600, 900, |x, y| Luma([(ink(x, y) * (1200 - x) / 1200) as u8]));
        assert!(!is_picture(&shaded));
        let half = GrayImage::from_fn(600, 900, |x, y| Luma([if y < 500 { photo(x, y) } else { ink(x, y) as u8 }]));
        assert!(!is_picture(&half));
    }
}
