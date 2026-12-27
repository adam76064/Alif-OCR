//! Puts what a service (Google Lens or an AI) and the built-in reader found together. ScreenAI counts
//! as a service here. The service gives the text; where the built-in reader saw something else, the word is marked for checking.

use crate::lens::OnlineLine;
use crate::page::Found;
use crate::tables::Grid;
use crate::words::{spread, Span};
use alif_core::bidi::is_rtl;
use alif_core::spelling::{arabic_word, Guess, Speller};
use alif_core::BBox;

pub(crate) fn combine(online: Vec<OnlineLine>, offline: Vec<Found>, grids: &[Grid], speller: &Speller) -> Vec<Found> {
    let mut used = vec![false; offline.len()];
    let mut out = Vec::new();
    for line in online {
        let beside = beside(&line.bbox, &offline);
        beside.iter().for_each(|&i| used[i] = true);
        let halves: Vec<&Found> = beside.iter().map(|&i| &offline[i]).collect();
        let parts = part(&line, &halves);
        let cell = |h: &Found| grids.iter().find_map(|g| g.cell_of(&h.bbox));
        if parts.len() == 1 && halves.windows(2).any(|h| cell(h[0]) != cell(h[1])) {
            // The words of several cells cannot be told apart, so the built-in reader's stay.
            out.extend(halves.into_iter().cloned());
            continue;
        }
        for (bbox, text) in parts {
            let beside = || halves.iter().filter(|h| h.bbox.overlap_x(&bbox) > 0.3 * h.bbox.width().min(bbox.width()));
            let other: Vec<&str> = beside().flat_map(|h| h.text.split_whitespace()).collect();
            let known: Vec<&Guess> = beside().flat_map(|h| &h.guesses).collect();
            let places: Vec<Option<Span>> = beside()
                .flat_map(|h| {
                    let count = h.text.split_whitespace().count();
                    let known = h.words.len() == count;
                    (0..count).map(move |k| known.then(|| h.words[k]))
                })
                .collect();
            let words: Vec<&str> = text.split_whitespace().collect();
            let known_places: Vec<Option<Span>> =
                pair(&words, &other).into_iter().map(|j| j.and_then(|j| places[j])).collect();
            let words = spread(&words, &known_places, (bbox.x0, bbox.x1), is_rtl(&text));
            let (text, doubts, guesses) = compare(&text, &other, &known, speller);
            out.push(Found { bbox, text, confidence: 1.0, doubts, guesses, words, role: line.role });
        }
    }
    // Lens sometimes leaves out a line. Only clear ones are taken, as the rest are often stains. A number that
    // stands alone, such as «- ٣ -», is easily left out and hard to be sure of.
    let number = |t: &str| t.chars().any(char::is_numeric) && !t.chars().any(char::is_alphabetic);
    let clear = |f: &Found| f.confidence > if number(&f.text) { 0.5 } else { 0.8 };
    let missed = offline.into_iter().zip(used).filter(|(f, used)| !used && clear(f)).map(|(mut f, _)| {
        f.doubts = (0..f.text.split_whitespace().count() as u32).collect();
        f
    });
    out.extend(missed);
    out
}

/// The lines of the built-in reader in the same place as a line of a service, from right to left.
pub(crate) fn beside(line: &BBox, offline: &[Found]) -> Vec<usize> {
    let mut beside: Vec<usize> = (0..offline.len())
        .filter(|&i| {
            let b = &offline[i].bbox;
            line.overlap_y(b) > 0.5 * line.height().min(b.height())
                && line.overlap_x(b) > 0.3 * line.width().min(b.width())
        })
        .collect();
    beside.sort_by(|&a, &b| offline[b].bbox.x1.total_cmp(&offline[a].bbox.x1));
    beside
}

