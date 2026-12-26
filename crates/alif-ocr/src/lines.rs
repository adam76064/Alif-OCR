//! Finds text lines with PaddleOCR's PP-OCRv5 mobile detector (Apache-2.0).
//! The steps after the model are ported from Waraqa's `text_lines.py` and `line_crop.py` (Apache-2.0).

use crate::image_ops::{crop_with_paper, resize_linear};
use crate::Runtime;
use alif_core::BBox;
use anyhow::Result;
use image::GrayImage;
use ort::session::Session;
use ort::value::Tensor;
use std::path::Path;

const LONG_SIDE: f32 = 960.0;
const INK: f32 = 0.3;
const SURE: f32 = 0.6;
const GROW: f32 = 1.5;
const MIN_SIZE: f32 = 3.0;

pub struct LineFinder {
    session: Session,
}

impl LineFinder {
    pub fn load(runtime: &Runtime, model: &Path) -> Result<Self> {
        Ok(Self { session: runtime.session(model)? })
    }

    pub fn find(&mut self, page: &GrayImage) -> Result<Vec<BBox>> {
        let (w, h) = page.dimensions();
        if w < 2 || h < 2 {
            return Ok(Vec::new());
        }
        let ratio = (LONG_SIDE / w.max(h) as f32).min(1.0);
        let fit = |side: u32| ((((side as f32 * ratio) as u32) as f32 / 32.0).round() as u32 * 32).max(32);
        let small = resize_linear(page, fit(w), fit(h));
        let (sw, sh) = (small.width() as usize, small.height() as usize);
        let mut x = Vec::with_capacity(3 * sw * sh);
        for (mean, std) in [(0.485, 0.229), (0.456, 0.224), (0.406, 0.225)] {
            x.extend(small.iter().map(|p| (*p as f32 / 255.0 - mean) / std));
        }
        let input = Tensor::from_array(([1usize, 3, sh, sw], x))?;
        let outputs = self.session.run(ort::inputs![input])?;
        let (shape, map) = outputs[0].try_extract_tensor::<f32>()?;
        let (mh, mw) = (shape[2] as usize, shape[3] as usize);
        Ok(without_marks(boxes_from_map(map, mw, mh, w as f32, h as f32)))
    }
}

/// Joins rows of tashkeel, which can be found as lines of their own, with the line they belong to.
fn without_marks(boxes: Vec<BBox>) -> Vec<BBox> {
    let line_of = |b: &BBox| {
        boxes.iter().position(|line| {
            b.height() < 0.5 * line.height()
                && b.width() < 0.5 * line.width()
                && b.overlap_x(line) > 0.9 * b.width()
                && b.overlap_y(line) > 0.5 * b.height()
        })
    };
    let lines: Vec<Option<usize>> = boxes.iter().map(line_of).collect();
    let mut out = boxes.clone();
    for (b, line) in boxes.iter().zip(&lines) {
        if let Some(k) = *line {
            (out[k].y0, out[k].y1) = (out[k].y0.min(b.y0), out[k].y1.max(b.y1));
        }
    }
    out.into_iter().zip(lines).filter(|(_, line)| line.is_none()).map(|(b, _)| b).collect()
}

fn boxes_from_map(map: &[f32], w: usize, h: usize, page_w: f32, page_h: f32) -> Vec<BBox> {
    let (sx, sy) = (page_w / w as f32, page_h / h as f32);
    let mut out = Vec::new();
    for blob in blobs(map, w, h) {
        let Some(rect) = Rect::around(&blob) else { continue };
        if rect.short() < MIN_SIZE || rect.mean(map, w, h) < SURE {
            continue;
        }
        let grow = rect.a * rect.b * GROW / (2.0 * (rect.a + rect.b));
        let rect = Rect { a: rect.a + 2.0 * grow, b: rect.b + 2.0 * grow, ..rect };
        if rect.short() < MIN_SIZE + 2.0 {
            continue;
        }
        let (ex, ey) = rect.half_extent();
        let fit = |v: f32, max: f32| v.round().clamp(0.0, max);
        let b = BBox::new(
            fit((rect.cx - ex) * sx, page_w),
            fit((rect.cy - ey) * sy, page_h),
            fit((rect.cx + ex) * sx, page_w),
            fit((rect.cy + ey) * sy, page_h),
        );
        if b.width() >= 2.0 && b.height() >= 2.0 {
            out.push(b);
        }
    }
    out
}

