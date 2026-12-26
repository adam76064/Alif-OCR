//! Tells whether a word is Arabic, with the Ayaspell dictionary. It only ever suggests: books are full of
//! names and old words that no dictionary has.

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// What a word that is in doubt may be instead, the likeliest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Guess {
    /// The word as it stands in the line, without the punctuation around it.
    pub word: String,
    pub instead: Vec<String>,
}

pub struct Speller {
    words: spellbook::Dictionary,
}

impl Speller {
    /// `folder` holds `ar.aff` and `ar.dic`.
    pub fn load(folder: &Path) -> Result<Self> {
        let read = |name: &str| {
            let path = folder.join(name);
            std::fs::read_to_string(&path).with_context(|| format!("cannot read {}", path.display()))
        };
        Self::new(&read("ar.aff")?, &read("ar.dic")?)
    }

    /// From the text of a Hunspell dictionary.
    pub fn new(aff: &str, dic: &str) -> Result<Self> {
        let words =
            spellbook::Dictionary::new(aff, dic).map_err(|e| anyhow!("the spelling dictionary is broken: {e}"))?;
        Ok(Self { words })
    }

    /// Whether the dictionary has the word, with or without tashkeel. Books often leave out a hamza, and
    /// Egyptian ones print a final yeh without its dots, so these ways of writing count too.
    pub fn knows(&self, word: &str) -> bool {
        let letters: Vec<char> = word.chars().filter(|&c| !is_mark(c)).collect();
        letters.is_empty() || self.has(&letters) || self.has_another_way(letters)
    }

    /// Whether the dictionary has just these letters.
    pub fn has_exactly(&self, word: &str) -> bool {
        self.words.check(word)
    }

    fn has(&self, letters: &[char]) -> bool {
        self.words.check(&letters.iter().collect::<String>())
    }

    fn has_another_way(&self, mut letters: Vec<char>) -> bool {
        let last = letters.len() - 1;
        let end = match letters[last] {
            'ى' => Some('ي'),
            'ي' => Some('ى'),
            'ه' => Some('ة'),
            _ => None,
        };
        if let Some(end) = end {
            let before = std::mem::replace(&mut letters[last], end);
            if self.has(&letters) {
                return true;
            }
            letters[last] = before;
            if self.with_another_hamza(&mut letters) {
                return true;
            }
            letters[last] = end;
        }
        self.with_another_hamza(&mut letters)
    }

    /// Tries the other forms of the hamza at one place at a time.
    fn with_another_hamza(&self, letters: &mut [char]) -> bool {
        (0..letters.len()).any(|i| {
            let before = letters[i];
            let others = match before {
                'ا' => "أإآ",
                'أ' | 'إ' | 'آ' => "اأإآ",
                'ئ' | 'ؤ' | 'ء' => "ئؤء",
                'ي' => "ئ",
                _ => "",
            };
            let found = others.chars().any(|c| {
                letters[i] = c;
                self.has(letters)
            });
            letters[i] = before;
            found
        })
    }
}

/// Tashkeel and stretching.
pub fn is_mark(c: char) -> bool {
    matches!(c, '\u{640}' | '\u{64B}'..='\u{65F}' | '\u{670}')
}

pub fn is_letter(c: char) -> bool {
    ('\u{621}'..='\u{64A}').contains(&c) && c != '\u{640}' || c == '\u{671}'
}

/// A word without the punctuation around it, if the rest is only Arabic letters.
pub fn arabic_word(word: &str) -> Option<&str> {
    let start = word.find(is_letter)?;
    let end =
        word.rfind(|c| is_letter(c) || is_mark(c)).map(|i| i + word[i..].chars().next().map_or(0, char::len_utf8))?;
    let core = word.get(start..end)?;
    core.chars().all(|c| is_letter(c) || is_mark(c)).then_some(core)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_is_known_in_the_ways_books_write_it() {
        let speller = Speller::new("SET UTF-8\n", "5\nفي\nأفاق\nصيانة\nإجراء\nرئيس\n").unwrap();
        for word in ["في", "فِي", "فى", "افاق", "صيانه", "اجراء", "رييس", ""] {
            assert!(speller.knows(word), "{word}");
        }
        for word in ["ألفاق", "ى", "صيابة"] {
            assert!(!speller.knows(word), "{word}");
        }
    }

    #[test]
    fn only_arabic_words_are_looked_at() {
        assert_eq!(arabic_word("«الكتابُ»،"), Some("الكتابُ"));
        assert_eq!(arabic_word("(1)"), None);
        assert_eq!(arabic_word("ص٥م"), None);
        assert_eq!(arabic_word("word"), None);
    }
}
