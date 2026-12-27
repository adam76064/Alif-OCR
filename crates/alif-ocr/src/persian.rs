//! Persian, read by two readers. The Arabic one is good at whole words but does not know پ چ ژ گ well. A smaller one
//! knows these, and drops the half spaces that the first one takes for spaces.

use crate::reader::Reading;
use crate::words::Span;
use alif_core::spelling::is_mark;
use similar::{capture_diff_slices, Algorithm, DiffOp};

const HALF_SPACE: char = '\u{200c}';
/// Letters that join the next one, so that only a half space can stand between them inside a word.
const JOINING: &str = "بپتثجچحخسشصضطظعغفقکگلمنهی";
/// Endings written after a half space.
const ENDINGS: [&str; 7] = ["ها", "های", "هایی", "هایش", "هایم", "هایشان", "ای"];

/// The words of the line with the letters and half spaces of `other`.
pub fn mix(line: Reading, other: &Reading) -> Reading {
    // A line full of tashkeel is Arabic, such as a verse of the Quran.
    let marks = line.text.chars().filter(|c| is_mark(*c)).count();
    if marks * 4 > line.text.chars().count() {
        return line;
    }
    let mut letters: Vec<(char, f32)> = line.text.chars().map(persian).zip(line.sure.iter().copied()).collect();
    // The slanted stroke of a گ can look like a fatha.
    for i in (1..letters.len()).rev() {
        if letters[i].0 == '\u{64e}' && letters[i - 1].0 == 'ک' {
            letters[i - 1].0 = 'گ';
            letters.remove(i);
        }
    }
    let seen: Vec<char> = letters.iter().map(|l| l.0).collect();
    let other: Vec<(char, f32)> = other.text.chars().map(persian).zip(other.sure.iter().copied()).collect();
    let others: Vec<char> = other.iter().map(|l| l.0).collect();
    let mut out: Vec<(char, f32)> = Vec::with_capacity(letters.len());
    for op in capture_diff_slices(Algorithm::Myers, &seen, &others) {
        let own = &letters[op.old_range()];
        let new = &other[op.new_range()];
        let better = matches!(op, DiffOp::Replace { .. })
            && new.iter().any(|l| "پچژگ".contains(l.0))
            && own.len().abs_diff(new.len()) <= 1;
        if better {
            out.extend(new);
        } else if matches!(op, DiffOp::Delete { .. }) && own.len() == 1 && own[0].0 == ' ' && joins(&out) {
            out.push((HALF_SPACE, own[0].1));
        } else {
            out.extend(own);
        }
    }
    let out = with_half_spaces(out);
    let words = join_spans(&seen, &out, line.words);
    Reading { text: out.iter().map(|l| l.0).collect(), sure: out.iter().map(|l| l.1).collect(), words, ..line }
}

fn joins(text: &[(char, f32)]) -> bool {
    text.last().is_some_and(|l| JOINING.contains(l.0))
}

fn persian(c: char) -> char {
    match c {
        'ك' => 'ک',
        'ي' | 'ى' => 'ی',
        '٠'..='٩' => char::from_u32(c as u32 - '٠' as u32 + '۰' as u32).unwrap_or(c),
        c => c,
    }
}

/// Puts half spaces where Persian always has them: after می and نمی, and before the ending of the plural.
fn with_half_spaces(text: Vec<(char, f32)>) -> Vec<(char, f32)> {
    let words: Vec<&[(char, f32)]> = text.split(|l| l.0 == ' ').collect();
    let mut out: Vec<(char, f32)> = Vec::with_capacity(text.len() + 4);
    for (i, word) in words.iter().enumerate() {
        let plain = |w: &[(char, f32)]| w.iter().map(|l| l.0).filter(|c| c.is_alphabetic()).collect::<String>();
        if i > 0 {
            let before = plain(words[i - 1]);
            let whole = words[i - 1].last().is_some_and(|l| l.0.is_alphabetic());
            let verb = matches!(&before[..], "می" | "نمی") && word.first().is_some_and(|l| l.0.is_alphabetic());
            let word = plain(word);
            let ending = ENDINGS.contains(&&word[..]) && (word != "ای" || before.ends_with('ه'));
            out.push((if whole && (verb || ending) && joins(&out) { HALF_SPACE } else { ' ' }, 1.0));
        }
        // «بچهها» is «بچه‌ها» without its half space.
        let at = word.windows(3).position(|w| w[0].0 == 'ه' && w[1].0 == 'ه' && w[2].0 == 'ا').filter(|at| *at > 0);
        let (start, end) = word.split_at(at.map_or(0, |at| at + 1));
        out.extend(start);
        if at.is_some() {
            out.push((HALF_SPACE, 1.0));
        }
        out.extend(end);
    }
    out
}

