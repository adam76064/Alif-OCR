//! Small image steps, written to give the same pixels as the ones the models were trained with.

use image::{GrayImage, Luma};

/// The value below which `percent` of the pixels fall.
pub fn percentile(img: &GrayImage, percent: f32) -> f32 {
    let mut counts = [0usize; 256];
    for p in img.as_raw() {
        counts[*p as usize] += 1;
    }
    let target = percent / 100.0 * (img.as_raw().len().max(1) - 1) as f32;
    let mut seen = 0usize;
    for (value, n) in counts.iter().enumerate() {
        seen += n;
        if seen as f32 > target {
            return value as f32;
        }
    }
    255.0
}

/// For each output pixel: the first input pixel and the weights of the ones it is made from.
type Weights = Vec<(usize, Vec<f32>)>;

fn linear(from: usize, to: usize) -> Weights {
    sampled(from, to, 0, |t| vec![1.0 - t, t])
}

fn cubic(from: usize, to: usize) -> Weights {
    const A: f32 = -0.75;
    let near = |x: f32| ((A + 2.0) * x - (A + 3.0)) * x * x + 1.0;
    let far = |x: f32| ((A * x - 5.0 * A) * x + 8.0 * A) * x - 4.0 * A;
    sampled(from, to, 1, move |t| vec![far(t + 1.0), near(t), near(1.0 - t), far(2.0 - t)])
}

fn sampled(from: usize, to: usize, before: isize, kernel: impl Fn(f32) -> Vec<f32>) -> Weights {
    let scale = from as f32 / to as f32;
    let last = from as isize - 1;
    (0..to)
        .map(|i| {
            let x = (i as f32 + 0.5) * scale - 0.5;
            let base = x.floor();
            let k = kernel(x - base);
            let first = base as isize - before;
            let start = first.clamp(0, last);
            let end = (first + k.len() as isize - 1).clamp(0, last);
            let mut w = vec![0.0; (end - start + 1) as usize];
            for (j, v) in k.into_iter().enumerate() {
                w[((first + j as isize).clamp(0, last) - start) as usize] += v;
            }
            (start as usize, w)
        })
        .collect()
}

/// Each output pixel is the mean of the area it covers.
fn area(from: usize, to: usize) -> Weights {
    if to >= from {
        return linear(from, to);
    }
    let scale = from as f32 / to as f32;
    (0..to)
        .map(|i| {
            let (a, b) = (i as f32 * scale, ((i + 1) as f32 * scale).min(from as f32));
            let (start, end) = (a as usize, (b.ceil() as usize).min(from));
            let w: Vec<f32> = (start..end)
                .map(|p| ((p + 1) as f32).min(b) - (p as f32).max(a))
                .map(|v| v.max(0.0) / (b - a))
                .collect();
            (start, w)
        })
        .collect()
}

fn resample(img: &GrayImage, width: Weights, height: Weights) -> GrayImage {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let raw = img.as_raw();
    let mut rows = vec![0f32; width.len() * h];
    for y in 0..h {
        let line = &raw[y * w..(y + 1) * w];
        for (x, (start, k)) in width.iter().enumerate() {
            rows[y * width.len() + x] = k.iter().zip(&line[*start..]).map(|(k, &p)| k * p as f32).sum();
        }
    }
    let mut out = Vec::with_capacity(width.len() * height.len());
    let mut acc = vec![0f32; width.len()];
    for (start, k) in &height {
        acc.fill(0.0);
        for (j, &k) in k.iter().enumerate() {
            let row = &rows[(start + j) * width.len()..][..width.len()];
            for (a, r) in acc.iter_mut().zip(row) {
                *a += k * r;
            }
        }
        out.extend(acc.iter().map(|v| v.round().clamp(0.0, 255.0) as u8));
    }
    GrayImage::from_raw(width.len() as u32, height.len() as u32, out).expect("size matches")
}

pub fn resize_linear(img: &GrayImage, w: u32, h: u32) -> GrayImage {
    resample(img, linear(img.width() as usize, w as usize), linear(img.height() as usize, h as usize))
}

pub fn resize_cubic(img: &GrayImage, w: u32, h: u32) -> GrayImage {
    resample(img, cubic(img.width() as usize, w as usize), cubic(img.height() as usize, h as usize))
}

pub fn resize_area(img: &GrayImage, w: u32, h: u32) -> GrayImage {
    resample(img, area(img.width() as usize, w as usize), area(img.height() as usize, h as usize))
}

