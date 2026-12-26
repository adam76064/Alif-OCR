//! Right-to-left reading order.
//!
//! The page is cut again and again: where a clear gap runs down between boxes, into columns that
//! are read from the right; where a box lies across the columns, into the parts above and below it.

use crate::BBox;

/// Positions of `boxes` in the order an Arabic reader would read them. A box can be a line or a
/// whole block of lines; `line` is the usual height of one line.
pub fn reading_order(boxes: &[BBox], line: f32) -> Vec<usize> {
    let mut out = Vec::with_capacity(boxes.len());
    cut((0..boxes.len()).collect(), boxes, line.max(1.0), &mut out);
    out
}

/// The order inside one block of lines: row by row from the top, each row from the right, so two
/// halves of a verse stay together. A narrow box of text set into the block is read on its own.
pub fn block_order(boxes: &[BBox], line: f32) -> Vec<usize> {
    let line = line.max(1.0);
    let ids: Vec<usize> = (0..boxes.len()).collect();
    let pairs: Vec<Vec<usize>> = group_rows(&ids, boxes).into_iter().filter(|r| r.len() == 2).collect();
    if pairs.len() >= 2 {
        let side = |k: usize| extent(&pairs.iter().map(|r| r[k]).collect::<Vec<_>>(), boxes);
        let (right, left) = (side(0), side(1));
        let uneven = right.width().min(left.width()) < 0.7 * right.width().max(left.width());
        if uneven && right.x0 - left.x1 > 0.3 * line {
            return reading_order(boxes, line);
        }
    }
    rows(&ids, boxes)
}

/// The middle height of the boxes.
pub fn typical_height<'a>(boxes: impl IntoIterator<Item = &'a BBox>) -> f32 {
    let mut h: Vec<f32> = boxes.into_iter().map(BBox::height).collect();
    h.sort_by(f32::total_cmp);
    h.get(h.len() / 2).copied().unwrap_or(0.0)
}

fn cut(ids: Vec<usize>, boxes: &[BBox], line: f32, out: &mut Vec<usize>) {
    if ids.len() < 2 {
        out.extend(ids);
        return;
    }
    if let Some((above, rest, below)) = split_at_centered_box(&ids, boxes, line) {
        out.extend(above);
        cut(rest, boxes, line, out);
        out.extend(below);
        return;
    }
    if let Some((right, left)) = split_columns(&ids, boxes, line) {
        cut(right, boxes, line, out);
        cut(left, boxes, line, out);
        return;
    }
    if let Some((above, across, below)) = split_at_wide_box(&ids, boxes, line) {
        cut(above, boxes, line, out);
        out.extend(across);
        cut(below, boxes, line, out);
        return;
    }
    out.extend(rows(&ids, boxes));
}

/// Splits at the widest empty vertical strip with more than one line on each side.
fn split_columns(ids: &[usize], boxes: &[BBox], line: f32) -> Option<(Vec<usize>, Vec<usize>)> {
    if ids.len() < 2 {
        return None;
    }
    let mut by_x = ids.to_vec();
    by_x.sort_by(|&a, &b| boxes[a].x0.total_cmp(&boxes[b].x0));
    let mut reach = boxes[by_x[0]].x1;
    let mut best: Option<(f32, usize)> = None;
    for (k, &i) in by_x.iter().enumerate().skip(1) {
        let gap = boxes[i].x0 - reach;
        if gap > 0.3 * line
            && extent(&by_x[..k], boxes).height() > 1.6 * line
            && extent(&by_x[k..], boxes).height() > 1.6 * line
            && side_by_side(&by_x[..k], &by_x[k..], boxes)
            && best.is_none_or(|(g, _)| gap > g)
        {
            best = Some((gap, k));
        }
        reach = reach.max(boxes[i].x1);
    }
    best.map(|(_, k)| (by_x[k..].to_vec(), by_x[..k].to_vec()))
}

/// Takes off a first or last box that sits over the gap between two columns, such as a page number.
fn split_at_centered_box(ids: &[usize], boxes: &[BBox], line: f32) -> Option<Bands> {
    let rows = group_rows(ids, boxes);
    let in_gap = |row: &Vec<usize>| {
        let [i] = row[..] else { return false };
        let others: Vec<usize> = ids.iter().copied().filter(|&j| j != i).collect();
        if others.len() < 2 {
            return false;
        }
        let Some((right, left)) = split_columns(&others, boxes, line) else { return false };
        let center = (boxes[i].x0 + boxes[i].x1) / 2.0;
        center > extent(&left, boxes).x1 && center < extent(&right, boxes).x0
    };
    let without = |i: usize| ids.iter().copied().filter(|&j| j != i).collect();
    let (first, last) = (rows.first()?, rows.last()?);
    if in_gap(first) {
        return Some((first.clone(), without(first[0]), Vec::new()));
    }
    in_gap(last).then(|| (Vec::new(), without(last[0]), last.clone()))
}

fn extent(ids: &[usize], boxes: &[BBox]) -> BBox {
    ids.iter().skip(1).fold(boxes[ids[0]], |a, &i| a.union(&boxes[i]))
}

fn side_by_side(a: &[usize], b: &[usize], boxes: &[BBox]) -> bool {
    let (a, b) = (extent(a, boxes), extent(b, boxes));
    a.overlap_y(&b) > 0.3 * a.height().min(b.height())
}

type Bands = (Vec<usize>, Vec<usize>, Vec<usize>);