/// The places of the words, after some of them became one.
fn join_spans(before: &[char], after: &[(char, f32)], spans: Vec<Span>) -> Vec<Span> {
    let count = |c: &mut dyn Iterator<Item = char>| c.collect::<String>().split_whitespace().count();
    let (old, new) = (count(&mut before.iter().copied()), count(&mut after.iter().map(|l| l.0)));
    if old == new || spans.len() != old {
        return spans;
    }
    // Every word takes as many of the old ones as it has half spaces that were spaces.
    let old: Vec<String> = before.iter().collect::<String>().split_whitespace().map(str::to_owned).collect();
    let text: String = after.iter().map(|l| l.0).collect();
    let mut left = old.iter().zip(spans);
    let mut out = Vec::with_capacity(new);
    for word in text.split_whitespace() {
        let size = word.chars().filter(|c| *c != HALF_SPACE).count();
        let mut taken = 0;
        let mut span: Option<Span> = None;
        while taken + 1 < size || span.is_none() {
            let Some((part, (a, b))) = left.next() else { break };
            taken += part.chars().filter(|c| *c != HALF_SPACE).count();
            span = Some(span.map_or((a, b), |s| (s.0.min(a), s.1.max(b))));
        }
        out.extend(span);
    }
    // Better no places than wrong ones.
    if out.len() == new && left.next().is_none() {
        out
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(text: &str) -> Reading {
        let words = text.split_whitespace().enumerate().map(|(i, _)| (i as f32, i as f32 + 0.9)).collect();
        Reading { text: text.into(), sure: vec![0.95; text.chars().count()], words, ..Reading::default() }
    }

    fn mixed(line: &str, other: &str) -> Reading {
        let out = mix(reading(line), &reading(other));
        assert_eq!(out.text.chars().count(), out.sure.len());
        assert_eq!(out.words.len(), out.text.split_whitespace().count());
        out
    }

    #[test]
    fn letters_come_from_the_reader_that_knows_them() {
        assert_eq!(mixed("يدر بزرك كفت", "پدر بزرگ گفت").text, "پدر بزرگ گفت");
        assert_eq!(mixed("سخن مى كَويند", "سخن می گویند").text, "سخن می‌گویند");
        assert_eq!(mixed("سال ١٣٤٥", "سال ۱۳۴۵").text, "سال ۱۳۴۵");
    }

    #[test]
    fn half_spaces_join_words_and_their_places() {
        let out = mixed("زبان هاى ايران", "زبانهای ایران");
        assert_eq!(out.text, "زبان‌های ایران");
        assert_eq!(out.words, [(0.0, 1.9), (2.0, 2.9)]);
        assert_eq!(mixed("بچهها با", "بچهها با").text, "بچه‌ها با");
        assert_eq!(mixed("خانه اى بزرگ", "خانه ای بزرگ").text, "خانه‌ای بزرگ");
        assert_eq!(mixed("اى پدر", "ای پدر").text, "ای پدر");
    }

    #[test]
    fn verses_stay_arabic() {
        let verse = "إِنَّ اللَّهَ عَلَى كُلِّ شَيْءٍ";
        assert_eq!(mix(reading(verse), &reading("ان الله علی کل شیء")).text, verse);
    }
}
