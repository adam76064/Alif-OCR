//! Finds poetry: rows of two halves whose second halves rhyme.

use crate::bidi::is_rtl;
use crate::{BBox, Line, Role};
use std::collections::HashMap;

/// The first and second half of a verse, as places in the list of lines.
pub type Verse = (usize, usize);

/// The poems among `lines`, each from its first verse to its last. Two columns of ordinary text
/// look much the same, but their lines do not end in the same letter.
pub fn find_poems(lines: &[Line]) -> Vec<Vec<Verse>> {
    let could_be = |l: &Line| {
        matches!(l.role, Role::Body | Role::Verse | Role::Heading | Role::Caption | Role::Matn | Role::Sharh)
            && is_rtl(&l.text)
            && l.bbox.width() > 2.5 * l.bbox.height()
    };
    let ids: Vec<usize> = (0..lines.len()).filter(|&i| could_be(&lines[i])).collect();
    let mut verses: Vec<Verse> = ids
        .iter()
        .filter_map(|&r| {
            // Each half must be the nearest one on the other's side.
            let l = nearest(r, &ids, lines, true)?;
            (nearest(l, &ids, lines, false) == Some(r) && are_halves(&lines[r].bbox, &lines[l].bbox)).then_some((r, l))
        })
        .collect();
    verses.sort_by(|a, b| lines[a.0].bbox.center_y().total_cmp(&lines[b.0].bbox.center_y()));
    let mut poems: Vec<Vec<Verse>> = Vec::new();
    for v in verses {
        match poems.iter_mut().find(|p| follows(p[p.len() - 1], v, lines)) {
            Some(p) => p.push(v),
            None => poems.push(vec![v]),
        }
    }
    poems.retain(|p| {
        let seconds = || p.iter().map(|v| lines[v.1].text.as_str());
        are_short(p.iter().map(|v| lines[v.0].text.as_str()).chain(seconds())) && rhymes(seconds())
    });
    poems
}

/// The longest metres have about 28 letters in half a verse. Lines of prose columns have more.
fn are_short<'a>(halves: impl Iterator<Item = &'a str>) -> bool {
    let mut letters: Vec<usize> = halves.map(|t| letters(t).count()).collect();
    letters.sort_unstable();
    letters.get(letters.len() / 2).is_some_and(|&n| n <= 30) && letters.last().is_some_and(|&n| n <= 38)
}

/// Letters without tashkeel, stretching, digits and signs.
fn letters(text: &str) -> impl DoubleEndedIterator<Item = char> + '_ {
    text.chars().filter(|c| c.is_alphabetic() && *c != 'ـ' && !matches!(c, '\u{64B}'..='\u{65F}' | '\u{670}'))
}

fn same_row(a: &BBox, b: &BBox) -> bool {
    a.overlap_y(b) > 0.5 * a.height().min(b.height())
}

fn nearest(i: usize, ids: &[usize], lines: &[Line], to_left: bool) -> Option<usize> {
    let a = &lines[i].bbox;
    let away = |j: usize| {
        let b = &lines[j].bbox;
        if to_left {
            a.x0 - b.x1
        } else {
            b.x0 - a.x1
        }
    };
    ids.iter()
        .copied()
        .filter(|&j| j != i && same_row(a, &lines[j].bbox) && away(j) > -0.2 * a.height())
        .min_by(|&p, &q| away(p).total_cmp(&away(q)))
}

fn are_halves(right: &BBox, left: &BBox) -> bool {
    let (wide, narrow) = (right.width().max(left.width()), right.width().min(left.width()));
    narrow > 0.6 * wide && right.x0 - left.x1 < 0.7 * wide
}

/// Whether a verse is the next one of the same poem: just below, with its halves in the same places.
fn follows(a: Verse, b: Verse, lines: &[Line]) -> bool {
    let (ar, al, br, bl) = (&lines[a.0].bbox, &lines[a.1].bbox, &lines[b.0].bbox, &lines[b.1].bbox);
    let size = ar.height().max(br.height());
    let middle = |r: &BBox, l: &BBox| (r.x0 + l.x1) / 2.0;
    let down = br.center_y() - ar.center_y();
    if down < 0.4 * size || down > 3.0 * size || (middle(ar, al) - middle(br, bl)).abs() > size {
        return false;
    }
    let whole = ar.union(al).union(br).union(bl);
    // Nothing else may stand between them.
    !lines.iter().enumerate().any(|(i, l)| {
        ![a.0, a.1, b.0, b.1].contains(&i)
            && l.bbox.overlap_x(&whole) > size
            && l.bbox.center_y() > ar.center_y() + 0.3 * size
            && l.bbox.center_y() < br.center_y() - 0.3 * size
    })
}

