//! Splitting, straightening and cropping.

use crate::ink::Ink;
use crate::paper::fill_colour;
use image::imageops::crop_imm;
use image::RgbImage;

/// Cuts two facing pages apart along the empty strip in the middle.
pub fn split(page: RgbImage) -> Vec<RgbImage> {
    // Two facing pages are wider than tall, but not as wide as a cut-out line or heading.
    let shape = page.width() as f32 / page.height() as f32;
    if !(1.1..2.2).contains(&shape) {
        return vec![page];
    }
    let ink = Ink::small(&page).without_edges();
    // A cut-out paragraph has far fewer lines than a page.
    if Ink::letter_height(&ink.blobs()).is_none_or(|letter| (ink.height as f32) < 12.0 * letter) {
        return vec![page];
    }
    match gutter(&ink) {
        Some(x) => {
            let x = (x as f32 * ink.scale) as u32;
            let right = crop_imm(&page, x, 0, page.width() - x, page.height()).to_image();
            let left = crop_imm(&page, 0, 0, x, page.height()).to_image();
            vec![right, left]
        }
        None => vec![page],
    }
}

fn gutter(ink: &Ink) -> Option<usize> {
    let mut columns = vec![0usize; ink.width];
    for row in ink.dark.chunks_exact(ink.width) {
        for (c, d) in columns.iter_mut().zip(row) {
            *c += *d as usize;
        }
    }
    let (from, to) = (ink.width * 35 / 100, ink.width * 65 / 100);
    let left: usize = columns[..from].iter().sum();
    let right: usize = columns[to..].iter().sum();
    if left.min(right) * 6 < left.max(right) || left.min(right) == 0 {
        return None;
    }
    let usual = (left + right) as f32 / (ink.width - (to - from)) as f32;
    let empty = |x: usize| (columns[x] as f32) < 0.12 * usual;
    let mut best: Option<(usize, usize)> = None;
    let mut start = None;
    for x in from..=to {
        if x < to && empty(x) {
            start.get_or_insert(x);
        } else if let Some(s) = start.take() {
            if best.is_none_or(|(a, b)| x - s > b - a) {
                best = Some((s, x));
            }
        }
    }
    // The shadow of the fold proves there are two pages, so then a narrow strip is enough.
    let fold = ink
        .blobs()
        .iter()
        .any(|b| b.height() * 2 > ink.height && b.x1 > from && b.x0 < to && b.width() * 8 < ink.width);
    let enough = ink.width as f32 * if fold { 0.004 } else { 0.01 };
    best.filter(|(a, b)| (b - a) as f32 >= enough).map(|(a, b)| (a + b) / 2)
}

/// Turns the page so its lines run level. Small or doubtful tilts are left alone.
pub fn straighten(page: RgbImage) -> RgbImage {
    let ink = Ink::small(&page).without_edges();
    match tilt(&ink) {
        Some(degrees) => rotate(&page, degrees),
        None => page,
    }
}

/// The tilt in degrees, positive when lines go down towards the right.
pub(crate) fn tilt(ink: &Ink) -> Option<f32> {
    let points: Vec<(f32, f32)> = (0..ink.dark.len())
        .filter(|&i| ink.dark[i])
        .map(|i| ((i % ink.width) as f32 - ink.width as f32 / 2.0, (i / ink.width) as f32))
        .collect();
    if points.len() < 400 {
        return None;
    }
    // Level lines give the sharpest change between rows full of ink and empty rows.
    let sharpness = |degrees: f32| -> f64 {
        let slope = degrees.to_radians().tan();
        let shift = ink.width as f32 / 2.0 * slope.abs() + 1.0;
        let mut rows = vec![0f32; ink.height + 2 * shift as usize + 3];
        for &(x, y) in &points {
            let at = y - x * slope + shift;
            let part = at.fract();
            rows[at as usize] += 1.0 - part;
            rows[at as usize + 1] += part;
        }
        rows.windows(2).map(|r| ((r[1] - r[0]) as f64).powi(2)).sum()
    };
    let best = |from: f32, step: f32, count: i32| {
        (0..count).map(|k| from + k as f32 * step).max_by(|a, b| sharpness(*a).total_cmp(&sharpness(*b))).unwrap_or(0.0)
    };
    let rough = best(-10.0, 0.25, 81);
    let fine = best(rough - 0.25, 0.05, 11);
    let gain = sharpness(fine) / sharpness(0.0).max(1.0);
    (fine.abs() >= 0.15 && fine.abs() < 9.9 && gain > 1.08).then_some(fine)
}

