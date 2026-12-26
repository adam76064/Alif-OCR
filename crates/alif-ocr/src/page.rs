//! Reads a whole page: lines, their text, their role, their order and where paragraphs start.

use crate::english::{looks_english, EnglishReader};
use crate::layout::{LayoutFinder, Region};
use crate::lines::{cut_line, LineFinder};
use crate::reader::LineReader;
use crate::{Engine, Runtime};
use alif_core::order::{block_order, reading_order, typical_height};
use alif_core::{BBox, Line, Page, Role};
use std::collections::BTreeMap;
use anyhow::Result;
use image::GrayImage;
use std::path::Path;

pub struct WaraqaEngine {
    lines: LineFinder,
    reader: LineReader,
    english: EnglishReader,
    layout: LayoutFinder,
}

impl WaraqaEngine {
    /// `models` holds `lines.onnx`, `reader.onnx`, `english.onnx` and `layout.onnx`.
    pub fn load(runtime: &Runtime, models: &Path) -> Result<Self> {
        Ok(Self {
            lines: LineFinder::load(runtime, &models.join("lines.onnx"))?,
            reader: LineReader::load(runtime, &models.join("reader.onnx"))?,
            english: EnglishReader::load(runtime, &models.join("english.onnx"))?,
            layout: LayoutFinder::load(runtime, &models.join("layout.onnx"))?,
        })
    }
}

impl Engine for WaraqaEngine {
    fn name(&self) -> &str {
        "waraqa-v1"
    }

    fn read_page(&mut self, image: &GrayImage) -> Result<Page> {
        let mut boxes = self.lines.find(image)?;
        let mut cuts = Vec::with_capacity(boxes.len());
        let all = boxes.clone();
        boxes.retain(|b| cut_line(image, b, &all).map(|c| cuts.push(c)).is_some());
        let mut readings = self.reader.read(&cuts)?;
        for (reading, cut) in readings.iter_mut().zip(cuts) {
            if looks_english(&reading.text) {
                let english = self.english.read(cut)?;
                // Arabic letters or digits inside an English line mean the first reader slipped.
                let slipped = reading.text.chars().any(|c| ('\u{600}'..='\u{6FF}').contains(&c));
                if english.confidence > reading.confidence || (slipped && english.confidence > 0.7) {
                    *reading = english;
                }
            }
        }
        let mut regions = if boxes.is_empty() { Vec::new() } else { self.layout.find(image)? };
        drop_lone_commentary(&mut regions);
        let lines: Vec<(Option<usize>, Line)> = boxes
            .into_iter()
            .zip(readings)
            .filter(|(_, r)| !r.text.is_empty())
            .map(|(bbox, r)| {
                let region = region_of(&bbox, &regions);
                let line = Line {
                    id: 0,
                    bbox,
                    ocr_text: r.text.clone(),
                    text: r.text,
                    confidence: r.confidence,
                    role: region.map_or(Role::Body, |i| regions[i].role),
                    starts_paragraph: false,
                    reviewed: false,
                };
                (region, line)
            })
            .collect();
        Ok(Page { index: 0, width: image.width(), height: image.height(), lines: arrange(lines) })
    }
}

/// A commentary only makes sense beside the text it explains.
fn drop_lone_commentary(regions: &mut [Region]) {
    let has = |role| regions.iter().any(|r| r.role == role);
    if !(has(Role::Matn) && has(Role::Sharh)) {
        for r in regions.iter_mut().filter(|r| matches!(r.role, Role::Matn | Role::Sharh)) {
            r.role = Role::Body;
        }
    }
}

/// The smallest region that holds the middle of the line.
fn region_of(line: &BBox, regions: &[Region]) -> Option<usize> {
    let (cx, cy) = ((line.x0 + line.x1) / 2.0, line.center_y());
    (0..regions.len())
        .filter(|&i| !matches!(regions[i].role, Role::Table | Role::Figure) || regions[i].score >= 0.5)
        .filter(|&i| {
            let r = &regions[i].bbox;
            r.x0 <= cx && cx <= r.x1 && r.y0 <= cy && cy <= r.y1
        })
        .min_by(|&a, &b| regions[a].bbox.area().total_cmp(&regions[b].bbox.area()))
}

