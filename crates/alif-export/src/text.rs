use alif_core::{paragraphs, Page};
use anyhow::Result;
use std::path::Path;

pub fn write_text(pages: &[Page], path: &Path) -> Result<()> {
    std::fs::write(path, pages.iter().map(page_text).collect::<Vec<_>>().join("\n\n") + "\n")?;
    Ok(())
}

/// One paragraph a line. Verse halves are parted by stars, as is usual in plain text.
fn page_text(page: &Page) -> String {
    paragraphs(page).into_iter().map(|p| p.text.replace('\t', " *** ")).collect::<Vec<_>>().join("\n")
}
