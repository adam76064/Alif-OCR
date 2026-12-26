//! Finds the rows, columns and cells of tables: from their printed lines, or else from the white
//! between the columns. The way merged cells are found, by the line missing between them, comes from
//! The_Arabic_OCR.

use crate::image_ops::percentile;
use alif_core::order::typical_height;
use alif_core::BBox;
use image::GrayImage;

/// The cells of a table. Columns are counted from the left.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Grid {
    pub bbox: BBox,
    pub rows: usize,
    pub cols: usize,
    pub cells: Vec<GridCell>,
    /// The printed lines across and down.
    rules: [Vec<Rule>; 2],
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct GridCell {
    pub bbox: BBox,
    pub row: usize,
    pub col: usize,
    pub rows: usize,
    pub cols: usize,
}

impl Grid {
    /// The cell that holds the middle of a box.
    pub fn cell_of(&self, b: &BBox) -> Option<&GridCell> {
        let (x, y) = ((b.x0 + b.x1) / 2.0, b.center_y());
        self.cells.iter().find(|c| c.bbox.x0 <= x && x < c.bbox.x1 && c.bbox.y0 <= y && y < c.bbox.y1)
    }
}

/// A straight printed line. `at` is its place across, between `first` and `last`, and `from` and `to`
/// are its ends.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Rule {
    at: f32,
    first: f32,
    last: f32,
    from: f32,
    to: f32,
}

/// Tables with printed lines around their cells. `size` is the height of a line of text.
pub(crate) fn ruled_grids(page: &GrayImage, size: f32) -> Vec<Grid> {
    let ink = ((percentile(page, 2.0) + percentile(page, 95.0)) / 2.0) as u8;
    let (w, h) = (page.width() as usize, page.height() as usize);
    let dark = without_blocks(page.as_raw().iter().map(|&p| p < ink).collect(), w, (0.4 * size) as usize);
    let across = rules(h, w, |y, x| dark[y * w + x], 3.0 * size, size);
    if across.len() < 2 {
        return Vec::new();
    }
    let down = rules(w, h, |x, y| dark[y * w + x], 1.2 * size, size);
    // Lines that touch belong to one table.
    let near = 0.5 * size;
    let touch = |a: &Rule, d: &Rule| {
        a.from - near <= d.at && d.at <= a.to + near && d.from - near <= a.at && a.at <= d.to + near
    };
    let mut left: Vec<usize> = (0..down.len()).collect();
    let mut seen = vec![false; across.len()];
    let mut grids = Vec::new();
    for first in 0..across.len() {
        if std::mem::replace(&mut seen[first], true) {
            continue;
        }
        let (mut a, mut d, mut next) = (vec![across[first]], Vec::new(), 0);
        while next < a.len() {
            let rule = a[next];
            next += 1;
            let (hit, rest): (Vec<usize>, Vec<usize>) = left.into_iter().partition(|&k| touch(&rule, &down[k]));
            left = rest;
            for &k in &hit {
                for i in 0..across.len() {
                    if !seen[i] && touch(&across[i], &down[k]) {
                        seen[i] = true;
                        a.push(across[i]);
                    }
                }
            }
            d.extend(hit.into_iter().map(|k| down[k]));
        }
        grids.extend(grid(&a, &d, size));
    }
    grids
}

/// Leaves out dark areas that hold a full square of this side, such as a coloured box. The lines of a table that
/// touches one would otherwise be taken for a part of it.
fn without_blocks(mut dark: Vec<bool>, w: usize, side: usize) -> Vec<bool> {
    if side < 2 || w < side {
        return dark;
    }
    // How many dark pixels end here, going right, in this many rows on end.
    let mut deep = vec![0usize; w];
    let mut corners = Vec::new();
    for y in 0..dark.len() / w {
        let mut run = 0;
        for x in 0..w {
            deep[x] = if dark[y * w + x] { deep[x] + 1 } else { 0 };
            run = if deep[x] >= side { run + 1 } else { 0 };
            if run >= side {
                corners.push((x, y));
            }
        }
    }
    // Each corner is the lower right one of a dark square.
    let mut left = vec![0usize; w + 1];
    let mut corners = corners.into_iter().rev().peekable();
    for y in (0..dark.len() / w).rev() {
        while let Some((x, _)) = corners.next_if(|c| c.1 == y) {
            left[x] = side;
        }
        let mut reach = 0;
        for x in (0..w).rev() {
            reach = if left[x] > 0 { side } else { reach.max(1) - 1 };
            if reach > 0 {
                dark[y * w + x] = false;
            }
            left[x] = left[x].max(1) - 1;
        }
    }
    dark
}

