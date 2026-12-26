//! Changes to the rows, columns and cells of a table.

use crate::bidi::is_rtl;
use crate::{BBox, Cell, Line, Role};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TableChange {
    /// Under the cell.
    AddRow,
    /// After the cell, in reading direction.
    AddColumn,
    RemoveRow,
    RemoveColumn,
    MergeNext,
    MergeBelow,
    /// Undoes a merge. The text stays in the first cell.
    Split,
}

type Cells = BTreeMap<(u16, u16), (Cell, Vec<Line>)>;

/// Whether a line stands in a table cell.
pub fn cell_of(line: &Line) -> Option<Cell> {
    line.cell.filter(|_| line.role == Role::Table)
}

/// How a table looks on its page.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Shape {
    /// The first column is on the right.
    pub rtl: bool,
    pub rows: u16,
    /// The part of the whole width that each column takes.
    pub widths: Vec<f32>,
}

pub fn shape(lines: &[Line], table: u16) -> Shape {
    let mine: Vec<(Cell, &Line)> =
        lines.iter().filter_map(|l| Some((cell_of(l)?, l))).filter(|(c, _)| c.table == table).collect();
    let (rows, cols) =
        mine.iter().fold((0, 0), |(r, c), (cell, _)| (r.max(cell.row + cell.rows), c.max(cell.col + cell.cols)));
    let mut widths = vec![0.0f32; cols as usize];
    for (cell, line) in mine.iter().filter(|(c, _)| c.cols == 1) {
        let w = &mut widths[cell.col as usize];
        *w = w.max(line.bbox.width());
    }
    let all: f32 = widths.iter().sum();
    let least = 0.5 / cols.max(1) as f32;
    widths.iter_mut().for_each(|w| *w = if all > 0.0 { (*w / all).max(least) } else { 1.0 });
    let all: f32 = widths.iter().sum();
    widths.iter_mut().for_each(|w| *w /= all);
    // The columns run from right to left if that is how the text stands on the page.
    let middle = |l: &Line| l.bbox.x0 + l.bbox.x1;
    let steps = mine.iter().zip(mine.iter().skip(1)).filter(|(a, b)| a.0.row == b.0.row && a.0.col < b.0.col);
    let leftwards: i32 =
        steps.map(|(a, b)| (middle(a.1) - middle(b.1)).partial_cmp(&0.0).map_or(0, |o| o as i32)).sum();
    let arabic = mine.iter().filter(|(_, l)| is_rtl(&l.text)).count() * 3 >= mine.len();
    Shape { rtl: leftwards > 0 || leftwards == 0 && arabic, rows, widths }
}

/// Makes a change at the cell of line `at`. Returns all lines of the page; new ones have no id, and the lines
/// of a removed row or column are missing. Returns `None` when there is nothing to change.
pub fn change_table(lines: &[Line], at: usize, change: TableChange) -> Option<Vec<Line>> {
    let cell = lines.get(at).and_then(cell_of)?;
    let mut cells = Cells::new();
    let is_mine = |l: &Line| cell_of(l).is_some_and(|c| c.table == cell.table);
    for line in lines.iter().filter(|l| is_mine(l)) {
        let c = cell_of(line)?;
        cells.entry((c.row, c.col)).or_insert((c, Vec::new())).1.push(line.clone());
    }
    let near = lines[at].bbox;
    let cells = match change {
        TableChange::AddRow => add_row(cells, cell, near),
        TableChange::RemoveRow => remove_row(cells, cell.row),
        TableChange::AddColumn => turn(add_row(turn(cells), turned(cell), near)),
        TableChange::RemoveColumn => turn(remove_row(turn(cells), cell.col)),
        TableChange::MergeNext => {
            let next = cells.values().map(|c| c.0).find(|c| touches(c, cell.row, cell.col + cell.cols))?;
            merge(cells, cell, next)
        }
        TableChange::MergeBelow => {
            let next = cells.values().map(|c| c.0).find(|c| touches(c, cell.row + cell.rows, cell.col))?;
            merge(cells, cell, next)
        }
        TableChange::Split if cell.rows * cell.cols > 1 => split(cells, cell, near),
        TableChange::Split => return None,
    };
    let first = lines.iter().position(is_mine)?;
    let mut out: Vec<Line> = lines[..first].to_vec();
    for (cell, lines) in cells.into_values() {
        out.extend(lines.into_iter().map(|l| Line { cell: Some(cell), ..l }));
    }
    out.extend(lines[first..].iter().filter(|l| !is_mine(l)).cloned());
    Some(out)
}

fn touches(c: &Cell, row: u16, col: u16) -> bool {
    (c.row..c.row + c.rows).contains(&row) && (c.col..c.col + c.cols).contains(&col)
}

fn blank(cell: Cell, near: BBox) -> (Cell, Vec<Line>) {
    let line = Line { role: Role::Table, cell: Some(cell), starts_paragraph: true, ..Line::new(near, "") };
    (cell, vec![line])
}

fn keyed(cells: impl IntoIterator<Item = (Cell, Vec<Line>)>) -> Cells {
    cells.into_iter().map(|c| ((c.0.row, c.0.col), c)).collect()
}

/// Columns are changed as the rows of the table turned on its side.
fn turned(c: Cell) -> Cell {
    Cell { row: c.col, col: c.row, rows: c.cols, cols: c.rows, ..c }
}

fn turn(cells: Cells) -> Cells {
    keyed(cells.into_values().map(|(c, lines)| (turned(c), lines)))
}