/// Finds the topmost box that lies across two columns, and splits the page around it.
fn split_at_wide_box(ids: &[usize], boxes: &[BBox], line: f32) -> Option<Bands> {
    let across = |i: usize| {
        let wide = &boxes[i];
        let others = || ids.iter().filter(|&&j| j != i && boxes[j].overlap_y(wide) < 0.3 * line).map(|&j| &boxes[j]);
        others().any(|p| {
            others().any(|q| {
                p.overlap_y(q) > 0.5 * p.height().min(q.height())
                    && q.x0 - p.x1 > 0.3 * line
                    && p.width().min(q.width()) > 3.0 * line
                    && wide.x0 < p.x1 - line
                    && wide.x1 > q.x0 + line
            })
        })
    };
    let i = ids
        .iter()
        .copied()
        .filter(|&i| across(i))
        .min_by(|&a, &b| boxes[a].center_y().total_cmp(&boxes[b].center_y()))?;
    let middle = boxes[i].center_y();
    let (mut above, mut below) = (Vec::new(), Vec::new());
    for &j in ids.iter().filter(|&&j| j != i) {
        if boxes[j].center_y() < middle { &mut above } else { &mut below }.push(j);
    }
    Some((above, vec![i], below))
}

/// Boxes grouped into rows from top to bottom; each row runs from right to left.
fn group_rows(ids: &[usize], boxes: &[BBox]) -> Vec<Vec<usize>> {
    let mut sorted = ids.to_vec();
    sorted.sort_by(|&a, &b| boxes[a].center_y().total_cmp(&boxes[b].center_y()));
    let mut rows: Vec<Vec<usize>> = Vec::new();
    for i in sorted {
        let joins = rows.last().is_some_and(|row| {
            row.iter().all(|&j| {
                let (a, b) = (&boxes[i], &boxes[j]);
                a.overlap_y(b) > 0.5 * a.height().min(b.height()) && a.overlap_x(b) < 0.3 * a.width().min(b.width())
            })
        });
        if joins {
            rows.last_mut().unwrap().push(i);
        } else {
            rows.push(vec![i]);
        }
    }
    for row in &mut rows {
        row.sort_by(|&a, &b| boxes[b].x1.total_cmp(&boxes[a].x1));
    }
    rows
}

fn rows(ids: &[usize], boxes: &[BBox]) -> Vec<usize> {
    group_rows(ids, boxes).into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(x0: f32, y0: f32, x1: f32) -> BBox {
        BBox::new(x0, y0, x1, y0 + 20.0)
    }

    fn reading_order(boxes: &[BBox]) -> Vec<usize> {
        super::reading_order(boxes, typical_height(boxes))
    }

    #[test]
    fn empty_page() {
        assert!(reading_order(&[]).is_empty());
    }

    #[test]
    fn verse_halves_stay_on_their_row() {
        let boxes = [b(0., 0., 180.), b(220., 0., 400.), b(0., 30., 180.), b(220., 30., 400.)];
        assert_eq!(block_order(&boxes, 20.0), [1, 0, 3, 2]);
    }

    #[test]
    fn a_narrow_inset_is_read_on_its_own() {
        let boxes = [
            b(0., 0., 400.),
            b(0., 30., 280.),
            b(320., 32., 400.),
            b(0., 60., 280.),
            b(320., 62., 400.),
            b(0., 90., 400.),
        ];
        assert_eq!(block_order(&boxes, 20.0), [0, 2, 4, 1, 3, 5]);
    }

    #[test]
    fn tall_blocks_count_as_columns() {
        let boxes = [BBox::new(0., 0., 180., 300.), BBox::new(220., 0., 400., 140.), BBox::new(220., 160., 400., 300.)];
        assert_eq!(super::reading_order(&boxes, 20.0), [1, 2, 0]);
    }

    #[test]
    fn right_column_is_read_first() {
        // 0-2 left column, 3-5 right column
        let boxes = [
            b(0., 0., 180.),
            b(0., 30., 180.),
            b(0., 60., 180.),
            b(220., 0., 400.),
            b(220., 30., 400.),
            b(220., 60., 400.),
        ];
        assert_eq!(reading_order(&boxes), [3, 4, 5, 0, 1, 2]);
    }

    #[test]
    fn three_columns() {
        let boxes = [
            b(0., 0., 100.),
            b(0., 30., 100.),
            b(130., 0., 230.),
            b(130., 30., 230.),
            b(260., 0., 360.),
            b(260., 30., 360.),
        ];
        assert_eq!(reading_order(&boxes), [4, 5, 2, 3, 0, 1]);
    }

    #[test]
    fn a_heading_in_the_middle_splits_the_columns() {
        let boxes = [
            b(0., 0., 180.),
            b(0., 30., 180.),
            b(220., 0., 400.),
            b(220., 30., 400.),
            b(50., 70., 350.),
            b(0., 110., 180.),
            b(0., 140., 180.),
            b(220., 110., 400.),
            b(220., 140., 400.),
        ];
        assert_eq!(reading_order(&boxes), [2, 3, 0, 1, 4, 7, 8, 5, 6]);
    }

    #[test]
    fn title_and_page_number_around_columns() {
        let boxes = [
            b(50., 0., 350.),
            b(0., 40., 180.),
            b(0., 70., 180.),
            b(220., 40., 400.),
            b(220., 70., 400.),
            b(190., 110., 210.),
        ];
        assert_eq!(reading_order(&boxes), [0, 3, 4, 1, 2, 5]);
    }

    #[test]
    fn slightly_tilted_single_column_keeps_its_order() {
        let boxes: Vec<BBox> = (0..10).map(|i| b(10. + i as f32, 26. * i as f32, 390.)).collect();
        assert_eq!(reading_order(&boxes), (0..10).collect::<Vec<_>>());
    }
}