/// The lines among `rows` rows of `len` pixels that are at least `least` long and thinner than text.
fn rules(rows: usize, len: usize, dark: impl Fn(usize, usize) -> bool, least: f32, size: f32) -> Vec<Rule> {
    struct Open {
        first: usize,
        last: usize,
        from: usize,
        to: usize,
        sum: f64,
        count: f64,
    }
    const HOLE: usize = 3;
    // A slightly turned line shows as short runs on neighbouring rows, so runs may be shorter than the line.
    let run = (0.5 * least).max(1.2 * size) as usize;
    let (mut open, mut done): (Vec<Open>, Vec<Open>) = (Vec::new(), Vec::new());
    for row in 0..rows {
        let mut from = None;
        let mut last = 0;
        let mut runs = Vec::new();
        for x in 0..len {
            if dark(row, x) {
                if from.is_none() {
                    from = Some(x);
                }
                last = x;
            } else if from.is_some_and(|_| x - last > HOLE) {
                runs.extend(from.take().filter(|f| last - f >= run).map(|f| (f, last)));
            }
        }
        runs.extend(from.filter(|f| last - f >= run).map(|f| (f, last)));
        let (still, over): (Vec<Open>, Vec<Open>) = open.into_iter().partition(|o| row - o.last <= 2);
        done.extend(over);
        open = still;
        for (a, b) in runs {
            let mine = |o: &&mut Open| a <= o.to + 2 * HOLE && o.from <= b + 2 * HOLE;
            let (sum, count) = ((row * (b - a)) as f64, (b - a) as f64);
            match open.iter_mut().find(mine) {
                Some(o) => {
                    (o.last, o.from, o.to) = (row, o.from.min(a), o.to.max(b));
                    o.sum += sum;
                    o.count += count;
                }
                None => open.push(Open { first: row, last: row, from: a, to: b, sum, count }),
            }
        }
    }
    done.extend(open);
    done.into_iter()
        .filter(|o| (o.to - o.from) as f32 >= least)
        // The ink of a line is thin, whatever its slope.
        .filter(|o| o.count / ((o.to - o.from) as f64) < 0.35 * size as f64 && o.last - o.first < size as usize)
        .map(|o| Rule {
            at: (o.sum / o.count) as f32,
            first: o.first as f32,
            last: o.last as f32,
            from: o.from as f32,
            to: o.to as f32,
        })
        .collect()
}

