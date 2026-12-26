//! The words inside a digital PDF. They are exact in most files, but in some Arabic ones letters are missing,
//! doubled or in the wrong order. So they are only used to settle what was read from the picture, and only
//! where most of them agree with it.

use crate::combine::{common, letters, with_marks};
use alif_core::project::PrintedWord;
use alif_core::Line;

/// The part of the words that must agree with what was read before the others are believed too.
const AGREE: f32 = 0.93;
/// Fewer words than this prove nothing.
const ENOUGH: usize = 10;

/// Settles the words of a page's lines with those inside the file.
pub fn settle(lines: &mut [Line], printed: &[PrintedWord]) {
    if printed.is_empty() {
        return;
    }
    let mut read: Vec<Vec<Read>> = lines.iter().map(|l| match_words(l, printed)).collect();
    // Arabic and other letters often come from different fonts, of which only one is good.
    let good = [false, true].map(|arabic| {
        let all = printed.iter().filter(|p| !letters(&p.text).is_empty() && is_arabic(&p.text) == arabic).count();
        let same = read.iter().flatten().filter(|r| r.exact.is_some_and(|p| is_arabic(&p.text) == arabic)).count();
        all >= ENOUGH && same as f32 >= AGREE * all as f32
    });
    let believed = |p: &PrintedWord| good[is_arabic(&p.text) as usize];
    for (line, words) in lines.iter_mut().zip(&mut read) {
        let mut doubts = line.doubts.clone();
        for (k, word) in words.iter_mut().enumerate() {
            let doubtful = doubts.contains(&(k as u32));
            let settled = match (word.exact, word.close) {
                (Some(p), _) => {
                    if believed(p) {
                        word.take_marks(p);
                    }
                    true
                }
                // A word that was read well may show what the file has wrong, so it stays.
                (None, Some(p)) => (doubtful || !is_arabic(&p.text)) && believed(p) && word.take_letters(p),
                _ => false,
            };
            if settled {
                doubts.retain(|d| *d != k as u32);
            }
        }
        if !words.is_empty() && words.iter().all(|w| w.exact.is_some()) {
            line.confidence = 1.0;
        }
        let text = words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
        if !words.is_empty() && text != line.text {
            line.text.clone_from(&text);
            line.ocr_text = text;
        }
        line.doubts = doubts;
    }
}

/// A word read from the picture, with its partner in the file.
struct Read<'a> {
    text: String,
    /// Has the same letters, if perhaps in another order.
    exact: Option<&'a PrintedWord>,
    /// Has nearly the same letters.
    close: Option<&'a PrintedWord>,
}

impl Read<'_> {
    /// Takes the tashkeel, or the punctuation of a word that is not Arabic, from a word with the same letters.
    /// Punctuation around an Arabic word stays as read, because files often have it on the wrong side.
    fn take_marks(&mut self, p: &PrintedWord) {
        let plain = |c: char| c.is_alphanumeric() || c.is_ascii_punctuation() || "‘’“”…–—«»".contains(c);
        if letters(&self.text) != letters(&p.text) {
            return;
        }
        if is_arabic(&p.text) {
            self.text = with_marks(&self.text, &p.text);
        } else if p.text.chars().count() >= self.text.chars().count() && p.text.chars().all(plain) {
            self.text.clone_from(&p.text);
        }
    }

    /// Takes the letters of a word that is a little different. Returns `false` if it cannot be trusted.
    fn take_letters(&mut self, p: &PrintedWord) -> bool {
        let edge = |c: char| !c.is_alphanumeric();
        let (read, inside) = (self.text.trim_matches(edge), p.text.trim_matches(edge));
        // Files often lack a letter of لا.
        if [read, inside].iter().any(|w| w.is_empty() || w.contains(edge) || w.contains("لا")) {
            return false;
        }
        self.text = self.text.replacen(read, inside, 1);
        true
    }
}

