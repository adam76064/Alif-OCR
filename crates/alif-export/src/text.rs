use alif_core::{paragraphs, Cell, Page};

pub fn text(pages: &[Page]) -> String {
    pages.iter().map(page_text).collect::<Vec<_>>().join("\n\n") + "\n"
}

/// One paragraph a line. Verse halves are parted by stars, as is usual in plain text. A row of a table is one
/// line, with bars between its cells.
fn page_text(page: &Page) -> String {
    let mut out = String::new();
    let mut before: Option<Cell> = None;
    for p in paragraphs(page).into_iter().filter(|p| p.picture.is_none()) {
        let same_row = p.cell.zip(before).filter(|(a, b)| (a.table, a.row) == (b.table, b.row));
        out.push_str(match same_row {
            Some((a, b)) if a.col == b.col => " ",
            Some(_) => " | ",
            None if out.is_empty() => "",
            None => "\n",
        });
        out.push_str(&p.text.replace('\t', " *** "));
        before = p.cell;
    }
    out
}