/// Whether most verses end in one letter. Some of them may be misread.
fn rhymes<'a>(ends: impl Iterator<Item = &'a str>) -> bool {
    let ends: Vec<Vec<char>> = ends.map(last_letters).collect();
    let most = |back: usize| {
        let mut seen: HashMap<char, usize> = HashMap::new();
        for e in &ends {
            // A long vowel or ه may follow the letter that rhymes.
            let skip = if e.last().is_some_and(|c| "اويه".contains(*c)) { back } else { 0 };
            if let Some(c) = e.len().checked_sub(1 + skip).and_then(|i| e.get(i)) {
                *seen.entry(*c).or_default() += 1;
            }
        }
        seen.into_values().max().unwrap_or(0)
    };
    let enough = (ends.len() * 3).div_ceil(5).max(2);
    most(0).max(most(1)) >= enough
}

/// The end of a verse without tashkeel, note numbers and signs, and with one form for each letter.
fn last_letters(text: &str) -> Vec<char> {
    let mut out: Vec<char> = letters(text)
        .rev()
        .take(3)
        .map(|c| match c {
            'أ' | 'إ' | 'آ' | 'ٱ' => 'ا',
            'ى' | 'ئ' => 'ي',
            'ة' => 'ه',
            'ؤ' => 'و',
            c => c,
        })
        .collect();
    out.reverse();
    out
}

/// Pairs up lines the person marked as poetry: a line beside the one before it is a second half.
/// Lines are in reading order. Returns which of them start a verse.
pub fn verse_starts(lines: &[Line]) -> Vec<bool> {
    let mut second = false;
    (0..lines.len())
        .map(|i| {
            second = i > 0
                && !second
                && same_row(&lines[i - 1].bbox, &lines[i].bbox)
                && lines[i].bbox.x1 < lines[i - 1].bbox.x1;
            !second
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(first: f32, texts: &[(&str, &str)]) -> Vec<Line> {
        let half = |x: f32, k: usize, text: &str| {
            let y = first + 30.0 * k as f32;
            Line::new(BBox::new(x, y, x + 180.0, y + 20.0), text)
        };
        texts.iter().enumerate().flat_map(|(k, (a, b))| [half(220., k, a), half(0., k, b)]).collect()
    }

    const POEM: [(&str, &str); 3] =
        [("محبي قيامي", "سليما من القتل"), ("أرى من فرندي", "جودة الصقلِ١"), ("أمط عنك", "ولا أحد مثلي٣")];

    #[test]
    fn rhyming_rows_are_a_poem() {
        assert_eq!(find_poems(&rows(0., &POEM)), [[(0, 1), (2, 3), (4, 5)]]);
        assert_eq!(verse_starts(&rows(0., &POEM)), [true, false, true, false, true, false]);
    }

    #[test]
    fn two_columns_of_prose_are_not() {
        let prose = [("كان في قديم", "ثم إن الرجل"), ("الزمان رجل", "خرج من بيته"), ("يسكن قرية", "مسرعا نحو السوق")];
        assert!(find_poems(&rows(0., &prose)).is_empty());
        assert!(find_poems(&rows(0., &POEM[..1])).is_empty());
    }

    #[test]
    fn long_lines_are_not_verses() {
        let lines = [(
            "على أني أود أن أشير هنا إلى حقيقة ثابتة في تاريخ",
            "الإخراج الفني للمجلة في تلك الحقبة الفنان الراحل سعد",
        ); 3];
        assert!(find_poems(&rows(0., &lines)).is_empty());
    }

    #[test]
    fn a_heading_between_two_poems_parts_them() {
        let mut lines = rows(0., &POEM);
        lines.push(Line::new(BBox::new(100., 90., 300., 110.), "لقب على لقب"));
        lines.extend(rows(120., &[("لما نسبت", "إلى أدب"), ("سميت بالذهبي", "لا الذهب")]));
        let poems = find_poems(&lines);
        assert_eq!(poems.iter().map(Vec::len).collect::<Vec<_>>(), [3, 2]);
    }
}