/// Lens reads the two halves of a verse, lines of two columns, or a row of a table as one line. When the
/// built-in reader found clear gaps, the line is parted at the words where the next piece begins.
/// `beside` runs from right to left.
fn part(line: &OnlineLine, beside: &[&Found]) -> Vec<(BBox, String)> {
    let whole = || vec![(line.bbox, line.text.clone())];
    let near = |p: &[&Found]| p[0].bbox.x0 - p[1].bbox.x1 < 0.1 * p[0].bbox.height();
    if beside.len() < 2 || beside.windows(2).any(near) {
        return whole();
    }
    let mut beside = beside.to_vec();
    if !is_rtl(&line.text) {
        beside.reverse();
    }
    let words: Vec<&str> = line.text.split_whitespace().collect();
    let a: Vec<String> = words.iter().map(|w| letters(w)).collect();
    let b: Vec<String> = beside.iter().flat_map(|h| h.text.split_whitespace()).map(letters).collect();
    let pairs: Vec<_> = common(&a, &b).into_iter().filter(|p| !a[p.0].is_empty()).collect();
    let (mut cuts, mut first) = (vec![0], 0);
    for piece in &beside[..beside.len() - 1] {
        first += piece.text.split_whitespace().count();
        let before = pairs.iter().rev().find(|p| p.1 < first);
        let after = pairs.iter().find(|p| p.1 >= first);
        let (Some(before), Some(after)) = (before, after) else { return whole() };
        // Words only one reader saw stand between the last sure word on one side and the first on the other.
        cuts.push((after.0.saturating_sub(after.1 - first)).max(before.0 + 1));
    }
    cuts.push(words.len());
    if cuts.windows(2).any(|c| c[0] >= c[1]) {
        return whole();
    }
    let piece = |(k, cut): (usize, &[usize])| {
        let (all, mut b) = (&line.bbox, beside[k].bbox);
        (b.y0, b.y1) = (all.y0, all.y1);
        // The outer pieces reach as far as the line.
        if beside.iter().all(|o| o.bbox.x1 <= b.x1) {
            b.x1 = all.x1.max(b.x0);
        }
        if beside.iter().all(|o| o.bbox.x0 >= b.x0) {
            b.x0 = all.x0.min(b.x1);
        }
        (b, words[cut[0]..cut[1]].join(" "))
    };
    cuts.windows(2).enumerate().map(piece).collect()
}

/// The word of the other reader that each word stands beside, if one does.
fn pair(words: &[&str], other: &[&str]) -> Vec<Option<usize>> {
    let (a, b): (Vec<String>, Vec<String>) =
        (words.iter().map(|w| letters(w)).collect(), other.iter().map(|w| letters(w)).collect());
    let mut out = vec![None; a.len()];
    let (mut i, mut j) = (0, 0);
    for (next_i, next_j) in common(&a, &b).into_iter().chain([(a.len(), b.len())]) {
        if next_i - i == next_j - j {
            (i..next_i).zip(j..next_j).for_each(|(i, j)| out[i] = Some(j));
        }
        if next_i < a.len() {
            out[next_i] = Some(next_j);
        }
        (i, j) = (next_i + 1, next_j + 1);
    }
    out
}

/// Returns the text of the service, the words the other reader disagrees with, and what it saw instead.
/// Lens often drops tashkeel, so a word with the same letters is taken from whichever reader saw more of
/// it. A word that was the other reader's second choice is not in doubt.
fn compare(text: &str, other: &[&str], known: &[&Guess], speller: &Speller) -> (String, Vec<u32>, Vec<Guess>) {
    let words: Vec<&str> = text.split_whitespace().collect();
    let a: Vec<String> = words.iter().map(|w| letters(w)).collect();
    let b: Vec<String> = other.iter().map(|w| letters(w)).collect();
    let mut partner = vec![None; words.len()];
    // Words that stand in the same place between two that agree.
    let mut beside = vec![None; words.len()];
    let (mut i, mut j) = (0, 0);
    for (next_i, next_j) in common(&a, &b).into_iter().chain([(a.len(), b.len())]) {
        if next_i - i == next_j - j {
            (i..next_i).zip(j..next_j).for_each(|(i, j)| beside[i] = Some(j));
        }
        if next_i < a.len() {
            partner[next_i] = Some(next_j);
        }
        (i, j) = (next_i + 1, next_j + 1);
    }
    let (mut doubts, mut guesses) = (Vec::new(), Vec::new());
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    for (i, word) in words.iter().enumerate() {
        if let Some(j) = partner[i].filter(|_| !a[i].is_empty()) {
            out.push(with_yeh(&with_marks(word, other[j]), other[j]));
            continue;
        }
        out.push(word.to_string());
        if a[i].is_empty() {
            continue;
        }
        let seen = beside[i].and_then(|j| arabic_word(other[j]));
        let choices = seen.and_then(|seen| known.iter().find(|g| g.word == seen)).map(|g| &g.instead[..]);
        if choices.is_some_and(|c| c.iter().any(|c| letters(c) == a[i])) {
            continue;
        }
        doubts.push(i as u32);
        if let (Some(word), Some(seen)) = (arabic_word(word), seen) {
            let mut instead: Vec<String> =
                Some(seen).filter(|w| speller.knows(w)).map(str::to_owned).into_iter().collect();
            instead.extend(choices.into_iter().flatten().cloned());
            guesses.push(Guess { word: word.into(), instead });
        }
    }
    (out.join(" "), doubts, guesses)
}

