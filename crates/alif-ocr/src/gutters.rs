//! The line finder often draws one box over text that stands side by side: two halves of a verse,
//! or two columns with a narrow gap. A gap at the same place in line after line gives it away.

use crate::image_ops::percentile;
use alif_core::order::typical_height;
use alif_core::BBox;
use image::GrayImage;

/// How many lines, one under the other, must share a gap.
const LINES: usize = 3;

/// Cuts the boxes that lie across a shared gap. The others are returned as they are.
pub fn split_at_gutters(page: &GrayImage, mut boxes: Vec<BBox>) -> Vec<BBox> {
    let ink = ((percentile(page, 2.0) + percentile(page, 95.0)) / 2.0) as u8;
    let size = typical_height(&boxes).max(1.0);
    let mut order: Vec<usize> = (0..boxes.len()).collect();
    order.sort_by(|&a, &b| boxes[a].center_y().total_cmp(&boxes[b].center_y()));
    let gaps: Vec<Vec<Gap>> = boxes.iter().map(|b| wide_gaps(page, b, ink, size)).collect();
    let mut cuts: Vec<Vec<Gap>> = vec![Vec::new(); boxes.len()];
    for (at, &i) in order.iter().enumerate() {
        for &gap in &gaps[i] {
            let mut shared = gap;
            let mut members = vec![i];
            let mut count = 1;
            let mut last = boxes[i];
            for &j in &order[at + 1..] {
                let b = &boxes[j];
                if b.center_y() - last.center_y() > 4.5 * size {
                    break;
                }
                // Text that ends at the gap agrees with it; text on one side only says nothing.
                if b.x1 <= shared.0 + 0.4 * size || b.x0 >= shared.1 - 0.4 * size {
                    continue;
                }
                let common = |g: &Gap| (shared.0.max(g.0), shared.1.min(g.1));
                let best = gaps[j].iter().map(common).max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)));
                match best.filter(|g| g.1 - g.0 > 0.45 * size) {
                    Some(g) => {
                        shared = g;
                        members.push(j);
                        count += 1;
                        last = *b;
                    }
                    None => break,
                }
            }
            // Halves already found apart, right beside the gap, count as well.
            let pairs = rows_beside(&boxes, shared, &members, size);
            count += pairs.len();
            if count >= LINES {
                for (left, right) in pairs {
                    boxes[left].x1 = boxes[left].x1.min(shared.0 + 0.1 * size);
                    boxes[right].x0 = boxes[right].x0.max(shared.1 - 0.1 * size);
                }
                for m in members {
                    if !cuts[m].iter().any(|c| c.0 < shared.1 && shared.0 < c.1) {
                        cuts[m].push(shared);
                    }
                }
            }
        }
    }
    let mut out = Vec::with_capacity(boxes.len());
    for (b, mut cuts) in boxes.into_iter().zip(cuts) {
        cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut from = b.x0;
        for cut in cuts {
            out.push(BBox::new(from, b.y0, cut.0 + 0.1 * size, b.y1));
            from = cut.1 - 0.1 * size;
        }
        out.push(BBox::new(from, b.y0, b.x1, b.y1));
    }
    split_between_columns(page, &out, ink, size)
}

/// Cuts a box that runs over the space between two columns, though the lines right above and right below
/// it stop there. A stroke or a speck in the space can hide the gap from the search above.
fn split_between_columns(page: &GrayImage, boxes: &[BBox], ink: u8, size: f32) -> Vec<BBox> {
    let mut out = Vec::with_capacity(boxes.len());
    for b in boxes {
        // The space between the two boxes of the nearest row on one side of the line.
        let space = |below: bool| {
            let side = |x: &&BBox| {
                let far = if below { x.center_y() - b.center_y() } else { b.center_y() - x.center_y() };
                far > 0.6 * size && far < 4.5 * size
            };
            let near: Vec<&BBox> = boxes.iter().filter(side).collect();
            let pairs = near.iter().flat_map(|l| near.iter().map(move |r| (*l, *r)));
            pairs
                .filter(|(l, r)| l.overlap_y(r) > 0.5 * l.height().min(r.height()))
                .filter(|(l, r)| l.width().min(r.width()) > 5.0 * size && r.x0 - l.x1 > 0.3 * size)
                // Only a line as wide as both columns together can be made of two.
                .filter(|(l, r)| b.x0 < l.x0 + 4.0 * size && b.x1 > r.x1 - 4.0 * size)
                .map(|(l, r)| (l.x1, r.x0))
                .max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)))
        };
        let strip = space(false).zip(space(true)).map(|(a, b)| (a.0.max(b.0), a.1.min(b.1)));
        let gap = strip.filter(|s| s.1 - s.0 > 0.3 * size).and_then(|s| widest_white(page, b, s, ink));
        match gap.filter(|g| g.1 - g.0 > 0.35 * size) {
            Some((from, to)) => {
                out.push(BBox::new(b.x0, b.y0, from + 0.1 * size, b.y1));
                out.push(BBox::new(to - 0.1 * size, b.y0, b.x1, b.y1));
            }
            None => out.push(*b),
        }
    }
    out
}

