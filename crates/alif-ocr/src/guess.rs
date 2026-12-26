//! The other words a reader may have seen in the picture of a word, taken from the scores it gave to every
//! letter and kept only when they are in the dictionary.

use alif_core::bidi::logical_with_places;
use alif_core::spelling::{is_mark, Speller};
use std::collections::HashMap;

/// How many beginnings are followed at the same time.
const WIDTH: usize = 48;
/// Letters less likely than this at a step are not tried.
const LEAST: f32 = 1e-5;
const MOST: usize = 4;

pub(crate) struct Others {
    pub words: Vec<String>,
    /// How likely the first of them is, where the likeliest row of letters counts as 1.
    pub chance: f32,
}

/// `scores` holds the logarithms of the chances of each class at every step of the word, blanks first.
/// `letter` gives the letter of a class, or nothing when it has no place inside an Arabic word.
pub(crate) fn other_words(
    scores: &[f32],
    classes: usize,
    letter: &dyn Fn(usize) -> Option<char>,
    word: &str,
    speller: &Speller,
) -> Others {
    let bare = |w: &str| w.chars().filter(|&c| !is_mark(c)).collect::<String>();
    // The same letters may come with different tashkeel; the likeliest stands for all.
    let mut seen = vec![bare(word)];
    let mut found: Vec<(String, String)> = Vec::new();
    let mut chance = 0.0;
    for (visual, p) in beginnings(scores, classes, letter) {
        let visual: Vec<char> = visual.into_iter().filter_map(letter).collect();
        let word: String = logical_with_places(&visual).into_iter().map(|p| p.0).collect();
        let letters = bare(&word);
        if letters.is_empty() || seen.contains(&letters) || !speller.knows(&letters) {
            continue;
        }
        let plain = plain(&letters);
        // Of two ways to write a hamza, the less likely one must at least be in the dictionary itself.
        let doubled = found.iter().any(|f| f.1 == plain) && !speller.has_exactly(&letters);
        seen.push(letters);
        if doubled {
            continue;
        }
        if found.is_empty() {
            chance = p;
        }
        found.push((word, plain));
        if found.len() == MOST {
            break;
        }
    }
    Others { words: found.into_iter().map(|f| f.0).collect(), chance }
}

fn plain(letters: &str) -> String {
    letters.replace(['أ', 'إ', 'آ'], "ا").replace('ى', "ي")
}

/// The likeliest rows of classes, best first, each with the logarithm of its chance.
fn beginnings(scores: &[f32], classes: usize, letter: &dyn Fn(usize) -> Option<char>) -> Vec<(Vec<usize>, f32)> {
    // For each row: its chance when the last step was a blank, and when it was its last letter.
    let mut rows: Vec<(Vec<usize>, [f32; 2])> = vec![(Vec::new(), [1.0, 0.0])];
    for step in scores.chunks_exact(classes) {
        let blank = step[0].exp();
        let likely: Vec<(usize, f32)> = (1..classes)
            .map(|class| (class, step[class].exp()))
            .filter(|&(class, p)| p > LEAST && letter(class).is_some())
            .collect();
        let mut next: HashMap<Vec<usize>, [f32; 2]> = HashMap::new();
        for (row, [after_blank, after_letter]) in &rows {
            let all = after_blank + after_letter;
            next.entry(row.clone()).or_default()[0] += all * blank;
            for &(class, p) in &likely {
                let again = row.last() == Some(&class);
                if again {
                    next.entry(row.clone()).or_default()[1] += after_letter * p;
                }
                let mut longer = row.clone();
                longer.push(class);
                next.entry(longer).or_default()[1] += p * if again { *after_blank } else { all };
            }
        }
        rows = next.into_iter().collect();
        rows.sort_by(|a, b| (b.1[0] + b.1[1]).total_cmp(&(a.1[0] + a.1[1])).then_with(|| a.0.cmp(&b.0)));
        rows.truncate(WIDTH);
        // Kept near 1, so that long words do not vanish.
        let best = rows.first().map_or(1.0, |r| r.1[0] + r.1[1]).max(f32::MIN_POSITIVE);
        rows.iter_mut().for_each(|r| r.1 = r.1.map(|p| p / best));
    }
    rows.into_iter().map(|(row, p)| (row, p[0] + p[1])).collect()
}
