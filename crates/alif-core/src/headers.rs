//! Tells the running header of a book from titles that only look like one.

use crate::{Line, Page, Role};

/// The header lines that belong to the text, with the kind they should have. A running header
/// comes back on other pages or stands beside a page number; anything else would be missed if it
/// were left out of the Word file.
pub fn titles_among_headers(pages: &[Page]) -> Vec<(i64, Role)> {
    let rows: Vec<(usize, Vec<&Line>)> =
        pages.iter().enumerate().flat_map(|(n, p)| rows(p).into_iter().map(move |r| (n, r))).collect();
    let names: Vec<String> = rows.iter().map(|(_, r)| r.iter().flat_map(|l| letters(&l.text)).collect()).collect();
    let mut out = Vec::new();
    for (i, (page, row)) in rows.iter().enumerate() {
        let numbered = row.iter().any(|l| l.text.chars().any(char::is_numeric));
        let repeated = || (0..rows.len()).any(|j| rows[j].0 != *page && alike(&names[i], &names[j]));
        if names[i].chars().count() < 2 || numbered || repeated() {
            continue;
        }
        let title = row.len() == 1 && row[0].text.split_whitespace().count() <= 10;
        out.extend(row.iter().map(|l| (l.id, if title { Role::Heading } else { Role::Body })));
    }
    out
}

fn rows(page: &Page) -> Vec<Vec<&Line>> {
    let mut rows: Vec<Vec<&Line>> = Vec::new();
    for l in page.lines.iter().filter(|l| l.role == Role::Header) {
        let beside = |r: &&mut Vec<&Line>| {
            let b = &r[0].bbox;
            b.overlap_y(&l.bbox) > 0.5 * b.height().min(l.bbox.height())
        };
        match rows.iter_mut().find(beside) {
            Some(row) => row.push(l),
            None => rows.push(vec![l]),
        }
    }
    rows
}

fn letters(text: &str) -> impl Iterator<Item = char> + '_ {
    text.chars().filter(|c| c.is_alphabetic() && *c != 'ـ' && !matches!(c, '\u{64B}'..='\u{65F}' | '\u{670}'))
}

/// Whether two names are the same but for a few misread letters.
fn alike(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let long = a.len().max(b.len());
    if a.len().abs_diff(b.len()) * 4 > long {
        return false;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let change = corner + usize::from(x != y);
            corner = row[j + 1];
            row[j + 1] = change.min(corner + 1).min(row[j] + 1);
        }
    }
    row[b.len()] * 4 <= long
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BBox;

    fn page(headers: &[(i64, f32, f32, &str)]) -> Page {
        let line = |&(id, x, y, text): &(i64, f32, f32, &str)| Line {
            id,
            role: Role::Header,
            ..Line::new(BBox::new(x, y, x + 80., y + 20.), text)
        };
        Page { index: 0, width: 400, height: 600, lines: headers.iter().map(line).collect() }
    }

    #[test]
    fn only_titles_that_do_not_come_back_are_text() {
        let pages = [
            page(&[(1, 200., 0., "الفصل الرابع")]),
            page(&[(2, 200., 0., "الشصل الرابع"), (3, 200., 60., "أمثلة من السنة:")]),
            page(&[(4, 200., 0., "الجزء الثاني عشر"), (5, 0., 2., "٥٧")]),
            page(&[(6, 300., 0., "الأصل"), (7, 0., 0., "الترجمة")]),
            page(&[(8, 0., 0., ")")]),
        ];
        assert_eq!(titles_among_headers(&pages), [(3, Role::Heading), (6, Role::Body), (7, Role::Body)]);
    }
}
