//! Finds the fold, the tilt and the margins of a page, and straightens it.

use crate::ink::Ink;
use crate::paper::fill_colour;
use image::RgbImage;

/// The empty strip in the middle of two facing pages, as a share of the width.
pub fn fold(page: &RgbImage) -> Option<f32> {
    // Two facing pages are wider than tall, but not as wide as a cut-out line or heading.
    let shape = page.width() as f32 / page.height() as f32;
    if !(1.1..2.2).contains(&shape) {
        return None;
    }
    let ink = Ink::small(page).without_edges();
    // A cut-out paragraph has far fewer lines than a page.
    if Ink::letter_height(&ink.blobs()).is_none_or(|letter| (ink.height as f32) < 12.0 * letter) {
        return None;
    }
    gutter(&ink).map(|x| x as f32 / ink.width as f32)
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

/// How far the page is tilted. Small or doubtful tilts count as none.
pub fn find_tilt(page: &RgbImage) -> f32 {
    tilt(&Ink::small(page).without_edges()).unwrap_or(0.0)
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
    // Grown so that no corner is cut off.
    let (nw, nh) = (w * cos.abs() + h * sin.abs(), w * sin.abs() + h * cos.abs());
    warp(page, (nw.round() as u32, nh.round() as u32), |x, y| {
        let (dx, dy) = (x + 0.5 - nw / 2.0, y + 0.5 - nh / 2.0);
        (dx * cos - dy * sin + cx - 0.5, dx * sin + dy * cos + cy - 0.5)
    })
}

/// A new picture each of whose points is taken from the place in the old one that `from` tells.
pub fn warp(page: &RgbImage, (nw, nh): (u32, u32), from: impl Fn(f32, f32) -> (f32, f32)) -> RgbImage {
    let (w, h) = (page.width() as f32, page.height() as f32);
    let fill = fill_colour(page);
    RgbImage::from_fn(nw, nh, |x, y| {
        let (sx, sy) = from(x as f32, y as f32);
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

/// Whether the lines of a page seem to run from top to bottom, as when it lies on its side.
pub fn is_sideways(page: &RgbImage) -> bool {
    let ink = Ink::small(page).without_edges();
    let blobs = ink.blobs();
    let Some(letter) = Ink::letter_height(&blobs) else { return false };
    let (mut rows, mut columns) = (vec![0f64; ink.height], vec![0f64; ink.width]);
    // The lines of tables and the pictures tell nothing.
    for b in blobs.iter().filter(|b| (b.width().max(b.height()) as f32) < 8.0 * letter) {
        // Nor does what stands at the edges.
        let inside = |at: usize, whole: usize| at * 16 > whole && at * 16 < 15 * whole;
        if !inside(b.x0, ink.width)
            || !inside(b.x1, ink.width)
            || !inside(b.y0, ink.height)
            || !inside(b.y1, ink.height)
        {
            continue;
        }
        for i in b.pixels.iter().map(|i| *i as usize) {
            rows[i / ink.width] += 1.0;
            columns[i % ink.width] += 1.0;
        }
    }
    if rows.iter().sum::<f64>() < 2000.0 {
        return false;
    }
    // Between lines the paper is empty, between the letters of a page it never is.
    let changes = |sums: &[f64]| sums.windows(3).map(|s| (s[2] - s[0]).powi(2)).sum::<f64>();
    changes(&columns) > 2.0 * changes(&rows)
}

/// What is left once margins wider than needed are cut: left, top, right and bottom as shares of the page.
pub fn margins(page: &RgbImage) -> [f32; 4] {
    let all = [0.0, 0.0, 1.0, 1.0];
    let ink = Ink::small(page).without_edges();
    let blobs = ink.blobs();
    let Some(letter) = Ink::letter_height(&blobs) else { return all };
    let solid = blobs.iter().filter(|b| b.width().max(b.height()) as f32 > 0.4 * letter);
    let Some((x0, y0, x1, y1)) = solid.fold(None, |all: Option<(usize, usize, usize, usize)>, b| {
        let (x0, y0, x1, y1) = all.unwrap_or((b.x0, b.y0, b.x1, b.y1));
        Some((x0.min(b.x0), y0.min(b.y0), x1.max(b.x1), y1.max(b.y1)))
    }) else {
        return all;
    };
    let (w, h) = (ink.width as f32, ink.height as f32);
    let margin = 0.05 * w;
    let low = |v: usize, whole: f32| (v as f32 - margin).max(0.0) / whole;
    let high = |v: usize, whole: f32| (v as f32 + 1.0 + margin).min(whole) / whole;
    [low(x0, w), low(y0, h), high(x1, w), high(y1, h)]
}
