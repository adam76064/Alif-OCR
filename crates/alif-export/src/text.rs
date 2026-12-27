use alif_core::flow::{plain, Block, Flow, Inline, List};

/// One paragraph a line. Verse halves are parted by stars, as is usual in plain text. A row of a table is one
/// line, with bars between its cells. The notes of a page, or of the whole book, stand under its text.
pub fn text(flow: Flow, by_pages: bool) -> String {
    let parts: Vec<Vec<Block>> =
        if by_pages { flow.by_pages().into_iter().map(|p| p.1).collect() } else { vec![flow.content] };
    parts.iter().map(|blocks| part(blocks)).collect::<Vec<_>>().join("\n\n") + "\n"
}

fn part(blocks: &[Block]) -> String {
    let mut notes = Vec::new();
    let mut lines = Vec::new();
    // The place in the numbered list, if in one.
    let mut count = 0;
    for block in blocks {
        let number = matches!(block, Block::Paragraph { attrs, .. } if attrs.list == Some(List::Number));
        count = if number { count + 1 } else { 0 };
        match block {
            Block::Paragraph { attrs, content } => {
                let sign = match attrs.list {
                    Some(List::Bullet) => "• ".into(),
                    Some(List::Number) => format!("{count}. "),
                    None => String::new(),
                };
                lines.push(sign + &line(content, &mut notes));
            }
            Block::Verse { content, .. } => {
                let halves: Vec<String> = content.iter().map(|h| line(&h.content, &mut notes)).collect();
                lines.push(halves.join(" *** "));
            }
            Block::Table { content, .. } => {
                for row in content {
                    let mut cells = Vec::new();
                    for cell in &row.content {
                        let inside = cell.content.iter().map(|b| match b {
                            Block::Paragraph { content, .. } => line(content, &mut notes),
                            _ => String::new(),
                        });
                        cells.push(inside.collect::<Vec<_>>().join(" "));
                    }
                    lines.push(cells.join(" | "));
                }
            }
            Block::PageBreak => lines.push(String::new()),
            Block::Picture { .. } => {}
        }
    }
    if !notes.is_empty() {
        lines.push(String::new());
        lines.append(&mut notes);
    }
    lines.join("\n")
}

fn line(content: &[Inline], notes: &mut Vec<String>) -> String {
    let mut out = String::new();
    for inline in content {
        match inline {
            Inline::Note { attrs, content } => {
                let mark = attrs.mark.clone().unwrap_or_else(|| format!("({})", notes.len() + 1));
                out.push_str(&mark);
                notes.push(format!("{mark} {}", plain(content).replace('\n', " ")));
            }
            other => out.push_str(&plain(std::slice::from_ref(other)).replace('\n', " ")),
        }
    }
    out.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docx::tests::{page, table_page};
    use alif_core::flow::build;
    use alif_core::Role;

    #[test]
    fn notes_verses_and_tables_can_be_told_apart() {
        let verse =
            page(&[(Role::Verse, true, "صدر"), (Role::Verse, false, "عجز (١)"), (Role::Footnote, true, "(١) حاشية")]);
        let flow = build([(1, &verse), (2, &table_page())]);
        let table = "قبل\nالعنوان\nيمين | يسار فقرة ثانية\n";
        assert_eq!(text(flow.clone(), true), format!("صدر *** عجز (1)\n\n(1) حاشية\n\n{table}\n"));
        assert!(text(flow, false).ends_with("\n\n(1) حاشية\n"));
    }
}