pub(crate) fn rotate(page: &RgbImage, degrees: f32) -> RgbImage {
    let (w, h) = (page.width() as f32, page.height() as f32);
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (cx, cy) = (w / 2.0, h / 2.0);
    let fill = fill_colour(page);
    // Grown so that no corner is cut off.
    let (nw, nh) = (w * cos.abs() + h * sin.abs(), w * sin.abs() + h * cos.abs());
    RgbImage::from_fn(nw.round() as u32, nh.round() as u32, |x, y| {
        let (dx, dy) = (x as f32 + 0.5 - nw / 2.0, y as f32 + 0.5 - nh / 2.0);
        let (sx, sy) = (dx * cos - dy * sin + cx - 0.5, dx * sin + dy * cos + cy - 0.5);
        if sx < 0.0 || sy < 0.0 || sx > w - 1.0 || sy > h - 1.0 {
            return fill;
        }
        // Four by four pixels around the point (Catmull-Rom), which keeps thin strokes and dots sharp.
        let (wx, wy) = (weights(sx.fract()), weights(sy.fract()));
        let at = |v: f32, k: usize, max: u32| (v as i64 + k as i64 - 1).clamp(0, max as i64 - 1) as u32;
        let mut sum = [0f32; 3];
        for (j, wy) in wy.iter().enumerate() {
            for (i, wx) in wx.iter().enumerate() {
                let p = page.get_pixel(at(sx, i, page.width()), at(sy, j, page.height()));
                (0..3).for_each(|k| sum[k] += wx * wy * p[k] as f32);
            }
        }
        image::Rgb(sum.map(|v| v.round().clamp(0.0, 255.0) as u8))
    })
}

fn weights(t: f32) -> [f32; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [0.5 * (-t + 2.0 * t2 - t3), 0.5 * (2.0 - 5.0 * t2 + 3.0 * t3), 0.5 * (t + 4.0 * t2 - 3.0 * t3), 0.5 * (t3 - t2)]
}

/// Cuts margins that are wider than needed.
pub fn crop(page: RgbImage) -> RgbImage {
    let ink = Ink::small(&page).without_edges();
    let blobs = ink.blobs();
    let Some(letter) = Ink::letter_height(&blobs) else { return page };
    let solid = blobs.iter().filter(|b| b.width().max(b.height()) as f32 > 0.4 * letter);
    let Some((x0, y0, x1, y1)) = solid.fold(None, |all: Option<(usize, usize, usize, usize)>, b| {
        let (x0, y0, x1, y1) = all.unwrap_or((b.x0, b.y0, b.x1, b.y1));
        Some((x0.min(b.x0), y0.min(b.y0), x1.max(b.x1), y1.max(b.y1)))
    }) else {
        return page;
    };
    let margin = 0.05 * ink.width as f32;
    let low = |v: usize| ((v as f32 - margin).max(0.0) * ink.scale) as u32;
    let high = |v: usize, max: u32| (((v as f32 + 1.0 + margin) * ink.scale) as u32).min(max);
    let (x0, y0) = (low(x0), low(y0));
    let (x1, y1) = (high(x1, page.width()), high(y1, page.height()));
    crop_imm(&page, x0, y0, x1 - x0, y1 - y0).to_image()
}
