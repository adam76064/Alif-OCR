//! Puts what Google Lens and the built-in reader found together. Lens gives the text; where the built-in reader
//! saw something else, the word is marked for checking.

use crate::lens::LensLine;
use crate::page::Found;
use alif_core::bidi::is_rtl;
use alif_core::BBox;

pub(crate) fn combine(online: Vec<LensLine>, offline: Vec<Found>) -> Vec<Found> {
    let mut used = vec![false; offline.len()];
    let mut out = Vec::new();
    for line in online {
        let mut beside: Vec<usize> = (0..offline.len())
            .filter(|&i| {
                let (a, b) = (&line.bbox, &offline[i].bbox);
                a.overlap_y(b) > 0.5 * a.height().min(b.height()) && a.overlap_x(b) > 0.3 * a.width().min(b.width())
            })
            .collect();
        beside.iter().for_each(|&i| used[i] = true);
        beside.sort_by(|&a, &b| offline[b].bbox.x1.total_cmp(&offline[a].bbox.x1));
        let halves: Vec<&Found> = beside.iter().map(|&i| &offline[i]).collect();
        for (bbox, text) in part(&line, &halves) {
            let other: Vec<&str> = halves
                .iter()
                .filter(|h| h.bbox.overlap_x(&bbox) > 0.3 * h.bbox.width().min(bbox.width()))
                .flat_map(|h| h.text.split_whitespace())
                .collect();
            let (text, doubts) = compare(&text, &other);
            out.push(Found { bbox, text, confidence: 1.0, doubts });
        }
    }
    // Lens sometimes leaves out a line. Only clear ones are taken, as the rest are often stains.
    let missed = offline.into_iter().zip(used).filter(|(f, used)| !used && f.confidence > 0.8).map(|(mut f, _)| {
        f.doubts = (0..f.text.split_whitespace().count() as u32).collect();
        f
    });
    out.extend(missed);
    out
}

/// Lens reads the two halves of a verse, or lines of two columns, as one line. When the built-in reader found a
/// clear gap between them, the line is parted at the word where the second one begins.
/// `beside` runs from right to left.
fn part(line: &LensLine, beside: &[&Found]) -> Vec<(BBox, String)> {
    let whole = || vec![(line.bbox, line.text.clone())];
    let [right, left] = beside else { return whole() };
    if right.bbox.x0 - left.bbox.x1 < 0.1 * right.bbox.height() || !is_rtl(&line.text) {
        return whole();
    }
    let words: Vec<&str> = line.text.split_whitespace().collect();
    let first = right.text.split_whitespace().count();
    let a: Vec<String> = words.iter().map(|w| letters(w)).collect();
    let b: Vec<String> = right.text.split_whitespace().chain(left.text.split_whitespace()).map(letters).collect();
    let pairs: Vec<_> = common(&a, &b).into_iter().filter(|p| !a[p.0].is_empty()).collect();
    let before = pairs.iter().rev().find(|p| p.1 < first);
    let after = pairs.iter().find(|p| p.1 >= first);
    let (Some(before), Some(after)) = (before, after) else { return whole() };
    // Words only one reader saw stand between the last sure word on one side and the first on the other.
    let at = (after.0.saturating_sub(after.1 - first)).max(before.0 + 1);
    let b = &line.bbox;
    vec![
        (BBox::new(right.bbox.x0, b.y0, b.x1.max(right.bbox.x0), b.y1), words[..at].join(" ")),
        (BBox::new(b.x0.min(left.bbox.x1), b.y0, left.bbox.x1, b.y1), words[at..].join(" ")),
    ]
}

/// Returns the text of Lens and the words the other reader disagrees with. Lens often drops
/// tashkeel, so a word with the same letters is taken from whichever reader saw more of it.
fn compare(text: &str, other: &[&str]) -> (String, Vec<u32>) {
    let words: Vec<&str> = text.split_whitespace().collect();
    let a: Vec<String> = words.iter().map(|w| letters(w)).collect();
    let b: Vec<String> = other.iter().map(|w| letters(w)).collect();
    let mut partner = vec![None; words.len()];
    for (i, j) in common(&a, &b) {
        partner[i] = Some(j);
    }
    let mut doubts = Vec::new();
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    for (i, word) in words.iter().enumerate() {
        match partner[i] {
            Some(j) if !a[i].is_empty() => out.push(with_yeh(&with_marks(word, other[j]), other[j])),
            _ => {
                if !a[i].is_empty() {
                    doubts.push(i as u32);
                }
                out.push(word.to_string());
            }
        }
    }
    (out.join(" "), doubts)
}

