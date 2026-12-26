//! Paper: how bright it is at each place, and making it white.

use image::imageops::{blur, resize, thumbnail, FilterType};
use image::{GrayImage, Luma, RgbImage};

/// The page without its ink, at a small size.
pub fn paper_of(gray: &GrayImage) -> GrayImage {
    const SIDE: u32 = 240;
    let scale = (gray.width().max(gray.height()) as f32 / SIDE as f32).max(1.0);
    let (w, h) = ((gray.width() as f32 / scale).ceil() as u32, (gray.height() as f32 / scale).ceil() as u32);
    // Shrunk a little first, so single bright grains do not count. After that the brightest pixel
    // of each small square is almost always paper.
    let step = (scale / 3.0).max(1.0);
    let smooth =
        thumbnail(gray, (gray.width() as f32 / step).ceil() as u32, (gray.height() as f32 / step).ceil() as u32);
    let scale = scale / step;
    let mut small = GrayImage::new(w, h);
    for (x, y, p) in smooth.enumerate_pixels() {
        let q = small.get_pixel_mut(((x as f32 / scale) as u32).min(w - 1), ((y as f32 / scale) as u32).min(h - 1));
        q[0] = q[0].max(p[0]);
    }
    let typical = bright(&small);
    let closed = window(&window(&small, 4, u8::max), 4, u8::min);
    // Large dark parts are pictures or scan borders, not paper, and must stay dark.
    let floor = (typical as f32 * 0.55) as u8;
    let mut out = blur(&closed, 2.0);
    out.iter_mut().for_each(|p| *p = (*p).max(floor).max(1));
    out
}

/// The brightness of ordinary paper on this page.
fn bright(img: &GrayImage) -> u8 {
    let mut all = img.as_raw().clone();
    all.sort_unstable();
    all[all.len() * 3 / 4]
}

/// The brightest or darkest value around each pixel.
pub fn window(img: &GrayImage, radius: u32, pick: fn(u8, u8) -> u8) -> GrayImage {
    let (w, h) = img.dimensions();
    let across = GrayImage::from_fn(w, h, |x, y| {
        let r = x.saturating_sub(radius)..=(x + radius).min(w - 1);
        Luma([r.map(|i| img.get_pixel(i, y)[0]).reduce(pick).unwrap_or(0)])
    });
    GrayImage::from_fn(w, h, |x, y| {
        let r = y.saturating_sub(radius)..=(y + radius).min(h - 1);
        Luma([r.map(|i| across.get_pixel(x, i)[0]).reduce(pick).unwrap_or(0)])
    })
}

/// Divides each colour by the paper's own, so the paper turns white and ink keeps its colour.
pub fn whiten(page: &mut RgbImage) {
    let (w, h) = page.dimensions();
    for channel in 0..3 {
        let one =
            GrayImage::from_raw(w, h, page.iter().skip(channel).step_by(3).copied().collect()).expect("size matches");
        let paper = resize(&paper_of(&one), w, h, FilterType::Triangle);
        for (p, q) in page.pixels_mut().zip(paper.iter()) {
            // Paper grain a little darker than the paper itself becomes white too.
            p[channel] = (p[channel] as f32 / (*q as f32 * 0.93) * 255.0).min(255.0) as u8;
        }
    }
}

/// Sauvola's method: the limit between ink and paper follows the contrast around each pixel.
pub fn black_white(page: &mut RgbImage) {
    let gray = image::imageops::grayscale(page);
    let (w, h) = (gray.width() as usize, gray.height() as usize);
    let radius = (w.max(h) / 100).max(8);
    let mut sums = vec![(0u64, 0u64); (w + 1) * (h + 1)];
    for y in 0..h {
        let mut row = (0u64, 0u64);
        for x in 0..w {
            let v = gray.as_raw()[y * w + x] as u64;
            row = (row.0 + v, row.1 + v * v);
            let up = sums[y * (w + 1) + x + 1];
            sums[(y + 1) * (w + 1) + x + 1] = (up.0 + row.0, up.1 + row.1);
        }
    }
    for (i, p) in page.pixels_mut().enumerate() {
        let (x, y) = (i % w, i / w);
        let (x0, x1) = (x.saturating_sub(radius), (x + radius + 1).min(w));
        let (y0, y1) = (y.saturating_sub(radius), (y + radius + 1).min(h));
        let at = |x: usize, y: usize| sums[y * (w + 1) + x];
        let (a, b, c, d) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
        let n = ((x1 - x0) * (y1 - y0)) as f64;
        let mean = (d.0 + a.0 - b.0 - c.0) as f64 / n;
        let spread = ((d.1 + a.1 - b.1 - c.1) as f64 / n - mean * mean).max(0.0).sqrt();
        let limit = mean * (1.0 + 0.2 * (spread / 128.0 - 1.0));
        *p = image::Rgb([if gray.as_raw()[i] as f64 > limit { 255 } else { 0 }; 3]);
    }
}

/// The colour most of the page has, used to fill new corners.
pub fn fill_colour(page: &RgbImage) -> image::Rgb<u8> {
    let small = thumbnail(page, 64, 64);
    image::Rgb(std::array::from_fn(|c| {
        let mut v: Vec<u8> = small.pixels().map(|p| p[c]).collect();
        v.sort_unstable();
        v[v.len() * 3 / 4]
    }))
}