fn add_row(cells: Cells, after: Cell, near: BBox) -> Cells {
    let new = after.row + after.rows;
    let cols = cells.values().map(|(c, _)| c.col + c.cols).max().unwrap_or(0);
    let mut out = keyed(cells.into_values().map(|(mut c, lines)| {
        if c.row >= new {
            c.row += 1;
        } else if c.row + c.rows > new {
            c.rows += 1;
        }
        (c, lines)
    }));
    for col in 0..cols {
        if !out.values().any(|(c, _)| touches(c, new, col)) {
            out.insert((new, col), blank(Cell { row: new, col, rows: 1, cols: 1, ..after }, near));
        }
    }
    out
}

fn remove_row(cells: Cells, row: u16) -> Cells {
    keyed(cells.into_values().filter_map(|(mut c, lines)| {
        if c.row > row {
            c.row -= 1;
        } else if c.row + c.rows > row {
            c.rows -= 1;
        }
        (c.rows > 0).then_some((c, lines))
    }))
}

fn merge(cells: Cells, a: Cell, b: Cell) -> Cells {
    // Other merged cells that reach into the new one are taken in whole.
    let mut whole = around(a, b);
    loop {
        let inside = |c: &Cell| {
            c.row < whole.row + whole.rows
                && whole.row < c.row + c.rows
                && c.col < whole.col + whole.cols
                && whole.col < c.col + c.cols
        };
        let next = cells.values().map(|c| c.0).filter(inside).fold(whole, around);
        if next == whole {
            break;
        }
        whole = next;
    }
    let (inside, mut out): (Vec<_>, Vec<_>) = cells.into_values().partition(|(c, _)| touches(&whole, c.row, c.col));
    let mut lines: Vec<Line> = Vec::new();
    for (_, mut more) in inside {
        more[0].starts_paragraph = true;
        lines.extend(more);
    }
    let (full, empty): (Vec<Line>, Vec<Line>) = lines.into_iter().partition(|l| !l.text.trim().is_empty());
    out.push((whole, if full.is_empty() { empty.into_iter().take(1).collect() } else { full }));
    keyed(out)
}

fn around(a: Cell, b: Cell) -> Cell {
    let (row, col) = (a.row.min(b.row), a.col.min(b.col));
    let rows = (a.row + a.rows).max(b.row + b.rows) - row;
    let cols = (a.col + a.cols).max(b.col + b.cols) - col;
    Cell { row, col, rows, cols, ..a }
}

fn split(mut cells: Cells, cell: Cell, near: BBox) -> Cells {
    for row in cell.row..cell.row + cell.rows {
        for col in cell.col..cell.col + cell.cols {
            let one = Cell { row, col, rows: 1, cols: 1, ..cell };
            match cells.get_mut(&(row, col)) {
                Some(first) => first.0 = one,
                None => drop(cells.insert((row, col), blank(one, near))),
            }
        }
    }
    cells
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Text above and below a table of two rows and two columns.
    fn page() -> Vec<Line> {
        let line = |text: &str| Line::new(BBox::new(0., 0., 1., 1.), text);
        let cell = |row, col, text: &str| Line {
            role: Role::Table,
            cell: Some(Cell { table: 0, row, col, rows: 1, cols: 1 }),
            ..line(text)
        };
        vec![line("قبل"), cell(0, 0, "أ"), cell(0, 1, "ب"), cell(1, 0, "ج"), cell(1, 1, "د"), line("بعد")]
    }

    fn show(lines: &[Line]) -> String {
        let one = |l: &Line| match l.cell {
            Some(c) if c.rows * c.cols > 1 => format!("{}{}+{}x{}:{}", c.row, c.col, c.rows, c.cols, l.text),
            Some(c) => format!("{}{}:{}", c.row, c.col, l.text),
            None => l.text.clone(),
        };
        lines.iter().map(one).collect::<Vec<_>>().join(" ")
    }

    fn after(at: usize, changes: &[TableChange]) -> String {
        show(&changes.iter().fold(page(), |p, c| change_table(&p, at, *c).unwrap()))
    }

    #[test]
    fn rows_and_columns_are_added_and_removed() {
        use TableChange::*;
        assert_eq!(after(1, &[AddRow]), "قبل 00:أ 01:ب 10: 11: 20:ج 21:د بعد");
        assert_eq!(after(1, &[AddColumn]), "قبل 00:أ 01: 02:ب 10:ج 11: 12:د بعد");
        assert_eq!(after(3, &[RemoveRow]), "قبل 00:أ 01:ب بعد");
        assert_eq!(after(1, &[RemoveColumn]), "قبل 00:ب 10:د بعد");
        assert_eq!(after(1, &[RemoveRow, RemoveRow]), "قبل بعد");
    }

    #[test]
    fn cells_are_merged_and_split() {
        use TableChange::*;
        assert_eq!(after(1, &[MergeNext]), "قبل 00+1x2:أ 00+1x2:ب 10:ج 11:د بعد");
        assert_eq!(after(1, &[MergeNext, Split]), "قبل 00:أ 00:ب 01: 10:ج 11:د بعد");
        assert_eq!(after(1, &[MergeBelow, AddRow]), "قبل 00+2x1:أ 00+2x1:ج 01:ب 11:د 20: 21: بعد");
        // A row under the upper right cell makes the merged cell beside it longer.
        let merged = change_table(&page(), 1, MergeBelow).unwrap();
        assert_eq!(show(&change_table(&merged, 3, AddRow).unwrap()), "قبل 00+3x1:أ 00+3x1:ج 01:ب 11: 21:د بعد");
        // Merging with one of two cells beside a merged one takes both.
        assert_eq!(show(&change_table(&merged, 1, MergeNext).unwrap()).matches("2x2").count(), 4);
        assert!(change_table(&page(), 2, MergeNext).is_none());
        assert!(change_table(&page(), 0, AddRow).is_none());
        assert!(change_table(&page(), 1, Split).is_none());
    }
}
