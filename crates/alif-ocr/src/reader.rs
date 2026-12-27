//! Reads the text of cut-out lines with the Waraqa model (Apache-2.0, adapted from Ketab OCR).

use crate::english::digits_to_letters;
use crate::guess::other_words;
use crate::image_ops::{normalize_contrast, resize_area, resize_cubic};
use crate::words::Span;
use crate::Runtime;
use alif_core::bidi::logical_with_places;
use alif_core::spelling::{arabic_word, is_letter, is_mark, Guess, Speller};
use anyhow::{Context, Result};
use image::GrayImage;
use ort::session::Session;
use ort::value::Tensor;
use serde::{Deserialize, Serialize};
use std::path::Path;

const PAD_RIGHT: usize = 16;
/// Pixel columns in one batch. Small, so that a page never needs much memory at once.
const BATCH_COLUMNS: usize = 16 * 1024;
const MAX_BATCH: usize = 16;

pub struct LineReader {
    session: Session,
    alphabet: Vec<String>,
    height: usize,
    max_width: usize,
    pub strictness: Strictness,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reading {
    pub text: String,
    /// Mean certainty of the characters, 0 to 1.
    pub confidence: f32,
    /// How sure each character of `text` is, 0 to 1.
    pub sure: Vec<f32>,
    /// Where the letters of each word were seen, as parts of the width of the line.
    pub words: Vec<Span>,
    /// Words that are not in the dictionary, though the reader was sure of their letters.
    pub unknown: Vec<u32>,
    /// Other readings of its doubtful words.
    pub guesses: Vec<Guess>,
}

/// How soon a word is marked as doubtful.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Strictness {
    /// Only what is very unsure.
    Few,
    /// On the pages typed by hand this marks one word in eight and catches four of five wrong words.
    #[default]
    Usual,
    Many,
}

impl Strictness {
    /// A letter below the first makes its word doubtful. Tashkeel is less certain even when right, so a mark only
    /// counts below the second, when the reader is really unsure.
    fn limits(self) -> (f32, f32) {
        match self {
            Strictness::Few => (0.7, 0.3),
            Strictness::Usual => (0.9, 0.5),
            Strictness::Many => (0.97, 0.75),
        }
    }
}

/// How likely a known word must be to put a word that is not in the dictionary in doubt. On the sample pages
/// this marks ten more wrong words and four right ones.
const LIKELY_SLIP: f32 = 8e-4;

impl Reading {
    /// The words the reader was unsure of, counted from 0. Lone punctuation is never doubtful.
    pub fn doubts(&self, strictness: Strictness) -> Vec<u32> {
        let (sure_letter, sure_mark) = strictness.limits();
        let mut doubts = Vec::new();
        let (mut word, mut inside) = (0, false);
        for (c, sure) in self.text.chars().zip(&self.sure) {
            if c.is_whitespace() {
                word += u32::from(inside);
                inside = false;
                continue;
            }
            inside = true;
            let mark = matches!(c, '\u{64B}'..='\u{65F}' | '\u{670}');
            let unsure = if mark { *sure < sure_mark } else { c.is_alphanumeric() && *sure < sure_letter };
            if unsure && doubts.last() != Some(&word) {
                doubts.push(word);
            }
        }
        if strictness != Strictness::Few {
            doubts.extend(&self.unknown);
        }
        doubts.sort_unstable();
        doubts.dedup();
        doubts
    }
}

impl LineReader {
    pub fn load(runtime: &Runtime, model: &Path) -> Result<Self> {
        let session = runtime.session(model)?;
        let (alphabet, height, max_width) = {
            let meta = session.metadata()?;
            let alphabet = meta.custom("alphabet").context("the reader model has no alphabet")?;
            let number = |key: &str, default| meta.custom(key).and_then(|v| v.parse().ok()).unwrap_or(default);
            (serde_json::from_str(&alphabet)?, number("line_height", 64), number("max_width", 2048))
        };
        Ok(Self { session, alphabet, height, max_width, strictness: Strictness::default() })
    }

