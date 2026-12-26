//! Reads the text of cut-out lines with the Waraqa model (Apache-2.0, adapted from Ketab OCR).

use crate::image_ops::{normalize_contrast, resize_area, resize_cubic};
use crate::Runtime;
use alif_core::bidi::logical_from_visual;
use anyhow::{Context, Result};
use image::GrayImage;
use ort::session::Session;
use ort::value::Tensor;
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
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reading {
    pub text: String,
    /// Mean certainty of the characters, 0 to 1.
    pub confidence: f32,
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
        Ok(Self { session, alphabet, height, max_width })
    }

    pub fn read(&mut self, lines: &[GrayImage]) -> Result<Vec<Reading>> {
        let lines: Vec<GrayImage> = lines.iter().map(|l| self.prepare(l.clone())).collect();
        let mut order: Vec<usize> = (0..lines.len()).collect();
        order.sort_by_key(|&i| lines[i].width());
        let padded = |i: usize| (lines[i].width() as usize + PAD_RIGHT).div_ceil(4) * 4;
        let mut out = vec![Reading::default(); lines.len()];
        let mut rest = &order[..];
        while !rest.is_empty() {
            let mut n = 1;
            while n < rest.len().min(MAX_BATCH) && (n + 1) * padded(rest[n]) <= BATCH_COLUMNS {
                n += 1;
            }
            let (batch, later) = rest.split_at(n);
            self.read_batch(&lines, batch, padded(batch[n - 1]), &mut out)?;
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

    fn read_batch(&mut self, lines: &[GrayImage], batch: &[usize], width: usize, out: &mut [Reading]) -> Result<()> {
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
            out[i] = decode(&scores[start..start + len * classes], classes, &self.alphabet);
        }
        Ok(())
    }
}

/// Takes the best class at each step, drops blanks (class 0) and joins repeats.
fn decode(scores: &[f32], classes: usize, alphabet: &[String]) -> Reading {
    let mut visual = String::new();
    let mut sure: Vec<f32> = Vec::new();
    let mut previous = 0;
    for step in scores.chunks_exact(classes) {
        let (best, score) =
            step.iter().copied().enumerate().fold((0, f32::MIN), |a, b| if b.1 > a.1 { b } else { a });
        if best != 0 && best == previous {
            let last = sure.last_mut().expect("a repeat follows a character");
            *last = last.max(score.exp());
        } else if best != 0 {
            visual.push_str(alphabet.get(best - 1).map_or("", String::as_str));
            sure.push(score.exp());
        }
        previous = best;
    }
    let confidence = if sure.is_empty() { 0.0 } else { sure.iter().sum::<f32>() / sure.len() as f32 };
    Reading { text: logical_from_visual(visual.trim()).trim().to_owned(), confidence }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoding_joins_repeats_and_restores_reading_order() {
        let alphabet: Vec<String> = ["ب", "ا"].iter().map(|s| s.to_string()).collect();
        // printed left to right: ب ب(repeat) blank ا  ->  read: ا ب
        let step = |k: usize| (0..3).map(move |i| if i == k { -0.1f32 } else { -5.0 });
        let scores: Vec<f32> = [1, 1, 0, 2].into_iter().flat_map(step).collect();
        let r = decode(&scores, 3, &alphabet);
        assert_eq!(r.text, "اب");
        assert!((r.confidence - (-0.1f32).exp()).abs() < 1e-6);
        assert_eq!(decode(&[], 3, &alphabet), Reading::default());
    }
}