/// Puts lines in reading order: running header, text, footnotes, page number. Lines of one region
/// stay together.
fn arrange(lines: Vec<(Option<usize>, Line)>) -> Vec<Line> {
    let height = typical_height(lines.iter().map(|(_, l)| &l.bbox));
    let mut parts: [BTreeMap<(usize, usize), Vec<Line>>; 4] = Default::default();
    for (n, (region, l)) in lines.into_iter().enumerate() {
        let part = match l.role {
            Role::Header => 0,
            Role::Footnote => 2,
            Role::PageNumber => 3,
            _ => 1,
        };
        // A line outside every region is a block of its own.
        let key = region.map_or((usize::MAX, n), |r| (r, 0));
        parts[part].entry(key).or_default().push(l);
    }
    let mut out = Vec::new();
    for part in parts {
        let mut blocks: Vec<Vec<Line>> = part.into_values().collect();
        let boxes: Vec<BBox> = blocks.iter().map(|b| around(b)).collect();
        for i in reading_order(&boxes, height) {
            let block = std::mem::take(&mut blocks[i]);
            let order = block_order(&block.iter().map(|l| l.bbox).collect::<Vec<_>>(), height);
            let mut block: Vec<Option<Line>> = block.into_iter().map(Some).collect();
            let mut block: Vec<Line> = order.into_iter().filter_map(|k| block[k].take()).collect();
            mark_paragraphs(&mut block);
            out.extend(block);
        }
    }
    out
}

fn around(lines: &[Line]) -> BBox {
    lines.iter().skip(1).fold(lines[0].bbox, |a, l| a.union(&l.bbox))
}

/// Inside a block, a paragraph starts after a short last line, at an indented first line or after
/// a wide gap.
fn mark_paragraphs(block: &mut [Line]) {
    let edges = around(block);
    for i in 0..block.len() {
        block[i].starts_paragraph = i == 0 || {
            let (a, b) = (&block[i - 1].bbox, &block[i].bbox);
            let size = a.height().min(b.height());
            let same_row = a.overlap_y(b) > 0.5 * size;
            !same_row
                && (b.y0 - a.y1 > 1.2 * size
                    || b.x1 < edges.x1 - 0.9 * size
                    || a.x0 > edges.x0 + 2.5 * size
                    || begins_with_marker(&block[i]))
        };
    }
}

/// A footnote such as `(1) ...` always starts its own paragraph.
fn begins_with_marker(line: &Line) -> bool {
    if line.role != Role::Footnote {
        return false;
    }
    let rest = line.text.trim_start_matches(['(', '[', '«', ' ']);
    let digits = rest.chars().take_while(|c| c.is_numeric()).count();
    let after = rest.chars().nth(digits);
    (1..=3).contains(&digits) && matches!(after, Some(')' | ']' | '-' | '–' | '.' | ' ' | 'ـ' | '»'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(x0: f32, y0: f32, x1: f32, role: Role, text: &str) -> (Option<usize>, Line) {
        let line = Line {
            id: 0,
            bbox: BBox::new(x0, y0, x1, y0 + 20.0),
            ocr_text: text.into(),
            text: text.into(),
            confidence: 1.0,
            role,
            starts_paragraph: false,
            reviewed: false,
        };
        (Some(role as usize), line)
    }

    #[test]
    fn header_and_footnotes_go_around_the_text() {
        let out = arrange(vec![
            line(100., 900., 120., Role::PageNumber, "٥"),
            line(0., 800., 400., Role::Footnote, "(١) حاشية"),
            line(0., 100., 400., Role::Body, "أول"),
            line(0., 10., 400., Role::Header, "رأس"),
        ]);
        let texts: Vec<_> = out.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["رأس", "أول", "(١) حاشية", "٥"]);
    }

    #[test]
    fn paragraphs_start_at_indents_and_after_short_lines() {
        let out = arrange(vec![
            line(0., 0., 370., Role::Body, "a"),    // indented first line
            line(0., 26., 400., Role::Body, "b"),
            line(200., 52., 400., Role::Body, "c"), // short last line
            line(0., 78., 400., Role::Body, "d"),
            line(0., 104., 400., Role::Body, "e"),
        ]);
        let starts: Vec<_> = out.iter().map(|l| l.starts_paragraph).collect();
        assert_eq!(starts, [true, false, false, true, false]);
    }

    #[test]
    fn numbered_footnotes_are_separate() {
        let out = arrange(vec![
            line(0., 0., 400., Role::Footnote, "(١) انظر"),
            line(0., 26., 400., Role::Footnote, "تتمة"),
            line(0., 52., 400., Role::Footnote, "(٢) انظر"),
        ]);
        let starts: Vec<_> = out.iter().map(|l| l.starts_paragraph).collect();
        assert_eq!(starts, [true, false, true]);
    }
}