    /// With a `speller`, words in doubt come with guesses. An error from `go_on` breaks it off.
    pub fn read(
        &mut self,
        lines: &[GrayImage],
        speller: Option<&Speller>,
        go_on: &dyn Fn() -> Result<()>,
    ) -> Result<Vec<Reading>> {
        let lines: Vec<GrayImage> = lines.iter().map(|l| self.prepare(l.clone())).collect();
        let mut order: Vec<usize> = (0..lines.len()).collect();
        order.sort_by_key(|&i| lines[i].width());
        let padded = |i: usize| (lines[i].width() as usize + PAD_RIGHT).div_ceil(4) * 4;
        let mut out = vec![Reading::default(); lines.len()];
        let mut rest = &order[..];
        while !rest.is_empty() {
            go_on()?;
            let mut n = 1;
            while n < rest.len().min(MAX_BATCH) && (n + 1) * padded(rest[n]) <= BATCH_COLUMNS {
                n += 1;
            }
            let (batch, later) = rest.split_at(n);
            self.read_batch(&lines, batch, padded(batch[n - 1]), speller, &mut out)?;
            rest = later;
        }
        Ok(out)
    }

    fn prepare(&self, line: GrayImage) -> GrayImage {
        let line = normalize_contrast(line);
        let (w, h) = (line.width() as usize, line.height() as usize);
        let width = ((w * self.height) as f32 / h as f32).round().clamp(8.0, self.max_width as f32) as u32;
        let resize = if h < self.height { resize_cubic } else { resize_area };
        resize(&line, width, self.height as u32)
    }

    fn read_batch(
        &mut self,
        lines: &[GrayImage],
        batch: &[usize],
        width: usize,
        speller: Option<&Speller>,
        out: &mut [Reading],
    ) -> Result<()> {
        let size = self.height * width;
        let mut x = vec![0f32; batch.len() * size];
        for (row, &i) in batch.iter().enumerate() {
            let w = lines[i].width() as usize;
            for (y, src) in lines[i].as_raw().chunks_exact(w).enumerate() {
                for (d, s) in x[row * size + y * width..].iter_mut().zip(src) {
                    *d = 1.0 - *s as f32 / 255.0;
                }
            }
        }
        let widths: Vec<i64> = batch.iter().map(|&i| lines[i].width() as i64).collect();
        let outputs = self.session.run(ort::inputs![
            "image" => Tensor::from_array(([batch.len(), 1, self.height, width], x))?,
            "widths" => Tensor::from_array(([batch.len()], widths))?,
        ])?;
        let (shape, scores) = outputs["logprobs"].try_extract_tensor::<f32>()?;
        let (steps, classes) = (shape[1] as usize, shape[2] as usize);
        let (_, lengths) = outputs["lengths"].try_extract_tensor::<i64>()?;
        for (row, &i) in batch.iter().enumerate() {
            let len = (lengths[row] as usize).min(steps);
            let start = row * steps * classes;
            out[i] = decode(&scores[start..start + len * classes], classes, &self.alphabet, speller, self.strictness);
        }
        Ok(())
    }
}

