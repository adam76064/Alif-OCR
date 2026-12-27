//! A second reader for lines in Latin letters: PaddleOCR's English PP-OCRv5 mobile (Apache-2.0).

use crate::image_ops::{normalize_contrast, resize_linear};
use crate::reader::Reading;
use crate::Runtime;
use anyhow::{Context, Result};
use image::GrayImage;
use ort::session::Session;
use ort::value::Tensor;
use std::path::Path;

const HEIGHT: usize = 48;
const MIN_WIDTH: usize = 320;
const MAX_WIDTH: usize = 3200;

pub struct EnglishReader {
    session: Session,
    /// Without the blank (class 0); the space comes last.
    characters: Vec<String>,
}

impl EnglishReader {
    pub fn load(runtime: &Runtime, model: &Path) -> Result<Self> {
        let session = runtime.session(model)?;
        let mut characters: Vec<String> = {
            let meta = session.metadata()?;
            serde_json::from_str(&meta.custom("characters").context("the English model has no characters")?)?
        };
        characters.push(" ".into());
        Ok(Self { session, characters })
    }

    pub fn read(&mut self, line: GrayImage) -> Result<Reading> {
        let line = normalize_contrast(line);
        let natural = (HEIGHT * line.width() as usize).div_ceil(line.height() as usize);
        let width = natural.clamp(MIN_WIDTH, MAX_WIDTH);
        let inner = natural.min(width);
        let small = resize_linear(&line, inner as u32, HEIGHT as u32);
        let mut x = vec![0f32; HEIGHT * width];
        for (to, from) in x.chunks_exact_mut(width).zip(small.as_raw().chunks_exact(inner)) {
            for (t, f) in to.iter_mut().zip(from) {
                *t = *f as f32 / 127.5 - 1.0;
            }
        }
        let input = Tensor::from_array(([1usize, 3, HEIGHT, width], x.repeat(3)))?;
        let outputs = self.session.run(ort::inputs![input])?;
        let (shape, scores) = outputs[0].try_extract_tensor::<f32>()?;
        let (mut text, mut sure, mut places, mut previous) = (Vec::<char>::new(), Vec::new(), Vec::new(), 0);
        // The line may not fill the whole width the model was given.
        let step_width = width as f32 / shape[1] as f32 / inner as f32;
        for (at, step) in scores.chunks_exact(shape[2] as usize).enumerate() {
            let (best, score) =
                step.iter().copied().enumerate().fold((0, f32::MIN), |a, b| if b.1 > a.1 { b } else { a });
            if best != 0 && best != previous {
                for c in self.characters.get(best - 1).map_or("", String::as_str).chars() {
                    text.push(c);
                    sure.push(score);
                    places.push(((at as f32 * step_width).min(1.0), ((at + 1) as f32 * step_width).min(1.0)));
                }
            }
            previous = best;
        }
        digits_to_letters(&mut text);
        let confidence = sure.iter().sum::<f32>() / sure.len().max(1) as f32;
        let start = text.iter().take_while(|c| c.is_whitespace()).count();
        let end = text.len() - text[start..].iter().rev().take_while(|c| c.is_whitespace()).count();
        let letters: Vec<(char, (f32, f32))> =
            text[start..end].iter().copied().zip(places[start..end].to_vec()).collect();
        let words = letters.split(|l| l.0.is_whitespace()).filter(|w| !w.is_empty());
        Ok(Reading {
            words: words.map(|w| (w[0].1 .0, w[w.len() - 1].1 .1)).collect(),
            text: text[start..end].iter().collect(),
            confidence,
            sure: sure[start..end].to_vec(),
            ..Reading::default()
        })
    }
}

/// A 1 or 0 between small letters is an l or o.
pub(crate) fn digits_to_letters(text: &mut [char]) {
    for i in 1..text.len().saturating_sub(1) {
        if text[i - 1].is_ascii_lowercase() && text[i + 1].is_ascii_lowercase() {
            text[i] = match text[i] {
                '1' => 'l',
                '0' => 'o',
                c => c,
            };
        }
    }
}

/// Mostly Latin letters, and no Arabic word.
pub fn looks_english(text: &str) -> bool {
    let arabic_letter = |c: char| ('\u{621}'..='\u{64A}').contains(&c) && c != 'ـ' || "پچژکگیٱ".contains(c);
    let latin = text.chars().filter(|c| c.is_alphabetic() && *c < '\u{250}').count();
    let arabic = text.chars().filter(|c| arabic_letter(*c)).count();
    let longest = text.split(|c| !arabic_letter(c)).map(|w| w.chars().count()).max().unwrap_or(0);
    latin >= 3 && latin * 10 >= 7 * (latin + arabic) && longest < 3
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_digit_inside_a_word_is_a_letter() {
        let mut text: Vec<char> = "midd1e f0r B12 a 1 c 19th".chars().collect();
        digits_to_letters(&mut text);
        assert_eq!(text.into_iter().collect::<String>(), "middle for B12 a 1 c 19th");
    }

    #[test]
    fn tells_english_lines_apart() {
        assert!(looks_english("o٥r as a partner in one joint"));
        assert!(looks_english("a call has been placed by theنt"));
        assert!(!looks_english("كتاب the book of songs"));
        assert!(!looks_english("١٢٣"));
    }
}
