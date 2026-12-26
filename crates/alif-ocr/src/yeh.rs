//! Some books print the final yeh without its dots, so that «في» looks like «فى». The two are easily taken
//! for each other, and what the rest of the page does settles which one it is.

use alif_core::spelling::{arabic_word, is_mark};
use alif_core::Line;

/// Words that never end in alef maqsura, so their last letter tells how the book prints a yeh.
const ALWAYS_YEH: [&str; 5] = ["في", "الذي", "التي", "هي", "وفي"];
const ENOUGH: usize = 3;

/// Settles words whose only doubt is about the dots of the last letter.
pub(crate) fn settle_final_yeh(lines: &mut [Line]) {
    let words = lines.iter().flat_map(|l| l.text.split_whitespace()).filter_map(arabic_word);
    let (dotted, dotless): (Vec<&str>, Vec<&str>) = words.filter(|w| always_yeh(w)).partition(|w| w.ends_with('ي'));
    // The reader expects dots: it adds them to many a yeh without, but hardly ever misses them.
    let dots = match (dotted.len(), dotless.len()) {
        (a, b) if b >= ENOUGH && 3 * b >= a => false,
        (a, b) if a >= ENOUGH && a > 8 * b => true,
        _ => return,
    };
    for line in lines {
        let mut words: Vec<String> = line.text.split_whitespace().map(str::to_owned).collect();
        let before = line.doubts.len();
        line.doubts.retain(|&d| {
            let Some(word) = words.get_mut(d as usize) else { return true };
            let Some(core) = arabic_word(word).map(str::to_owned) else { return true };
            let other = other_yeh(&core);
            let unsure = line.guesses.iter().any(|g| g.word == core && g.instead.first() == Some(&other));
            // Where a yeh has dots, «على» and «علي» are two words.
            if !unsure || dots && !always_yeh(&core) {
                return true;
            }
            if core.ends_with('ي') != dots {
                *word = word.replacen(&core, &other, 1);
            }
            false
        });
        if line.doubts.len() < before {
            line.text = words.join(" ");
            line.ocr_text = line.text.clone();
        }
    }
}

pub(crate) fn always_yeh(word: &str) -> bool {
    word.ends_with(['ي', 'ى']) && ALWAYS_YEH.contains(&bare(word).replace('ى', "ي").as_str())
}

fn bare(word: &str) -> String {
    word.chars().filter(|&c| !is_mark(c)).collect()
}

/// The word with a dotted last yeh for a dotless one, or the other way round.
fn other_yeh(word: &str) -> String {
    match (word.strip_suffix('ي'), word.strip_suffix('ى')) {
        (Some(start), _) => format!("{start}ى"),
        (_, Some(start)) => format!("{start}ي"),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alif_core::spelling::Guess;
    use alif_core::BBox;

    fn line(text: &str, doubts: &[u32]) -> Line {
        let guess = |&d: &u32| {
            let word = arabic_word(text.split(' ').nth(d as usize).unwrap()).unwrap();
            Guess { word: word.into(), instead: vec![other_yeh(word)] }
        };
        Line {
            guesses: doubts.iter().map(guess).collect(),
            doubts: doubts.to_vec(),
            ..Line::new(BBox::new(0., 0., 1., 1.), text)
        }
    }

    #[test]
    fn a_book_without_dots_keeps_to_it() {
        let mut lines = [line("فى البيت الذى فى في هي في", &[]), line("«علي» في، دار", &[0, 1])];
        settle_final_yeh(&mut lines);
        assert_eq!((lines[1].text.as_str(), &lines[1].doubts[..]), ("«على» فى، دار", &[][..]));
    }

    #[test]
    fn where_yeh_has_dots_only_clear_words_are_settled() {
        let mut lines = [line("في الذي في التي في هي في في وفي", &[]), line("على فى دار", &[0, 1])];
        settle_final_yeh(&mut lines);
        assert_eq!((lines[1].text.as_str(), &lines[1].doubts[..]), ("على في دار", &[0][..]));
        let mut lines = [line("في البيت", &[]), line("على فى دار", &[0, 1])];
        settle_final_yeh(&mut lines);
        assert_eq!(lines[1].doubts, [0, 1]);
    }
}