/// Takes the best class at each step, drops blanks (class 0) and joins repeats.
fn decode(
    scores: &[f32],
    classes: usize,
    alphabet: &[String],
    speller: Option<&Speller>,
    strictness: Strictness,
) -> Reading {
    let mut visual: Vec<char> = Vec::new();
    let mut from: Vec<usize> = Vec::new(); // the entry of `sure` each character belongs to
    let mut sure: Vec<f32> = Vec::new();
    let mut steps: Vec<(usize, usize)> = Vec::new(); // where each entry of `sure` begins and ends
    let mut previous = 0;
    for (at, step) in scores.chunks_exact(classes).enumerate() {
        let (best, score) = step.iter().copied().enumerate().fold((0, f32::MIN), |a, b| if b.1 > a.1 { b } else { a });
        if best != 0 && best == previous {
            let last = sure.last_mut().expect("a repeat follows a character");
            *last = last.max(score.exp());
            steps.last_mut().expect("a repeat follows a character").1 = at + 1;
        } else if best != 0 {
            for c in alphabet.get(best - 1).map_or("", String::as_str).chars() {
                visual.push(c);
                from.push(sure.len());
            }
            sure.push(score.exp());
            steps.push((at, at + 1));
        }
        previous = best;
    }
    dots_to_zeros(&mut visual, &mut from, &mut sure);
    let confidence = if sure.is_empty() { 0.0 } else { sure.iter().sum::<f32>() / sure.len() as f32 };
    let start = visual.iter().take_while(|c| c.is_whitespace()).count();
    let end = visual.len() - visual[start..].iter().rev().take_while(|c| c.is_whitespace()).count();
    let mut line = logical_with_places(&visual[start..end]);
    line.truncate(line.iter().rposition(|p| !p.0.is_whitespace()).map_or(0, |k| k + 1));
    line.drain(..line.iter().take_while(|p| p.0.is_whitespace()).count());
    let mut plain: Vec<char> = line.iter().map(|p| p.0).collect();
    digits_to_letters(&mut plain);
    line.iter_mut().zip(plain).for_each(|(p, c)| p.0 = c);
    if let Some(speller) = speller {
        join_halves(&mut line, speller);
    }
    let of = |p: &(char, usize)| sure[from[start + p.1]];
    let all = (scores.len() / classes) as f32;
    let seen = |word: &[(char, usize)]| {
        let spans = word.iter().map(|p| steps[from[start + p.1]]);
        let (first, last) = spans.fold((usize::MAX, 0), |a, b| (a.0.min(b.0), a.1.max(b.1)));
        (first as f32 / all, last as f32 / all)
    };
    let mut reading = Reading {
        text: line.iter().map(|p| p.0).collect(),
        confidence,
        sure: line.iter().map(of).collect(),
        words: line.split(|p| p.0.is_whitespace()).filter(|w| !w.is_empty()).map(seen).collect(),
        unknown: Vec::new(),
        guesses: Vec::new(),
    };
    let Some(speller) = speller else { return reading };
    let letter = |class: usize| {
        let mut chars = alphabet.get(class - 1)?.chars();
        chars.next().filter(|&c| chars.next().is_none() && (is_letter(c) || is_mark(c)))
    };
    let doubts = reading.doubts(strictness);
    let mut more = Vec::new();
    for (k, word) in line.split(|p| p.0.is_whitespace()).filter(|w| !w.is_empty()).enumerate() {
        let text: String = word.iter().map(|p| p.0).collect();
        let Some(core) = arabic_word(&text) else { continue };
        if !doubts.contains(&(k as u32)) && speller.knows(core) {
            continue;
        }
        let skip = text[..text.find(core).unwrap_or(0)].chars().count();
        let places = || word[skip..skip + core.chars().count()].iter().map(|p| from[start + p.1]);
        let (Some(first), Some(last)) = (places().min(), places().max()) else { continue };
        // The picture of the word reaches from the character before it to the one after it.
        let begin = if first == 0 { 0 } else { steps[first - 1].1 };
        let end = steps.get(last + 1).map_or(scores.len() / classes, |s| s.0);
        let others = other_words(&scores[begin * classes..end * classes], classes, &letter, core, speller);
        if !doubts.contains(&(k as u32)) {
            // Probably a name or a rare word, unless a known word is likely too.
            if others.chance < LIKELY_SLIP {
                continue;
            }
            more.push(k as u32);
        }
        reading.guesses.push(Guess { word: core.into(), instead: others.words });
    }
    reading.unknown = more;
    reading
}

/// A wide gap after a letter that does not join the next one can look like a space: المر حة. The halves are put
/// together when one of them is no word and both together are one.
fn join_halves(line: &mut Vec<(char, usize)>, speller: &Speller) {
    let spaces: Vec<usize> = (1..line.len()).filter(|&i| line[i].0 == ' ').collect();
    for i in spaces.into_iter().rev() {
        let half = |part: &mut dyn Iterator<Item = &(char, usize)>| -> String {
            part.map(|p| p.0).take_while(|c| !c.is_whitespace()).collect()
        };
        let before: String = half(&mut line[..i].iter().rev()).chars().rev().collect();
        let after = half(&mut line[i + 1..].iter());
        let ends = before.chars().rev().find(|c| !is_mark(*c)).is_some_and(|c| "اأإآدذرزو".contains(c));
        let letters = |w: &str| w.chars().filter(|c| is_letter(*c)).count();
        if !ends || letters(&before) < 2 || letters(&after) < 2 {
            continue;
        }
        let whole = format!("{before}{after}");
        // Nothing but the marks around the word may be left over, and none in its middle.
        let (Some(a), Some(b), Some(word)) = (arabic_word(&before), arabic_word(&after), arabic_word(&whole)) else {
            continue;
        };
        if before.ends_with(a) && after.starts_with(b) && !(speller.knows(a) && speller.knows(b)) && speller.knows(word)
        {
            line.remove(i);
        }
    }
}

