//! Finds text in lines the way Arabic readers expect: tashkeel and forms of a letter can be passed over.

use crate::places::places;
use crate::spelling::is_mark;
use crate::Line;
use serde::Deserialize;
use std::ops::Range;

#[derive(Debug, Clone, Deserialize)]
pub struct Search {
    pub text: String,
    /// Pass over tashkeel and stretching.
    pub marks: bool,
    /// Take أ إ آ ا, ى ي and ة ه for the same.
    pub forms: bool,
    /// Only whole words.
    pub whole: bool,
}

impl Search {
    /// The places where the text is found, in bytes.
    pub fn find(&self, text: &str) -> Vec<Range<usize>> {
        let wanted: Vec<char> = self.plain(self.text.trim()).into_iter().map(|c| c.0).collect();
        let here = self.plain(text);
        if wanted.is_empty() {
            return Vec::new();
        }
        let letter = |i: Option<usize>| i.and_then(|i| here.get(i)).is_some_and(|c| c.0.is_alphanumeric());
        let mut out = Vec::new();
        let mut i = 0;
        while i + wanted.len() <= here.len() {
            let end = i + wanted.len();
            let same = here[i..end].iter().zip(&wanted).all(|(a, b)| a.0 == *b);
            if same && !(self.whole && (letter(i.checked_sub(1)) || letter(Some(end)))) {
                out.push(here[i].1.start..here[end - 1].1.end);
                i = end;
            } else {
                i += 1;
            }
        }
        out
    }

    /// The characters that count, with their places. Marks belong to the letter before them.
    fn plain(&self, text: &str) -> Vec<(char, Range<usize>)> {
        let mut out: Vec<(char, Range<usize>)> = Vec::new();
        for (at, c) in text.char_indices() {
            let place = at..at + c.len_utf8();
            if self.marks && is_mark(c) {
                if let Some(last) = out.last_mut() {
                    last.1.end = place.end;
                }
                continue;
            }
            let c = match c {
                c if c.is_whitespace() => ' ',
                'أ' | 'إ' | 'آ' | 'ٱ' if self.forms => 'ا',
                'ى' if self.forms => 'ي',
                'ة' if self.forms => 'ه',
                c => c.to_lowercase().next().unwrap_or(c),
            };
            if c == ' ' && out.last().is_some_and(|l| l.0 == ' ') {
                continue;
            }
            out.push((c, place));
        }
        out
    }

    /// Puts `to` in the place of some of the finds in a line, counted from 0, and returns how many there were.
    pub fn replace(&self, line: &mut Line, which: &[usize], to: &str) -> usize {
        let found: Vec<Range<usize>> =
            self.find(&line.text).into_iter().enumerate().filter(|(i, _)| which.contains(i)).map(|(_, r)| r).collect();
        let touched = |r: &Range<usize>| found.iter().any(|f| f.start < r.end && r.start < f.end);
        let words: Vec<u32> = places(line)
            .iter()
            .enumerate()
            .filter(|(_, p)| p.as_ref().is_some_and(touched))
            .map(|(k, _)| k as u32)
            .collect();
        for r in found.iter().rev() {
            line.text.replace_range(r.clone(), to);
        }
        // What the person put there is not in doubt.
        line.settle(&words);
        found.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BBox;

    fn search(text: &str) -> Search {
        Search { text: text.into(), marks: true, forms: true, whole: true }
    }

    #[test]
    fn words_are_found_whatever_their_marks_and_forms() {
        let text = "إلى مكةَ، ومكه ثم مَكَّة";
        let found = |s: Search| s.find(text).into_iter().map(|r| text[r].to_owned()).collect::<Vec<_>>();
        assert_eq!(found(search("مكة")), ["مكةَ", "مَكَّة"]);
        assert_eq!(found(Search { whole: false, ..search(" مكه ") }), ["مكةَ", "مكه", "مَكَّة"]);
        assert_eq!(found(Search { marks: false, ..search("مَكَّة") }), ["مَكَّة"]);
        assert_eq!(found(Search { forms: false, ..search("مكه") }), [""; 0]);
        assert_eq!(found(search("الي  مكة")), ["إلى مكةَ"]);
        assert_eq!(found(search("  ")), [""; 0]);
    }

    #[test]
    fn replacing_settles_the_doubt() {
        let mut line =
            Line { doubts: vec![1, 2], ..Line::new(BBox::new(0., 0., 1., 1.), "قال الشاعز الشاعز") };
        assert_eq!(search("الشاعز").replace(&mut line, &[1], "الشاعر"), 1);
        assert_eq!((line.text.as_str(), &line.doubts[..], line.reviewed), ("قال الشاعز الشاعر", &[1][..], false));
        assert_eq!(search("الشاعز").replace(&mut line, &[0], ""), 1);
        assert!(line.reviewed);
    }
}