fn is_mark(c: char) -> bool {
    matches!(c, '\u{64B}'..='\u{65F}' | '\u{670}')
}

/// Only what must agree between two readers: no tashkeel, stretching or punctuation, and one form
/// for digits and for the final yeh, which books print both ways.
pub(crate) fn letters(word: &str) -> String {
    let mut out: String = word
        .chars()
        .filter(|c| c.is_alphanumeric() && *c != 'ـ' && !is_mark(*c))
        .map(|c| match c {
            '٠'..='٩' => char::from(b'0' + (c as u32 - '٠' as u32) as u8),
            '۰'..='۹' => char::from(b'0' + (c as u32 - '۰' as u32) as u8),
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
pub(crate) fn with_marks(word: &str, other: &str) -> String {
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
pub(crate) fn common(a: &[String], b: &[String]) -> Vec<(usize, usize)> {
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

    fn speller(words: &[&str]) -> Speller {
        Speller::new("SET UTF-8\n", &format!("{}\n{}\n", words.len(), words.join("\n"))).unwrap()
    }

    #[test]
    fn different_words_are_doubtful_and_tashkeel_is_kept() {
        let other = ["قَالَ", "الشاعز", "فى", "٣", "الكِتَابِ."];
        let (text, doubts, guesses) = compare("قال الشاعر في، 3 «الكتاب»", &other, &[], &speller(&["الشاعز"]));
        assert_eq!(text, "قَالَ الشاعر فى، 3 «الكِتَابِ»");
        assert_eq!(doubts, [1]);
        assert_eq!(guesses, [Guess { word: "الشاعر".into(), instead: vec!["الشاعز".into()] }]);
        // Not a word, but the other reader's second choice settles it.
        let known =
            Guess { word: "الشاعز".into(), instead: vec!["الشاعل".into(), "الشَاعر".into()] };
        let (_, doubts, guesses) = compare("قال الشاعر", &["قال", "الشاعز"], &[&known], &speller(&[]));
        assert_eq!((doubts, guesses), (vec![], vec![]));
    }

    #[test]
    fn a_line_lens_left_out_is_added_for_checking() {
        let found = |y: f32, text: &str, confidence| Found {
            bbox: BBox::new(0., y, 100., y + 20.),
            text: text.into(),
            confidence,
            doubts: vec![],
            guesses: vec![],
            words: vec![],
            role: None,
        };
        let lens = vec![OnlineLine { bbox: BBox::new(2., 1., 98., 19.), text: "سطر أول".into(), role: None }];
        let out = combine(
            lens,
            vec![found(0., "سطر أول", 0.99), found(30., "سطر ثان", 0.95), found(60., "لل", 0.4)],
            &[],
            &speller(&[]),
        );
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
            guesses: vec![],
            words: vec![],
            role: None,
        };
        let lens = OnlineLine {
            bbox: BBox::new(2., 1., 398., 19.),
            text: "أرى من فرندي قطعة وجودة ضرب الهام".into(),
            role: None,
        };
        let out = combine(
            vec![lens],
            vec![found(0., "وحوده ضرب الهام"), found(220., "أرى من فرندي قطعة")],
            &[],
            &speller(&[]),
        );
        let got: Vec<_> = out.iter().map(|f| (f.text.as_str(), f.bbox.x0, f.bbox.x1, f.doubts.len())).collect();
        assert_eq!(got, [("أرى من فرندي قطعة", 220., 398., 0), ("وجودة ضرب الهام", 2., 180., 1)]);
    }

    #[test]
    fn a_table_row_read_as_one_line_is_parted() {
        let found = |x: f32, text: &str| Found {
            bbox: BBox::new(x, 0., x + 80., 20.),
            text: text.into(),
            confidence: 0.99,
            doubts: vec![],
            guesses: vec![],
            words: vec![],
            role: None,
        };
        let cells = vec![found(200., "القاهرة"), found(100., "٦٠٦ كم"), found(0., "أحمد حسن")];
        let line = |text: &str| vec![OnlineLine { bbox: BBox::new(0., 0., 280., 20.), text: text.into(), role: None }];
        let out = combine(line("القاهرة 606 كم احمد حسن"), cells, &[], &speller(&[]));
        assert_eq!(out.iter().map(|f| f.text.as_str()).collect::<Vec<_>>(), ["القاهرة", "606 كم", "احمد حسن"]);
    }
}
