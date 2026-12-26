//! Adds tashkeel to text with the CATT model (Abjad AI, Apache-2.0). On 8,052 words of old books it got 94
//! of 100 words fully right, so what it adds is always marked as added and is never put in by itself.

use crate::yeh::always_yeh;
use crate::Runtime;
use alif_core::quran::quran_words;
use alif_core::spelling::{arabic_word, is_letter, is_mark};
use alif_core::Line;
use anyhow::Result;
use ort::session::Session;
use ort::value::Tensor;
use std::collections::HashMap;
use std::path::Path;

/// The letters the model knows, in its order. The first three numbers are for other uses.
const LETTERS: &str = " شؤءذإأاضعحصطىظبدفغهجكلمنةقرستثوخيزآئ";
const BEGIN: i64 = 1;
const END: i64 = 2;
const FIRST: usize = 3;
/// What it can put on a letter, in its order.
const MARKS: [&str; 15] = [
    "",
    "\u{651}\u{64F}",
    "\u{651}\u{64C}",
    "\u{651}\u{64E}",
    "\u{651}\u{64B}",
    "\u{651}\u{650}",
    "\u{651}\u{64D}",
    "\u{64B}",
    "\u{64D}",
    "\u{64C}",
    "\u{64E}",
    "\u{650}",
    "\u{652}",
    "\u{64F}",
    "\u{651}",
];
const SHADDA: char = '\u{651}';
const TWO_FATHAS: char = '\u{64B}';
/// Letters looked at together. The model was made for no more than about a thousand.
const MOST: usize = 600;
/// Words before a cut that are looked at again. Without them the first word after it came out wrong 32 times in
/// 100, with them 2.
const BEFORE: usize = 10;

pub struct Vowels {
    session: Session,
}

impl Vowels {
    /// `models` holds `tashkeel.onnx`.
    pub fn load(runtime: &Runtime, models: &Path) -> Result<Self> {
        Ok(Self { session: runtime.session(&models.join("tashkeel.onnx"))? })
    }

    /// Adds tashkeel to the lines of a page that `chosen` picks. Marks that are printed stay, and verses get the
    /// tashkeel of the Quran itself. Returns the changed lines.
    pub fn add(&mut self, lines: &mut [Line], chosen: impl Fn(&Line) -> bool) -> Result<Vec<usize>> {
        let mut words: Vec<Vec<String>> =
            lines.iter().map(|l| l.text.split_whitespace().map(str::to_owned).collect()).collect();
        let mut touched = vec![false; lines.len()];
        let mut verse = HashMap::new();
        for w in quran_words(lines) {
            verse.insert((w.line, w.word), w.vowelled);
        }
        // The words of a paragraph are looked at together, over the ends of its lines.
        let mut paragraphs: Vec<Vec<(usize, usize)>> = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            let goes_on =
                i > 0 && !line.starts_paragraph && line.role == lines[i - 1].role && line.cell == lines[i - 1].cell;
            if !goes_on || paragraphs.is_empty() {
                paragraphs.push(Vec::new());
            }
            let arabic = (0..words[i].len()).filter(|&k| arabic_word(&words[i][k]).is_some());
            paragraphs.last_mut().expect("just added").extend(arabic.map(|k| (i, k)));
        }
        for paragraph in paragraphs {
            let paragraph: Vec<_> = paragraph
                .into_iter()
                .filter_map(|(i, k)| Some((i, k, arabic_word(&words[i][k])?.to_owned())))
                .collect();
            let mut from = 0;
            while from < paragraph.len() {
                let start = from.saturating_sub(BEFORE);
                let mut size = 0;
                let fit = paragraph[start..].iter().take_while(|(_, _, w)| {
                    size += w.chars().filter(|&c| is_letter(c)).count() + 1;
                    size <= MOST
                });
                let to = (start + fit.count()).max(from + 1);
                if paragraph[from..to].iter().any(|(i, ..)| chosen(&lines[*i])) {
                    let texts: Vec<&str> = paragraph[start..to].iter().map(|(_, _, w)| w.as_str()).collect();
                    let marks = self.marks(&texts)?;
                    for ((i, k, core), marks) in paragraph[from..to].iter().zip(&marks[from - start..]) {
                        let new = match verse.get(&(*i, *k)) {
                            Some(Some(vowelled)) => vowelled.clone(),
                            Some(None) => continue,
                            None => with(core, marks),
                        };
                        if new != *core {
                            words[*i][*k] = words[*i][*k].replacen(core, &new, 1);
                            touched[*i] = true;
                        }
                    }
                }
                from = to;
            }
        }
        let mut changed = Vec::new();
        for (i, (line, words)) in lines.iter_mut().zip(words).enumerate() {
            if touched[i] && chosen(line) {
                line.text = words.join(" ");
                line.vowelled = true;
                // Nobody has looked at the new marks yet.
                line.reviewed = false;
                changed.push(i);
            }
        }
        Ok(changed)
    }

    /// The marks for every letter of the words.
    fn marks(&mut self, words: &[&str]) -> Result<Vec<Vec<&'static str>>> {
        // A space at the front: without it the first word came out wrong 19 times in 100, with it 7.
        let mut ids = vec![BEGIN];
        let mut places = Vec::new();
        for word in words {
            ids.push(FIRST as i64);
            // The model expects the dots that some books leave out.
            let dotted = always_yeh(word);
            let letters = word.chars().filter(|&c| is_letter(c));
            let start = ids.len();
            ids.extend(letters.map(|c| {
                let c = match c {
                    'ٱ' => 'ا',
                    'ى' if dotted => 'ي',
                    c => c,
                };
                LETTERS.chars().position(|l| l == c).map_or(FIRST, |k| k + FIRST) as i64
            }));
            places.push(start..ids.len());
        }
        ids.push(END);
        let n = ids.len();
        let outputs = self.session.run(ort::inputs![
            "src" => Tensor::from_array(([1, n], ids))?,
            "src_mask" => Tensor::from_array(([1, 1, n, n], vec![true; n * n]))?,
        ])?;
        let (shape, scores) = outputs[0].try_extract_tensor::<f32>()?;
        let classes = shape[2] as usize;
        // No Arabic word starts with a letter without a vowel.
        let best = |at: usize, first: bool| {
            let scores = &scores[at * classes + FIRST..(at + 1) * classes];
            let k = (0..scores.len())
                .filter(|&k| !first || MARKS.get(k) != Some(&"\u{652}"))
                .max_by(|&a, &b| scores[a].total_cmp(&scores[b]))
                .unwrap_or(0);
            MARKS.get(k).copied().unwrap_or("")
        };
        Ok(places.into_iter().map(|p| p.clone().map(|at| best(at, at == p.start)).collect()).collect())
    }
}