fn is_mark(c: char) -> bool {
    matches!(c, '\u{64B}'..='\u{65F}' | '\u{670}')
}

/// Only what must agree between two readers: no tashkeel, stretching or punctuation, and one form
/// for digits and for the final yeh, which books print both ways.
fn letters(word: &str) -> String {
    let mut out: String = word
        .chars()
        .filter(|c| c.is_alphanumeric() && *c != 'ـ' && !is_mark(*c))
        .map(|c| match c {
            '٠'..='٩' => char::from(b'0' + (c as u32 - '٠' as u32) as u8),
            c => c,
        })
        .collect();
    if out.ends_with('ى') {
        out.pop();
        out.push('ي');
    }
    out
}

/// `word` with the tashkeel of `other` when `other` has more. Both have the same letters.
fn with_marks(word: &str, other: &str) -> String {
    let count = |w: &str| w.chars().filter(|c| is_mark(*c)).count();
    if count(other) <= count(word) {
        return word.to_owned();
    }
    let is_letter = |c: char| c.is_alphanumeric() && !is_mark(c) && c != 'ـ';
    // The marks that follow each letter of the other word.
    let mut marks: Vec<String> = Vec::new();
    for c in other.chars() {
        if is_letter(c) {
            marks.push(String::new());
        } else if let (true, Some(last)) = (is_mark(c), marks.last_mut()) {
            last.push(c);
        }
    }
    let mut marks = marks.into_iter();
    let mut out = String::new();
    for c in word.chars().filter(|c| !is_mark(*c)) {
        out.push(c);
        if is_letter(c) {
            out.push_str(&marks.next().unwrap_or_default());
        }
    }
    out
}

/// Lens writes a final ى as ي. The built-in reader keeps what is printed, so it decides.
fn with_yeh(word: &str, other: &str) -> String {
    let last = |w: &str| w.char_indices().filter(|(_, c)| c.is_alphabetic() && !is_mark(*c)).next_back();
    match (last(word), last(other)) {
        (Some((at, 'ي')), Some((_, 'ى'))) => format!("{}ى{}", &word[..at], &word[at + 'ي'.len_utf8()..]),
        _ => word.to_owned(),
    }
}

/// The longest run of equal items in both lists, in order, as pairs of places.
fn common(a: &[String], b: &[String]) -> Vec<(usize, usize)> {
    let mut best = vec![vec![0u32; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            best[i][j] = if a[i] == b[j] { best[i + 1][j + 1] + 1 } else { best[i + 1][j].max(best[i][j + 1]) };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            out.push((i, j));
            (i, j) = (i + 1, j + 1);
        } else if best[i + 1][j] >= best[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn different_words_are_doubtful_and_tashkeel_is_kept() {
        let other = ["قَالَ", "الشاعز", "فى", "٣", "الكِتَابِ."];
        let (text, doubts) = compare("قال الشاعر في، 3 «الكتاب»", &other);
        assert_eq!(text, "قَالَ الشاعر فى، 3 «الكِتَابِ»");
        assert_eq!(doubts, [1]);
    }

    #[test]
    fn a_line_lens_left_out_is_added_for_checking() {
        let found = |y: f32, text: &str, confidence| Found {
            bbox: BBox::new(0., y, 100., y + 20.),
            text: text.into(),
            confidence,
            doubts: vec![],
        };
        let lens = vec![LensLine { bbox: BBox::new(2., 1., 98., 19.), text: "سطر أول".into() }];
        let out = combine(lens, vec![found(0., "سطر أول", 0.99), found(30., "سطر ثان", 0.95), found(60., "لل", 0.4)]);
        assert_eq!(out.len(), 2);
        assert_eq!((out[0].doubts.len(), out[1].text.as_str(), &out[1].doubts[..]), (0, "سطر ثان", &[0u32, 1][..]));
    }

    #[test]
    fn a_verse_read_as_one_line_is_parted() {
        let found = |x: f32, text: &str| Found {
            bbox: BBox::new(x, 0., x + 180., 20.),
            text: text.into(),
            confidence: 0.99,
            doubts: vec![],
        };
        let lens = LensLine {
            bbox: BBox::new(2., 1., 398., 19.), text: "أرى من فرندي قطعة وجودة ضرب الهام".into()
        };
        let out = combine(vec![lens], vec![found(0., "وحوده ضرب الهام"), found(220., "أرى من فرندي قطعة")]);
        let got: Vec<_> = out.iter().map(|f| (f.text.as_str(), f.bbox.x0, f.bbox.x1, f.doubts.len())).collect();
        assert_eq!(got, [("أرى من فرندي قطعة", 220., 398., 0), ("وجودة ضرب الهام", 2., 180., 1)]);
    }
}