/// Dark text on light paper: turns light-on-dark lines around, evens out strong shadows and
/// strengthens faint print. Ordinary lines come back unchanged.
pub fn normalize_contrast(mut img: GrayImage) -> GrayImage {
    let short = img.width().min(img.height());
    if short < 4 {
        return img;
    }
    let (lo, hi) = (percentile(&img, 1.0), percentile(&img, 99.0));
    if hi - lo >= 25.0 {
        let middle = (lo + hi) / 2.0;
        let light = img.as_raw().iter().filter(|p| **p as f32 > middle).count();
        if light * 2 < img.as_raw().len() {
            image::imageops::invert(&mut img);
        }
    }
    if short >= 8 {
        let paper = paper(&img);
        if percentile(&paper, 95.0) - percentile(&paper, 5.0) > 40.0 {
            for (p, q) in img.iter_mut().zip(paper.iter()) {
                *p = (*p as f32 / (*q as f32).max(1.0) * 255.0).min(255.0) as u8;
            }
        }
    }
    let (lo, hi) = (percentile(&img, 1.0), percentile(&img, 99.0));
    if (25.0..100.0).contains(&(hi - lo)) {
        for p in img.iter_mut() {
            *p = ((*p as f32 - lo) * 255.0 / (hi - lo)).clamp(0.0, 255.0) as u8;
        }
    }
    img
}

/// The paper without its text: a wide closing, then a blur.
fn paper(img: &GrayImage) -> GrayImage {
    let radius = ((img.width().min(img.height()) / 3) | 1).max(3) as usize / 2;
    let widest = slide(&slide(img, radius, u8::max), radius, u8::min);
    let (w, h) = widest.dimensions();
    let k = 2 * radius as u32 + 1;
    // Averaging down and back up is a cheap wide blur.
    let small = resize_area(&widest, (w / k).max(1), (h / k).max(1));
    resize_linear(&small, w, h)
}

/// Maximum or minimum over a square window.
fn slide(img: &GrayImage, radius: usize, pick: fn(u8, u8) -> u8) -> GrayImage {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let src = img.as_raw();
    let mut mid = vec![0u8; w * h];
    for y in 0..h {
        let row = &src[y * w..(y + 1) * w];
        for x in 0..w {
            let window = &row[x.saturating_sub(radius)..(x + radius + 1).min(w)];
            mid[y * w + x] = window.iter().copied().reduce(pick).unwrap_or(row[x]);
        }
    }
    let mut out = mid.clone();
    for y in 0..h {
        for other in y.saturating_sub(radius)..(y + radius + 1).min(h) {
            for x in 0..w {
                out[y * w + x] = pick(out[y * w + x], mid[other * w + x]);
            }
        }
    }
    GrayImage::from_raw(w as u32, h as u32, out).expect("size matches")
}

/// Cuts out `[x0, x1) x [y0, y1)`, filling what falls outside the page or `limits` with paper.
pub fn crop_with_paper(img: &GrayImage, inner: [i64; 4], outer: [i64; 4]) -> GrayImage {
    let [x0, y0, x1, y1] = inner;
    let part = image::imageops::crop_imm(img, x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32).to_image();
    let (left, top) = ((x0 - outer[0]).max(0), (y0 - outer[1]).max(0));
    let (right, bottom) = ((outer[2] - x1).max(0), (outer[3] - y1).max(0));
    if left + top + right + bottom == 0 {
        return part;
    }
    let paper = percentile(&part, 90.0) as u8;
    let mut out = GrayImage::from_pixel(
        part.width() + (left + right) as u32,
        part.height() + (top + bottom) as u32,
        Luma([paper]),
    );
    image::imageops::replace(&mut out, &part, left, top);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resizing_keeps_a_flat_image_flat() {
        let img = GrayImage::from_pixel(37, 53, Luma([143]));
        for out in [resize_area(&img, 11, 16), resize_cubic(&img, 90, 128), resize_linear(&img, 32, 64)] {
            assert!(out.iter().all(|p| *p == 143));
        }
    }

    #[test]
    fn light_text_on_dark_paper_is_turned_around() {
        let mut img = GrayImage::from_pixel(60, 20, Luma([20]));
        for (x, y) in (10..30).flat_map(|x| (8..13).map(move |y| (x, y))) {
            img.put_pixel(x, y, Luma([240]));
        }
        let out = normalize_contrast(img);
        assert!(out.get_pixel(0, 0)[0] > out.get_pixel(12, 10)[0]);
    }
}