/// Puts the marks on the letters of a word that have none. One with most of its marks stays as it is.
fn with(word: &str, marks: &[&str]) -> String {
    let printed = word.chars().filter(|&c| is_mark(c)).count();
    if printed * 10 >= marks.len() * 5 {
        return word.to_owned();
    }
    let mut out = String::with_capacity(word.len() * 2);
    let mut chars = word.chars().peekable();
    let mut marks = marks.iter();
    while let Some(c) = chars.next() {
        out.push(c);
        if !is_letter(c) {
            continue;
        }
        let new = marks.next().copied().unwrap_or("");
        let mut printed = String::new();
        while let Some(m) = chars.next_if(|&m| is_mark(m)) {
            printed.push(m);
        }
        // Many books print the two fathas on the alef, the model puts them on the letter before it.
        let on_alef = matches!(chars.peek(), Some('ا' | 'ى')) && chars.clone().nth(1) == Some(TWO_FATHAS);
        if printed.is_empty() {
            out.extend(new.chars().filter(|&m| !on_alef || m != TWO_FATHAS));
        } else if printed.chars().eq([SHADDA]) {
            out.push(SHADDA);
            out.extend(new.chars().filter(|&m| m != SHADDA && m != '\u{652}' && (!on_alef || m != TWO_FATHAS)));
        } else {
            out.push_str(&printed);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use alif_core::BBox;

    /// Shadda and the vowel on it may come in either order.
    fn same(a: &str, b: &str) {
        let order = |s: &str| s.replace("\u{64E}\u{651}", "\u{651}\u{64E}");
        assert_eq!(order(a), order(b));
    }

    #[test]
    fn printed_marks_stay() {
        let marks = ["\u{64E}", "\u{651}\u{64E}", "\u{64E}"];
        same(&with("علم", &marks), "عَلَّمَ");
        same(&with("علّم", &marks), "عَلَّمَ");
        same(&with("عُلم", &marks), "عُلَّمَ");
        same(&with("عِلْم", &marks), "عِلْم");
    }

    #[test]
    fn two_fathas_on_the_alef_are_not_put_twice() {
        same(&with("علماً", &["\u{650}", "\u{652}", "\u{64B}", ""]), "عِلْماً");
        same(&with("علما", &["\u{650}", "\u{652}", "\u{64B}", ""]), "عِلْمًا");
        let marks = ["\u{64F}", "\u{652}", "\u{64E}", "\u{650}", "\u{651}\u{64B}", ""];
        same(&with("مستقلّاً", &marks), "مُسْتَقِلّاً");
        same(&with("هدىً", &["\u{64F}", "\u{64B}", ""]), "هُدىً");
    }

    #[test]
    #[ignore = "needs the models"]
    fn a_paragraph_gets_its_tashkeel() {
        let folder = |name| Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(name);
        let runtime = Runtime::load(&folder("runtime"), 0).unwrap();
        let mut vowels = Vowels::load(&runtime, &folder("models")).unwrap();
        let line = |text: &str| Line::new(BBox::new(0., 0., 1., 1.), text);
        let mut lines = [
            line("ذهب الطالب إلى المدرسة، وقرأ (3)"),
            line("الكتاب. ﴿قل هو الله أحد﴾"),
            Line { starts_paragraph: true, ..line("كتب") },
        ];
        let last = lines[2].clone();
        let changed = vowels.add(&mut lines, |l| *l != last).unwrap();
        assert_eq!(changed, [0, 1]);
        same(&lines[0].text, "ذَهَبَ الطَّالِبُ إِلَى الْمَدْرَسَةِ، وَقَرَأَ (3)");
        same(&lines[1].text, "الْكِتَابَ. ﴿قُلْ هُوَ اللَّهُ أَحَدٌ﴾");
        assert!(lines[0].vowelled && !lines[2].vowelled);
    }
}