/// The widest part of `strip` without ink between the top and the bottom of a line.
fn widest_white(page: &GrayImage, b: &BBox, strip: Gap, ink: u8) -> Option<Gap> {
    let (y0, y1) = ((b.y0 + b.height() / 6.0) as u32, ((b.y1 - b.height() / 6.0) as u32).min(page.height()));
    let (mut best, mut from): (Option<Gap>, f32) = (None, strip.0);
    for x in strip.0 as u32..=(strip.1 as u32).min(page.width().saturating_sub(1)) {
        if (y0..y1).any(|y| page.get_pixel(x, y)[0] < ink) {
            from = x as f32 + 1.0;
        } else if best.is_none_or(|g| x as f32 + 1.0 - from > g.1 - g.0) {
            best = Some((from, x as f32 + 1.0));
        }
    }
    best
}

type Gap = (f32, f32);

/// Pairs of boxes near `members`, left and right, that end and start at the gap.
fn rows_beside(boxes: &[BBox], gap: Gap, members: &[usize], size: f32) -> Vec<(usize, usize)> {
    let (top, bottom) = members
        .iter()
        .fold((f32::MAX, f32::MIN), |(t, b), &m| (t.min(boxes[m].center_y()), b.max(boxes[m].center_y())));
    // Boxes are drawn a little larger than their text, so they can reach into the gap.
    let in_gap = |x: f32| x > gap.0 - 0.6 * size && x < gap.1 + 0.6 * size;
    let near: Vec<usize> = (0..boxes.len())
        .filter(|&i| {
            let b = &boxes[i];
            b.width() > 3.0 * size && b.center_y() > top - 6.0 * size && b.center_y() < bottom + 6.0 * size
        })
        .collect();
    let beside = |l: usize| {
        let row = |r: usize| boxes[l].overlap_y(&boxes[r]) > 0.5 * size.min(boxes[l].height());
        near.iter().copied().find(|&r| r != l && in_gap(boxes[r].x0) && row(r))
    };
    near.iter().filter(|&&l| in_gap(boxes[l].x1)).filter_map(|&l| Some((l, beside(l)?))).collect()
}

/// White strips from the top of a line to its bottom, wider than the space between words, with a
/// good stretch of text on both sides.
fn wide_gaps(page: &GrayImage, b: &BBox, ink: u8, size: f32) -> Vec<Gap> {
    let height = b.height();
    if b.width() < 8.0 * height {
        return Vec::new();
    }
    let (x0, x1) = (b.x0.max(0.0) as u32, (b.x1 as u32).min(page.width()));
    // The edges of the box can touch the lines above and below.
    let (y0, y1) = ((b.y0 + height / 6.0) as u32, ((b.y1 - height / 6.0) as u32).min(page.height()));
    let mut out = Vec::new();
    let mut from = None;
    for x in x0..x1 {
        let empty = (y0..y1).all(|y| page.get_pixel(x, y)[0] >= ink);
        match (empty, from) {
            (true, None) => from = Some(x),
            (false, Some(f)) => {
                let gap = (f as f32, x as f32);
                if gap.1 - gap.0 > 0.55 * height.min(size) && gap.0 - b.x0 > 3.0 * height && b.x1 - gap.1 > 3.0 * height
                {
                    out.push(gap);
                }
                from = None;
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Luma;

    /// Lines of words 30 wide and 10 apart, with a gap from 200 to `200 + gap`.
    fn page(lines: u32, gap: u32) -> (GrayImage, Vec<BBox>) {
        let mut page = GrayImage::from_pixel(440, 40 * lines + 20, Luma([240]));
        let mut boxes = Vec::new();
        for k in 0..lines {
            let y = 10 + 40 * k;
            for start in [0, 200 + gap] {
                for x in (start..start + 200).filter(|x| (x - start) % 40 < 30) {
                    (y + 4..y + 20).for_each(|y| page.put_pixel(x, y, Luma([20])));
                }
            }
            boxes.push(BBox::new(0., y as f32, 440., y as f32 + 24.));
        }
        (page, boxes)
    }

    #[test]
    fn a_shared_gap_parts_the_lines() {
        let (page, boxes) = page(3, 30);
        let out = split_at_gutters(&page, boxes);
        assert_eq!(out.len(), 6);
        assert!(out[0].x1 < out[1].x0 && out[0].x1 > 185. && out[1].x0 < 232., "{out:?}");
    }

    #[test]
    fn a_speck_between_the_columns_does_not_join_them() {
        let (mut page, mut boxes) = page(3, 30);
        (50..66).for_each(|y| (208..214).for_each(|x| page.put_pixel(x, y, Luma([20]))));
        for k in [2, 0] {
            let b = boxes.remove(k);
            boxes.extend([BBox::new(0., b.y0, 202., b.y1), BBox::new(228., b.y0, 440., b.y1)]);
        }
        assert_eq!(split_at_gutters(&page, boxes.clone()).len(), 6);
        // A line with nothing below it can be a title over both columns.
        boxes.retain(|b| b.y0 < 80.);
        assert_eq!(split_at_gutters(&page, boxes).len(), 3);
    }

    #[test]
    fn two_lines_or_ordinary_spaces_are_left_alone() {
        let (two, boxes) = page(2, 30);
        assert_eq!(split_at_gutters(&two, boxes.clone()), boxes);
        let (narrow, boxes) = page(5, 0);
        assert_eq!(split_at_gutters(&narrow, boxes.clone()), boxes);
    }
}