fn grid(across: &[Rule], down: &[Rule], size: f32) -> Option<Grid> {
    let ends = |rules: &[Rule]| rules.iter().fold((f32::MAX, f32::MIN), |(a, b), r| (a.min(r.from), b.max(r.to)));
    let (x0, x1) = ends(across);
    let (y0, y1) = down
        .iter()
        .fold(across.iter().fold((f32::MAX, f32::MIN), |(a, b), r| (a.min(r.at), b.max(r.at))), |(a, b), r| {
            (a.min(r.from), b.max(r.to))
        });
    let ys = edges(across, (y0, y1), x1 - x0, size);
    let xs = edges(down, (x0, x1), y1 - y0, size);
    // Cells with no line between them are one.
    let drawn = |rules: &[Rule], at: f32, from: f32, to: f32| {
        let parts = rules.iter().filter(|r| (r.at - at).abs() < 0.5 * size);
        parts.map(|r| (r.to.min(to) - r.from.max(from)).max(0.0)).sum::<f32>() > 0.5 * (to - from)
    };
    // An underline inside a cell parts nothing.
    let inner = |edges: &[f32], rules: &[Rule], along: &[f32]| -> Vec<f32> {
        let used = |at: f32| along.windows(2).any(|s| drawn(rules, at, s[0], s[1]));
        let keep = |&(i, at): &(usize, &f32)| i == 0 || i == edges.len() - 1 || used(*at);
        edges.iter().enumerate().filter(keep).map(|(_, at)| *at).collect()
    };
    let (ys, xs) = (inner(&ys, across, &xs), inner(&xs, down, &ys));
    let (rows, cols) = (ys.len() - 1, xs.len() - 1);
    if cols < 2 {
        return None;
    }
    let mut group: Vec<usize> = (0..rows * cols).collect();
    let mut join = |a: usize, b: usize| {
        let (a, b) = (group[a], group[b]);
        group.iter_mut().filter(|g| **g == b).for_each(|g| *g = a);
    };
    for r in 0..rows {
        for c in 0..cols {
            if c + 1 < cols && !drawn(down, xs[c + 1], ys[r], ys[r + 1]) {
                join(r * cols + c, r * cols + c + 1);
            }
            if r + 1 < rows && !drawn(across, ys[r + 1], xs[c], xs[c + 1]) {
                join(r * cols + c, (r + 1) * cols + c);
            }
        }
    }
    let mut cells = Vec::new();
    for k in 0..rows * cols {
        let members: Vec<(usize, usize)> =
            (0..rows * cols).filter(|&i| group[i] == group[k]).map(|i| (i / cols, i % cols)).collect();
        let (r0, r1) = (members[0].0, members[members.len() - 1].0);
        let c0 = members.iter().map(|m| m.1).min().expect("a cell is in its own group");
        let c1 = members.iter().map(|m| m.1).max().expect("a cell is in its own group");
        let whole = (r1 - r0 + 1) * (c1 - c0 + 1) == members.len();
        let (row, col) = (k / cols, k % cols);
        if whole && (row, col) != (r0, c0) {
            continue;
        }
        let (rows, cols) = if whole { (r1 - r0 + 1, c1 - c0 + 1) } else { (1, 1) };
        cells.push(GridCell {
            bbox: BBox::new(xs[col], ys[row], xs[col + cols], ys[row + rows]),
            row,
            col,
            rows,
            cols,
        });
    }
    let bbox = BBox::new(xs[0], ys[0], xs[cols], ys[rows]);
    (cells.len() > 1).then(|| Grid { bbox, rows, cols, cells, rules: [across.to_vec(), down.to_vec()] })
}

/// Where the rows or columns of a table begin and end, also at a side that has no line.
fn edges(rules: &[Rule], (first, last): (f32, f32), length: f32, size: f32) -> Vec<f32> {
    let mut rules: Vec<&Rule> = rules.iter().collect();
    rules.sort_by(|a, b| a.at.total_cmp(&b.at));
    let mut out = vec![first];
    for near in rules.chunk_by(|a, b| b.at - a.at < 0.5 * size) {
        let drawn: f32 = near.iter().map(|r| r.to - r.from).sum();
        let at = near.iter().map(|r| r.at * (r.to - r.from)).sum::<f32>() / drawn;
        // Very short lines are strokes of big letters.
        if drawn > (0.1 * length).max(1.5 * size) && at - out[out.len() - 1] > 0.7 * size {
            out.push(at);
        }
    }
    if last - out[out.len() - 1] > 0.7 * size || out.len() == 1 {
        out.push(last);
    } else {
        *out.last_mut().expect("it has the first") = last;
    }
    out
}

/// Takes the printed lines of the tables out of the picture, so that they are not read as letters.
pub(crate) fn without_rules(page: &GrayImage, grids: &[Grid]) -> Option<GrayImage> {
    if grids.is_empty() {
        return None;
    }
    let ink = ((percentile(page, 2.0) + percentile(page, 95.0)) / 2.0) as u8;
    let paper = image::Luma([percentile(page, 95.0) as u8]);
    let mut out = page.clone();
    let (w, h) = page.dimensions();
    let mut wipe = |rules: &[Rule], down: bool| {
        let (len, breadth) = if down { (h, w) } else { (w, h) };
        let place = |along: u32, across: u32| if down { (across, along) } else { (along, across) };
        for rule in rules {
            // The soft edge of the line goes too.
            let (first, last) = ((rule.first as u32).saturating_sub(2), (rule.last as u32 + 2).min(breadth - 1));
            for along in rule.from as u32..=(rule.to as u32).min(len - 1) {
                let dark = |across: u32| {
                    let (x, y) = place(along, across);
                    page.get_pixel(x, y)[0] < ink
                };
                // Where a letter runs into the line, it stays.
                if !dark(first) && !dark(last) {
                    for across in first..=last {
                        let (x, y) = place(along, across);
                        out.put_pixel(x, y, paper);
                    }
                }
            }
        }
    };
    for grid in grids {
        wipe(&grid.rules[0], false);
        wipe(&grid.rules[1], true);
    }
    Some(out)
}

