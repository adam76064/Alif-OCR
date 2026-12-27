//! Follows the words an engine read into the text as it is now.

use crate::spelling::{arabic_word, is_mark};
use crate::Line;
use std::ops::Range;

/// Where each word of `ocr_text` stands in the text now, in bytes. Words that were changed have no place.
pub fn places(line: &Line) -> Vec<Option<Range<usize>>> {
    // Tashkeel the app added does not make it another word.
    let bare = |w: &str| if line.vowelled { w.chars().filter(|&c| !is_mark(c)).collect() } else { w.to_owned() };
    let now: Vec<Range<usize>> = words(&line.text).collect();
    let mut from = 0;
    let mut place = |word: &str| {
        let at = (from..now.len()).find(|&k| bare(&line.text[now[k].clone()]) == bare(word))?;
        from = at + 1;
        Some(now[at].clone())
    };
    words(&line.ocr_text).map(|w| place(&line.ocr_text[w])).collect()
}

/// The words of a text, in bytes.
pub fn words(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    let start = text.as_ptr() as usize;
    text.split_whitespace().map(move |w| {
        let at = w.as_ptr() as usize - start;
        at..at + w.len()
    })
}

/// A doubtful word somewhere in a book.
#[derive(Debug, Clone, PartialEq)]
pub struct Doubtful {
    /// Counted in `ocr_text`.
    pub word: u32,
    /// The word in the text now, without the punctuation around it.
    pub at: Range<usize>,
}

/// The doubtful words of a line that nobody has reviewed yet.
pub fn doubtful(line: &Line) -> Vec<Doubtful> {
    if line.reviewed {
        return Vec::new();
    }
    let places = places(line);
    let at = |&word: &u32| {
        let whole = places.get(word as usize)?.clone()?;
        let text = &line.text[whole.clone()];
        let inner = core_of(text);
        let skip = whole.start + inner.as_ptr() as usize - text.as_ptr() as usize;
        Some(Doubtful { word, at: skip..skip + inner.len() })
    };
    line.doubts.iter().filter_map(at).collect()
}

/// A word without the punctuation around it.
pub fn core_of(word: &str) -> &str {
    let edge = |c: char| !c.is_alphanumeric() && !is_mark(c);
    match arabic_word(word) {
        Some(core) => core,
        None if word.trim_matches(edge).is_empty() => word,
        None => word.trim_matches(edge),
    }
}

/// Puts `to` in the place of some doubtful words of a line and settles them.
pub fn put_right(line: &mut Line, words: &[u32], to: &str) {
    let mut found = doubtful(line);
    found.retain(|d| words.contains(&d.word));
    for d in found.iter().rev() {
        line.text.replace_range(d.at.clone(), to);
    }
    line.settle(&found.iter().map(|d| d.word).collect::<Vec<_>>());
}

/// Takes the doubt off words that the person's own dictionary has. Tells whether there were any.
pub fn know(line: &mut Line, is_known: impl Fn(&str) -> bool) -> bool {
    let known: Vec<u32> =
        doubtful(line).into_iter().filter(|d| is_known(&line.text[d.at.clone()])).map(|d| d.word).collect();
    let before = line.doubts.len();
    line.doubts.retain(|d| !known.contains(d));
    line.doubts.len() < before
}

/// What must be the same for two words to count as one in the person's own dictionary: all but tashkeel.
pub fn bare(word: &str) -> String {
    core_of(word).chars().filter(|&c| !is_mark(c)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BBox;

    fn line(text: &str, doubts: &[u32]) -> Line {
        Line { doubts: doubts.to_vec(), ..Line::new(BBox::new(0., 0., 1., 1.), text) }
    }

    #[test]
    fn doubtful_words_are_found_after_the_text_changed() {
        let mut l = line("قال «الشاعز» في الشاعز ثم", &[1, 3, 4]);
        l.text = "وقال أيضا «الشاعز» في الشاعز".into();
        let found: Vec<(u32, &str)> = doubtful(&l).iter().map(|d| (d.word, &l.text[d.at.clone()])).collect();
        assert_eq!(found, [(1, "الشاعز"), (3, "الشاعز")]);
        put_right(&mut l, &[1, 3], "الشاعر");
        assert_eq!((l.text.as_str(), &l.doubts[..], l.reviewed), ("وقال أيضا «الشاعر» في الشاعر", &[4][..], false));
    }

    #[test]
    fn own_words_are_no_longer_in_doubt() {
        let mut l = line("زار فرنديّ، البلد", &[1, 2]);
        assert!(know(&mut l, |w| bare(w) == "فرندي"));
        assert_eq!((&l.doubts[..], l.reviewed), (&[2][..], false));
        assert!(!know(&mut l, |_| false));
    }
}