/// Border points of each connected group of ink pixels.
fn blobs(map: &[f32], w: usize, h: usize) -> Vec<Vec<(f32, f32)>> {
    let mut seen = vec![false; w * h];
    let mut out = Vec::new();
    let mut stack = Vec::new();
    for start in 0..w * h {
        if seen[start] || map[start] <= INK {
            continue;
        }
        // The first and last pixel of each row are enough to draw the outline.
        let mut ends: std::collections::BTreeMap<usize, (usize, usize)> = Default::default();
        seen[start] = true;
        stack.push(start);
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            let e = ends.entry(y).or_insert((x, x));
            *e = (e.0.min(x), e.1.max(x));
            for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let n = ny * w + nx;
                    if !seen[n] && map[n] > INK {
                        seen[n] = true;
                        stack.push(n);
                    }
                }
            }
        }
        out.push(ends.iter().flat_map(|(&y, &(a, b))| [(a as f32, y as f32), (b as f32, y as f32)]).collect());
    }
    out
}

/// A rectangle turned by the angle whose cosine and sine are `cos` and `sin`.
struct Rect {
    cx: f32,
    cy: f32,
    a: f32,
    b: f32,
    cos: f32,
    sin: f32,
}

impl Rect {
    /// The smallest rectangle, at any angle, around the points.
    fn around(points: &[(f32, f32)]) -> Option<Rect> {
        let hull = hull(points);
        if hull.len() < 3 {
            return None;
        }
        let mut best: Option<Rect> = None;
        for (i, p) in hull.iter().enumerate() {
            let q = hull[(i + 1) % hull.len()];
            let (dx, dy) = (q.0 - p.0, q.1 - p.1);
            let len = dx.hypot(dy);
            if len == 0.0 {
                continue;
            }
            let (cos, sin) = (dx / len, dy / len);
            let (mut u0, mut u1, mut v0, mut v1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
            for &(x, y) in &hull {
                let (u, v) = (x * cos + y * sin, y * cos - x * sin);
                (u0, u1, v0, v1) = (u0.min(u), u1.max(u), v0.min(v), v1.max(v));
            }
            let (a, b) = (u1 - u0, v1 - v0);
            if best.as_ref().is_none_or(|r| a * b < r.a * r.b) {
                let (u, v) = ((u0 + u1) / 2.0, (v0 + v1) / 2.0);
                best = Some(Rect { cx: u * cos - v * sin, cy: u * sin + v * cos, a, b, cos, sin });
            }
        }
        best
    }

    fn short(&self) -> f32 {
        self.a.min(self.b)
    }

    fn half_extent(&self) -> (f32, f32) {
        let (cos, sin) = (self.cos.abs(), self.sin.abs());
        ((self.a * cos + self.b * sin) / 2.0, (self.a * sin + self.b * cos) / 2.0)
    }

    fn mean(&self, map: &[f32], w: usize, h: usize) -> f32 {
        let (ex, ey) = self.half_extent();
        let range = |c: f32, e: f32, max: usize| {
            ((c - e).floor().max(0.0) as usize)..=((c + e).ceil().max(0.0) as usize).min(max - 1)
        };
        let (mut sum, mut n) = (0.0, 0u32);
        for y in range(self.cy, ey, h) {
            for x in range(self.cx, ex, w) {
                let (dx, dy) = (x as f32 - self.cx, y as f32 - self.cy);
                let (u, v) = (dx * self.cos + dy * self.sin, dy * self.cos - dx * self.sin);
                if u.abs() <= self.a / 2.0 + 0.5 && v.abs() <= self.b / 2.0 + 0.5 {
                    sum += map[y * w + x];
                    n += 1;
                }
            }
        }
        sum / n.max(1) as f32
    }
}

fn hull(points: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut p = points.to_vec();
    p.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    p.dedup();
    if p.len() < 3 {
        return p;
    }
    let turn = |o: (f32, f32), a: (f32, f32), b: (f32, f32)| (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0);
    let half = |it: &mut dyn Iterator<Item = (f32, f32)>| {
        let mut out: Vec<(f32, f32)> = Vec::new();
        for q in it {
            while out.len() >= 2 && turn(out[out.len() - 2], out[out.len() - 1], q) <= 0.0 {
                out.pop();
            }
            out.push(q);
        }
        out.pop();
        out
    };
    let mut out = half(&mut p.iter().copied());
    out.extend(half(&mut p.iter().rev().copied()));
    out
}

/// Cuts one line out with the margins the reader was trained with, keeping its neighbours out.
pub fn cut_line(page: &GrayImage, b: &BBox, all: &[BBox]) -> Option<GrayImage> {
    let (w, h) = (page.width() as f32, page.height() as f32);
    let size = b.height().max(4.0);
    let (mut top, mut bottom) = (0.0f32, h);
    for n in all.iter().filter(|n| *n != b && n.overlap_x(b) > 0.0) {
        if n.center_y() < b.center_y() {
            top = top.max((0.5 * (n.y1 + b.y0)).min(b.y0 + 0.12 * size));
        } else if n.center_y() > b.center_y() {
            bottom = bottom.min((0.5 * (b.y1 + n.y0)).max(b.y1 - 0.12 * size));
        }
    }
    let r = |v: f32| v.round() as i64;
    let inner = [
        r((b.x0 - 0.25 * size).max(0.0)),
        r(top.max(b.y0 - 0.14 * size)),
        r((b.x1 + 0.25 * size).min(w)),
        r(bottom.min(b.y1 + 0.14 * size)),
    ];
    if inner[2] <= inner[0] || inner[3] <= inner[1] {
        return None;
    }
    let outer = [r(b.x0 - 0.35 * size), r(b.y0 - 0.18 * size), r(b.x1 + 0.35 * size), r(b.y1 + 0.18 * size)];
    Some(crop_with_paper(page, inner, outer))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tashkeel_belongs_to_the_line_below_it() {
        let line = BBox::new(134., 141., 1454., 235.);
        let next = BBox::new(131., 235., 1450., 332.);
        let small = BBox::new(600., 340., 900., 370.);
        let out = without_marks(vec![BBox::new(1129., 128., 1265., 171.), line, next, small]);
        assert_eq!(out, [BBox::new(134., 128., 1454., 235.), next, small]);
    }

    #[test]
    fn a_band_of_ink_becomes_one_grown_box() {
        let (w, h) = (100, 40);
        let mut map = vec![0.0; w * h];
        for y in 10..21 {
            for x in 20..81 {
                map[y * w + x] = 0.9;
            }
        }
        let b = boxes_from_map(&map, w, h, 200.0, 80.0);
        assert_eq!(b.len(), 1);
        // 60 x 10 grown by 600 * 1.5 / 140 = 6.43 on each side, at twice the size
        assert_eq!(b[0], BBox::new(27.0, 7.0, 173.0, 53.0));
    }

    #[test]
    fn weak_and_tiny_marks_are_dropped() {
        let mut map = vec![0.0; 100 * 40];
        map[505] = 1.0;
        for x in 10..60 {
            for y in 20..30 {
                map[y * 100 + x] = 0.4;
            }
        }
        assert!(boxes_from_map(&map, 100, 40, 100.0, 40.0).is_empty());
    }
}