/// Cuts the lines of text that run over a printed line between two cells.
pub(crate) fn split_at_rules(boxes: Vec<BBox>, grids: &[Grid], size: f32) -> Vec<BBox> {
    let mut out = Vec::with_capacity(boxes.len());
    for b in boxes {
        let y = b.center_y();
        let mut cuts: Vec<f32> = grids
            .iter()
            .flat_map(|g| &g.cells)
            .filter(|c| c.bbox.y0 <= y && y < c.bbox.y1)
            .flat_map(|c| [c.bbox.x0, c.bbox.x1])
            .filter(|x| b.x0 < *x && *x < b.x1)
            .collect();
        cuts.sort_by(f32::total_cmp);
        cuts.dedup();
        let (space, mut from) = (0.12 * size, b.x0);
        for x in cuts {
            out.push(BBox::new(from, b.y0, x - space, b.y1));
            from = x + space;
        }
        out.push(BBox::new(from, b.y0, b.x1, b.y1));
        // What is left of a box that only reached a little over the line.
        out.retain(|p| *p == b || p.width() > 0.35 * size);
    }
    out
}

/// The cells of a table without printed lines, from where its text stands.
pub(crate) fn grid_from_text(lines: &[BBox]) -> Option<Grid> {
    let size = typical_height(lines);
    let bbox = lines.iter().copied().reduce(|a, b| a.union(&b))?;
    // The columns are what is left when lines that run over several of them are put aside.
    let columns = |skip: usize| {
        let mut wide: Vec<&BBox> = lines.iter().collect();
        wide.sort_by(|a, b| a.width().total_cmp(&b.width()));
        wide.truncate(lines.len() - skip);
        wide.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        let mut out: Vec<(f32, f32)> = Vec::new();
        for b in wide {
            match out.last_mut().filter(|c| b.x0 < c.1 + 0.5 * size) {
                Some(c) => c.1 = c.1.max(b.x1),
                None => out.push((b.x0, b.x1)),
            }
        }
        out
    };
    let columns = (0..=lines.len() / 5).map(columns).max_by_key(|c| c.len())?;
    let mut order: Vec<&BBox> = lines.iter().collect();
    order.sort_by(|a, b| a.center_y().total_cmp(&b.center_y()));
    let mut rows: Vec<(f32, f32)> = Vec::new();
    for b in order {
        match rows.last_mut().filter(|r| b.center_y() < r.1) {
            Some(r) => r.1 = r.1.max(b.center_y() + 0.3 * size),
            None => rows.push((b.center_y() - 0.5 * size, b.center_y() + 0.3 * size)),
        }
    }
    if columns.len() < 2 || rows.len() < 2 {
        return None;
    }
    // When some rows stand clearly further apart, only those start a new row: the others go on inside a cell.
    let steps: Vec<f32> = rows.windows(2).map(|r| r[1].0 - r[0].0).collect();
    let (least, most) = steps.iter().fold((f32::MAX, 0.0f32), |(a, b), s| (a.min(*s), b.max(*s)));
    let limit = if most > least + 0.5 * size { (least + most.min(least + 2.0 * size)) / 2.0 } else { 0.0 };
    let mut tops = vec![bbox.y0];
    tops.extend(rows.windows(2).zip(&steps).filter(|(_, s)| **s > limit).map(|(r, _)| (r[0].1 + r[1].0) / 2.0));
    tops.push(bbox.y1 + 1.0);
    let mut sides = vec![bbox.x0];
    sides.extend(columns.windows(2).map(|c| (c[0].1 + c[1].0) / 2.0));
    sides.push(bbox.x1 + 1.0);
    if tops.len() < 3 {
        return None;
    }
    let mut cells = Vec::new();
    for (row, y) in tops.windows(2).enumerate() {
        let mut col = 0;
        while col + 1 < sides.len() {
            let mut end = col + 1;
            let over = |x: f32| {
                lines.iter().any(|b| {
                    y[0] <= b.center_y() && b.center_y() < y[1] && b.x0 < x - 0.5 * size && b.x1 > x + 0.5 * size
                })
            };
            while end + 1 < sides.len() && over(sides[end]) {
                end += 1;
            }
            let bbox = BBox::new(sides[col], y[0], sides[end], y[1]);
            cells.push(GridCell { bbox, row, col, rows: 1, cols: end - col });
            col = end;
        }
    }
    Some(Grid { bbox, rows: tops.len() - 1, cols: sides.len() - 1, cells, rules: Default::default() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Luma;

    fn draw(page: &mut GrayImage, x0: u32, y0: u32, x1: u32, y1: u32) {
        (y0..=y1).for_each(|y| (x0..=x1).for_each(|x| page.put_pixel(x, y, Luma([0]))));
    }

    /// Three columns and three rows. The first row is one cell, and so are the lower two on the left.
    fn table() -> GrayImage {
        let mut page = GrayImage::from_pixel(400, 300, Luma([255]));
        for y in [50, 100, 200] {
            draw(&mut page, 50, y, 350, y + 1);
        }
        draw(&mut page, 150, 150, 350, 151);
        for x in [50, 350] {
            draw(&mut page, x, 50, x + 1, 200);
        }
        for x in [150, 250] {
            draw(&mut page, x, 100, x + 1, 200);
        }
        page
    }

    fn places(g: &Grid) -> Vec<(usize, usize, usize, usize)> {
        g.cells.iter().map(|c| (c.row, c.col, c.rows, c.cols)).collect()
    }

    #[test]
    fn merged_cells_are_found_by_the_missing_line() {
        let grids = ruled_grids(&table(), 20.0);
        assert_eq!(grids.len(), 1);
        let g = &grids[0];
        assert_eq!((g.rows, g.cols), (3, 3));
        assert_eq!(places(g), [(0, 0, 1, 3), (1, 0, 2, 1), (1, 1, 1, 1), (1, 2, 1, 1), (2, 1, 1, 1), (2, 2, 1, 1)]);
        let line = BBox::new(160., 110., 340., 130.);
        let cut = split_at_rules(vec![line, BBox::new(60., 60., 340., 80.)], &grids, 20.0);
        assert_eq!(cut.len(), 3);
        let clean = without_rules(&table(), &grids).unwrap();
        // Only the crossings may stay.
        assert!(clean.iter().filter(|p| **p == 0).count() < 150);
        assert_eq!(g.cell_of(&cut[1]).map(|c| (c.row, c.col)), Some((1, 2)));
    }

    #[test]
    fn a_dark_box_above_a_table_hides_none_of_its_lines() {
        let mut page = table();
        draw(&mut page, 50, 5, 351, 50);
        let grids = ruled_grids(&page, 20.0);
        assert_eq!(grids.len(), 1);
        assert_eq!(places(&grids[0]).len(), 6);
    }

    #[test]
    fn a_frame_or_an_underline_is_no_table() {
        let mut page = GrayImage::from_pixel(400, 300, Luma([255]));
        for y in [20, 280] {
            draw(&mut page, 20, y, 380, y + 1);
        }
        for x in [20, 380] {
            draw(&mut page, x, 20, x + 1, 280);
        }
        draw(&mut page, 100, 150, 200, 151);
        assert_eq!(ruled_grids(&page, 20.0), []);
    }

    #[test]
    fn columns_without_lines_are_found_by_the_white_between_them() {
        let cell = |x: f32, y: f32| BBox::new(x, y, x + 60., y + 20.);
        let mut lines: Vec<BBox> =
            [0., 30., 60.].iter().flat_map(|&y| [cell(0., y), cell(100., y), cell(200., y)]).collect();
        lines[8] = BBox::new(100., 60., 260., 80.); // the last row has one wide cell
        lines.remove(7);
        let g = grid_from_text(&lines).unwrap();
        assert_eq!((g.rows, g.cols), (3, 3));
        assert_eq!(places(&g)[6..], [(2, 0, 1, 1), (2, 1, 1, 2)]);
    }

    #[test]
    fn lines_close_together_are_one_cell() {
        let row = |y: f32| [BBox::new(0., y, 60., y + 20.), BBox::new(100., y, 160., y + 20.)];
        let lines: Vec<BBox> = [0., 24., 70., 94., 140.].into_iter().flat_map(row).collect();
        assert_eq!(grid_from_text(&lines).unwrap().rows, 3);
    }
}