/// An Arabic zero looks like a dot. In a line that is only a number, a few dots after a digit are zeros. They
/// are marked as unsure, because a mark between thousands can look the same.
fn dots_to_zeros(visual: &mut Vec<char>, from: &mut Vec<usize>, sure: &mut [f32]) {
    let is_digit = |c: char| ('٠'..='٩').contains(&c);
    if !visual.iter().any(|&c| is_digit(c)) || visual.iter().any(|&c| !is_digit(c) && !".,،'\"٬٫ ".contains(c)) {
        return;
    }
    let mut i = 0;
    while i < visual.len() {
        let end = i + visual[i..].iter().take_while(|&&c| c == '.' || c == ' ').count();
        let dots = visual[i..end].iter().filter(|&&c| c == '.').count();
        // More dots than that lead to a page number.
        if i > 0 && (2..=6).contains(&dots) {
            let places: Vec<usize> = (i..end).filter(|&k| visual[k] == '.').map(|k| from[k]).collect();
            places.iter().for_each(|&p| sure[p] = sure[p].min(0.5));
            visual.splice(i..end, places.iter().map(|_| '٠'));
            from.splice(i..end, places);
            i += dots;
        } else {
            i = end.max(i + 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsure_letters_make_their_word_doubtful() {
        let text = "قال - الشَاعر  ثم";
        let mut sure = vec![1.0; text.chars().count()];
        sure[4] = 0.1; // the dash
        sure[9] = 0.7; // a fatha
        assert_eq!(
            Reading { text: text.into(), confidence: 1.0, sure: sure.clone(), ..Reading::default() }
                .doubts(Strictness::Usual),
            [0u32; 0]
        );
        sure[9] = 0.3;
        sure[16] = 0.8; // a letter of the last word
        assert_eq!(
            Reading { text: text.into(), confidence: 1.0, sure, ..Reading::default() }.doubts(Strictness::Usual),
            [2, 3]
        );
    }

    #[test]
    fn halves_of_a_word_are_put_together() {
        let words = ["المر", "المرحة", "در", "درس", "سا", "كتاب"];
        let speller = Speller::new("SET UTF-8\n", &format!("{}\n{}\n", words.len(), words.join("\n"))).unwrap();
        let join = |text: &str| {
            let mut line: Vec<(char, usize)> = text.chars().enumerate().map(|(i, c)| (c, i)).collect();
            join_halves(&mut line, &speller);
            line.into_iter().map(|p| p.0).collect::<String>()
        };
        assert_eq!(join("(المر حة)."), "(المرحة).");
        for same in ["در سا كتاب", "در س", "المر، حة", "كتاب حة", "المر"] {
            assert_eq!(join(same), same);
        }
    }

    #[test]
    fn dots_after_digits_are_zeros_only_in_numbers() {
        let read = |text: &str| {
            let mut visual: Vec<char> = text.chars().collect();
            let mut from: Vec<usize> = (0..visual.len()).collect();
            let mut sure = vec![1.0; visual.len()];
            dots_to_zeros(&mut visual, &mut from, &mut sure);
            assert_eq!(visual.len(), from.len());
            visual.into_iter().collect::<String>()
        };
        assert_eq!(read("٥٢٠...."), "٥٢٠٠٠٠٠");
        assert_eq!(read("٩٥٤٠'. . ."), "٩٥٤٠'٠٠٠");
        for same in ["٣.٥", "٥٢.", "...٥", "٧ ............ ", "ص ٥...", "5..."] {
            assert_eq!(read(same), same);
        }
    }

    #[test]
    fn decoding_joins_repeats_and_restores_reading_order() {
        let alphabet: Vec<String> = ["ب", "ا"].iter().map(|s| s.to_string()).collect();
        // printed left to right: ب ب(repeat) blank ا  ->  read: ا ب
        let step = |k: usize| (0..3).map(move |i| if i == k { -0.1f32 } else { -5.0 });
        let scores: Vec<f32> = [1, 1, 0, 2].into_iter().flat_map(step).collect();
        let r = decode(&scores, 3, &alphabet, None, Strictness::Usual);
        assert_eq!((r.text.as_str(), &r.words[..]), ("اب", &[(0.0, 1.0)][..]));
        assert!((r.confidence - (-0.1f32).exp()).abs() < 1e-6);
        assert_eq!(decode(&[], 3, &alphabet, None, Strictness::Usual), Reading::default());
    }
}
