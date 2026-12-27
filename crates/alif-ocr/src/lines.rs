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
        let mut map = map.to_vec();
        part_rows(&mut map, mw, mh);
        Ok(without_marks(boxes_from_map(&map, mw, mh, w as f32, h as f32)))
    }
}

/// The height most of the lines have.
fn usual_height(boxes: &[BBox]) -> f32 {
    let mut heights: Vec<f32> = boxes.iter().filter(|b| b.width() > 4.0 * b.height()).map(BBox::height).collect();
    heights.sort_by(f32::total_cmp);
    heights.get(heights.len() / 2).copied().unwrap_or(0.0)
}

/// Joins rows of tashkeel, which can be found as lines of their own, with the line they belong to. A line does not
/// grow beyond the usual height of the page's lines this way.
fn without_marks(boxes: Vec<BBox>) -> Vec<BBox> {
    let usual = usual_height(&boxes);
    let line_of = |b: &BBox| {
        boxes.iter().position(|line| {
            b.height() < 0.5 * line.height().max(usual.min(1.5 * line.height()))
                && b.width() < 0.7 * line.width()
                && b.overlap_x(line) > 0.9 * b.width()
                && b.overlap_y(line) > 0.25 * b.height()
        })
    };
    let lines: Vec<Option<usize>> = boxes.iter().map(line_of).collect();
    let mut out = boxes.clone();
    for (b, line) in boxes.iter().zip(&lines) {
        if let Some(line) = line.map(|k| &mut out[k]) {
            let room = (usual - line.height()).max(0.0);
            line.y0 -= (line.y0 - b.y0).clamp(0.0, room);
            line.y1 += (b.y1 - line.y1).clamp(0.0, (usual - line.height()).max(0.0));
        }
    }
    out.into_iter().zip(lines).filter(|(_, line)| line.is_none()).map(|(b, _)| b).collect()
}

/// Parts lines from the tashkeel above them, and from other lines, where they only touch here and there. From its
/// middle a line gets thinner row by row; where the rows fill up again, something else begins.
fn part_rows(map: &mut [f32], w: usize, h: usize) {
    for blob in blobs(map, w, h) {
        let y0 = blob[0].1 as usize;
        // The two ends of each row come one after the other.
        let ends: Vec<(usize, usize)> = blob.chunks(2).map(|e| (e[0].0 as usize, e[1].0 as usize)).collect();
        let full: Vec<usize> = blob.chunks(2).map(|ends| filled(ends, map, w)).collect();
        let Some((middle, &most)) = full.iter().enumerate().max_by_key(|f| f.1) else { continue };
        // Letters of a title and drawings are not made of rows.
        if most < 4 * full.len() {
            continue;
        }
        let mut cuts = Vec::new();
        for up in [true, false] {
            let rows: Vec<usize> = if up { (0..middle).rev().collect() } else { (middle + 1..full.len()).collect() };
            let mut thin = middle;
            for y in rows {
                if full[y] < full[thin] {
                    thin = y;
                } else if full[thin] * 10 < most * 3 && full[y] * 2 > full[thin] * 3 + 8 {
                    cuts.push(thin);
                    thin = y;
                }
            }
        }
        for k in cuts {
            let (a, b) = ends[k];
            map[(y0 + k) * w + a..=(y0 + k) * w + b].fill(0.0);
        }
    }
}

fn boxes_from_map(map: &[f32], w: usize, h: usize, page_w: f32, page_h: f32) -> Vec<BBox> {
    let (sx, sy) = (page_w / w as f32, page_h / h as f32);
    let sure = |r: &Rect| r.short() >= MIN_SIZE && r.mean(map, w, h) >= SURE;
    let fit = |v: f32, max: f32| v.round().clamp(0.0, max);
    let grown = |rect: Rect| {
        let grow = rect.a * rect.b * GROW / (2.0 * (rect.a + rect.b));
        let rect = Rect { a: rect.a + 2.0 * grow, b: rect.b + 2.0 * grow, ..rect };
        let (ex, ey) = rect.half_extent();
        let b = BBox::new(
            fit((rect.cx - ex) * sx, page_w),
            fit((rect.cy - ey) * sy, page_h),
            fit((rect.cx + ex) * sx, page_w),
            fit((rect.cy + ey) * sy, page_h),
        );
        (rect.short() >= MIN_SIZE + 2.0 && b.width() >= 2.0 && b.height() >= 2.0).then_some(b)
    };
    let mut out = Vec::new();
    let mut trimmed = Vec::new();
    for blob in blobs(map, w, h) {
        let Some(whole) = Rect::around(&blob) else { continue };
        // One mark or tail that sticks out can make the box of a clear line mostly empty.
        let middle = Rect::around(&without_tails(&blob, map, w)).filter(sure).and_then(grown);
        let whole = if sure(&whole) { grown(whole) } else { middle };
        if let Some(b) = whole {
            out.push(b);
            trimmed.push(middle);
        }
    }
    // A line much taller than the others holds marks of the lines around it, and cannot be read like that.
    let usual = usual_height(&out);
    for (b, middle) in out.iter_mut().zip(trimmed) {
        if let Some(m) = middle.filter(|m| b.height() > 1.5 * usual && (0.75..1.25).contains(&(m.height() / usual))) {
            *b = m;
        }
    }
    out
}

/// The rows of a line of text without the thin ones above and below. Nothing when it is no such line.
fn without_tails(blob: &[(f32, f32)], map: &[f32], w: usize) -> Vec<(f32, f32)> {
    let full: Vec<usize> = blob.chunks(2).map(|ends| filled(ends, map, w)).collect();
    let most = full.iter().copied().max().unwrap_or(0);
    let thick = |f: &usize| *f * 4 > most;
    match (full.iter().position(thick), full.iter().rposition(thick)) {
        (Some(a), Some(b)) if most > 4 * (b - a + 1) => blob[2 * a..=2 * b + 1].to_vec(),
        _ => Vec::new(),
    }
}

/// How many ink pixels a row has between its two ends.
fn filled(ends: &[(f32, f32)], map: &[f32], w: usize) -> usize {
    let row = ends[0].1 as usize * w;
    map[row + ends[0].0 as usize..=row + ends[1].0 as usize].iter().filter(|v| **v > INK).count()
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

/// Where the picture of a line begins on the page.
pub fn line_left(b: &BBox) -> i64 {
    (b.x0 - 0.35 * b.height().max(4.0)).round() as i64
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
    let outer = [line_left(b), r(b.y0 - 0.18 * size), r(b.x1 + 0.35 * size), r(b.y1 + 0.18 * size)];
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
        assert_eq!(out, [line, next, small]);
    }

    #[test]
    fn a_line_is_parted_from_the_tashkeel_that_touches_it() {
        let (w, h) = (200, 60);
        let mut map = vec![0.0; w * h];
        let mut fill = |x: std::ops::Range<usize>, y: std::ops::Range<usize>| {
            y.for_each(|y| x.clone().for_each(|x| map[y * w + x] = 1.0));
        };
        fill(10..190, 20..38);
        [20, 60, 100, 140].into_iter().for_each(|x| fill(x..x + 16, 10..17));
        [20, 60, 100, 140].into_iter().for_each(|x| fill(x..x + 5, 17..20));
        part_rows(&mut map, w, h);
        let out = without_marks(boxes_from_map(&map, w, h, 200.0, 60.0));
        assert_eq!(out.len(), 1);
        assert!(out[0].y0 > 5.0 && out[0].y1 > 40.0, "{out:?}");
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
