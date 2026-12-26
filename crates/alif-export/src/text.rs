use alif_core::{paragraphs, Page};

pub fn text(pages: &[Page]) -> String {
    pages.iter().map(page_text).collect::<Vec<_>>().join("\n\n") + "\n"
}

/// One paragraph a line. Verse halves are parted by stars, as is usual in plain text.
fn page_text(page: &Page) -> String {
    paragraphs(page).into_iter().map(|p| p.text.replace('\t', " *** ")).collect::<Vec<_>>().join("\n")
}