fn match_words<'a>(line: &Line, printed: &'a [PrintedWord]) -> Vec<Read<'a>> {
    let b = &line.bbox;
    let inside = |p: &&PrintedWord| {
        let (x, y) = ((p.bbox.x0 + p.bbox.x1) / 2.0, (p.bbox.y0 + p.bbox.y1) / 2.0);
        (b.x0..=b.x1).contains(&x) && (b.y0..=b.y1).contains(&y)
    };
    let mut left: Vec<(String, &PrintedWord)> =
        printed.iter().filter(inside).map(|p| (letters(&p.text), p)).filter(|(l, _)| !l.is_empty()).collect();
    let mut words: Vec<Read> =
        line.text.split_whitespace().map(|w| Read { text: w.into(), exact: None, close: None }).collect();
    for same in [|a: &str, b: &str| a == b, same_letters] {
        for word in words.iter_mut().filter(|w| w.exact.is_none()) {
            let read = letters(&word.text);
            if let Some(at) = left.iter().position(|(l, _)| same(l, &read)) {
                word.exact = Some(left.remove(at).1);
            }
        }
    }
    for word in words.iter_mut().filter(|w| w.exact.is_none()) {
        let read = letters(&word.text);
        let likeness = |l: &str| (100.0 * alike(l, &read)) as u32;
        if let Some(at) = (0..left.len()).max_by_key(|&k| likeness(&left[k].0)).filter(|&k| likeness(&left[k].0) >= 70)
        {
            word.close = Some(left.remove(at).1);
        }
    }
    words
}

/// Files often have the letters of one shape, such as لا, the wrong way round.
fn same_letters(a: &str, b: &str) -> bool {
    let sorted = |w: &str| {
        let mut c: Vec<char> = w.chars().collect();
        c.sort_unstable();
        c
    };
    sorted(a) == sorted(b)
}

/// From 0 to 1, by the letters two words share in order.
fn alike(a: &str, b: &str) -> f32 {
    let split = |w: &str| w.chars().map(String::from).collect::<Vec<_>>();
    let (a, b) = (split(a), split(b));
    2.0 * common(&a, &b).len() as f32 / (a.len() + b.len()).max(1) as f32
}

fn is_arabic(word: &str) -> bool {
    word.chars().any(|c| c.is_alphabetic() && alif_core::bidi::is_rtl(&c.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alif_core::BBox;

    fn page(read: &str, inside: &str) -> Line {
        let bbox = BBox::new(0., 0., 100., 20.);
        let printed: Vec<_> =
            inside.split(' ').map(|w| PrintedWord { text: w.into(), bbox: BBox::new(10., 5., 20., 15.) }).collect();
        let mut line = Line { doubts: vec![0, 1, 2], confidence: 0.5, ..Line::new(bbox, read) };
        settle(std::slice::from_mut(&mut line), &printed);
        line
    }

    const FILE: &str =
        "one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen";

    #[test]
    fn a_misread_word_is_taken_from_a_good_file() {
        let line = page(&FILE.replace("three", "\"threc,").replace("four", "fuor"), FILE);
        assert_eq!(line.text, FILE.replace("three", "\"three,").replace("four", "fuor"));
        assert_eq!((line.doubts, line.confidence), (vec![], 0.5));
    }

    #[test]
    fn a_garbled_file_changes_nothing() {
        let read = "قال الرئيس أنا آسف يا سيدي لأنني لم أحضر معي الأدلة إلى المحكمة";
        let line = page(read, "قال الرئيس أأان أسف يا س يدي لأأنين لم أأحضر معااي الأدةل إاىل احملمكة");
        assert_eq!(line.text, read);
        assert_eq!((line.doubts, line.confidence), (vec![2], 0.5));
    }

    #[test]
    fn letters_in_the_wrong_order_stay_as_read() {
        let read = "أوضح محافظ البنك المركزي يوم الثلاثاء أن مصر تجري محادثات مع الصندوق";
        assert_eq!(page(read, &read.replace("الثلاثاء", "الثالثاء")).text, read);
    }
}
