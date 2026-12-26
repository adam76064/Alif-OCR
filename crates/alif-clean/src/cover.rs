//! Tells pages that are one big picture, such as covers, from pages of text.

use image::GrayImage;

/// Side of the squares that are looked at, on a page made this long.
const SQUARE: u32 = 16;
const LONG: u32 = 800;
/// How far the brightness of paper may be from that of most of the page.
const NEAR: i32 = 15;
/// Darker than this is the bed of the scanner, unless nearly the whole page is.
const BED: u8 = 40;

/// Whether a page has no paper of one brightness, as text pages do. On 65 pages of books, scans and manuscripts
/// at least 96 in 100 parts were as bright as the paper, on a cover with a photo 56.
pub fn is_picture(page: &GrayImage) -> bool {
    let long = page.width().max(page.height());
    let small = |side: u32| (side * LONG.min(long) / long).max(1);
    let page = image::imageops::thumbnail(page, small(page.width()), small(page.height()));
    let mut squares = Vec::new();
    for y in (0..(page.height() / SQUARE) * SQUARE).step_by(SQUARE as usize) {
        for x in (0..(page.width() / SQUARE) * SQUARE).step_by(SQUARE as usize) {
            // The bright part of a square is its paper, also where there is text on it.
            let mut inside: Vec<u8> =
                (0..SQUARE * SQUARE).map(|k| page.get_pixel(x + k % SQUARE, y + k / SQUARE).0[0]).collect();
            let bright = inside.len() * 85 / 100;
            squares.push(*inside.select_nth_unstable(bright).1);
        }
    }
    let all = squares.len();
    squares.retain(|&s| s >= BED);
    if squares.len() * 10 < all * 3 {
        return all > 0;
    }
    let as_bright = |v: i32| squares.iter().filter(|&&s| (i32::from(s) - v).abs() <= NEAR).count();
    let most = (0..=255).map(as_bright).max().unwrap_or(0);
    most * 10 < squares.len() * 7
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Luma;

    #[test]
    fn a_photo_is_a_picture_and_a_yellowed_page_with_dark_edges_is_not() {
        let photo = GrayImage::from_fn(600, 900, |x, y| Luma([(40 + y / 5 + (x * 7 + y * 3) % 23) as u8]));
        assert!(is_picture(&photo));
        let page = GrayImage::from_fn(600, 900, |x, y| {
            let ink = y % 30 < 10 && x % 9 < 4 && (60..540).contains(&x);
            Luma([if x < 40 {
                12
            } else if ink {
                40
            } else {
                (185 + x / 60) as u8
            }])
        });
        assert!(!is_picture(&page));
    }
}
