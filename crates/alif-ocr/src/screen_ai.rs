//! Reads a page with ScreenAI, from the person's own copy of Chrome. Nothing is sent anywhere.

use crate::lens::{OnlineLine, Unavailable};
use crate::page::Found;
use alif_core::bidi::is_rtl;
use alif_core::BBox;
use alif_screen_ai::{find_copy, find_program, ScreenAi};
use anyhow::{anyhow, Result};
use image::GrayImage;

/// On the sample pages more detail than this was no better.
const MAX_SIDE: u32 = 1600;

/// Whether this computer has a copy of ScreenAI that can be used.
pub fn has_screen_ai() -> bool {
    find_program().is_some() && find_copy().is_some()
}

#[derive(Default)]
pub(crate) struct Screen {
    running: Option<ScreenAi>,
}

impl Screen {
    /// Returns the lines of the page, in no particular order.
    pub fn read(&mut self, page: &GrayImage) -> Result<Vec<OnlineLine>> {
        let mut reader = match self.running.take() {
            Some(reader) => reader,
            None => start()?,
        };
        let most = reader.max_side().min(MAX_SIDE);
        let scale = (most as f32 / page.width().max(page.height()) as f32).min(1.0);
        let side = |v: u32| ((v as f32 * scale).round() as u32).max(1);
        let (w, h) = (side(page.width()), side(page.height()));
        let small = (scale < 1.0).then(|| crate::image_ops::resize_area(page, w, h));
        let lines = reader.read(small.as_ref().unwrap_or(page), w, h)?;
        // Only kept when all went well; otherwise the next page gets a new one.
        self.running = Some(reader);
        let (sx, sy) = (page.width() as f32 / w as f32, page.height() as f32 / h as f32);
        let line = |l: alif_screen_ai::ReadLine| OnlineLine {
            bbox: BBox::new(l.x * sx, l.y * sy, (l.x + l.width) * sx, (l.y + l.height) * sy),
            text: l.text,
            role: None,
        };
        Ok(lines.into_iter().map(line).collect())
    }
}

fn start() -> Result<ScreenAi> {
    let missing = || anyhow!(Unavailable("ScreenAI was not found on this computer".into()));
    let (program, copy) = (find_program().ok_or_else(missing)?, find_copy().ok_or_else(missing)?);
    ScreenAi::start(&program, &copy).map_err(|e| anyhow!(Unavailable(format!("ScreenAI could not be started: {e:#}"))))
}

/// ScreenAI often finds a printed line in several pieces. Those that lie on one line of the built-in reader are put
/// together again. Where a piece is missing, a line the built-in reader is sure of is better.
pub(crate) fn join_pieces(pieces: Vec<OnlineLine>, offline: &[Found]) -> Vec<OnlineLine> {
    let line_of = |p: &OnlineLine| {
        offline.iter().position(|f| {
            let (a, b) = (&p.bbox, &f.bbox);
            a.overlap_x(b) > 0.8 * a.width() && a.overlap_y(b) > 0.5 * a.height().min(b.height())
        })
    };
    let mut lines: Vec<(Option<usize>, Vec<OnlineLine>)> = Vec::new();
    for piece in pieces {
        let line = line_of(&piece);
        match lines.iter_mut().find(|l| line.is_some() && l.0 == line) {
            // Two lines of text can lie in one box of the built-in reader.
            Some((_, others)) if others.iter().all(|o| o.bbox.overlap_x(&piece.bbox) < 0.2 * piece.bbox.width()) => {
                others.push(piece)
            }
            _ => lines.push((line, vec![piece])),
        }
    }
    let join = |(line, mut pieces): (Option<usize>, Vec<OnlineLine>)| {
        pieces.sort_by(|a, b| b.bbox.x1.total_cmp(&a.bbox.x1));
        if line.is_some_and(|i| !is_rtl(&offline[i].text)) {
            pieces.reverse();
        }
        let mut bbox = pieces[0].bbox;
        for p in &pieces {
            bbox = BBox::new(
                bbox.x0.min(p.bbox.x0),
                bbox.y0.min(p.bbox.y0),
                bbox.x1.max(p.bbox.x1),
                bbox.y1.max(p.bbox.y1),
            );
        }
        let text: Vec<String> = pieces.into_iter().map(|p| p.text).collect();
        OnlineLine { bbox, text: text.join(" "), role: None }
    };
    let whole = |(line, pieces): &(Option<usize>, Vec<OnlineLine>)| {
        line.map(|i| &offline[i]).is_none_or(|f| {
            f.confidence < 0.8 || pieces.iter().map(|p| p.bbox.overlap_x(&f.bbox)).sum::<f32>() > 0.7 * f.bbox.width()
        })
    };
    lines.into_iter().filter(whole).map(join).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_of_a_printed_line_are_put_together() {
        let found = |x0, y0, x1, y1, text: &str| Found {
            bbox: BBox::new(x0, y0, x1, y1),
            text: text.into(),
            confidence: 1.0,
            doubts: Vec::new(),
            guesses: Vec::new(),
            role: None,
        };
        let piece =
            |x0, y0, x1, y1, text: &str| OnlineLine { bbox: BBox::new(x0, y0, x1, y1), text: text.into(), role: None };
        let offline = [
            found(0., 0., 300., 30., "هذا سطر واحد"),
            found(0., 40., 300., 70., "one line"),
            found(0., 140., 300., 170., "سطر ناقص هنا"),
        ];
        let pieces = vec![
            piece(0., 2., 90., 28., "واحد"),
            piece(150., 42., 290., 68., "line"),
            piece(100., 2., 298., 28., "هذا سطر"),
            piece(0., 42., 140., 68., "one"),
            piece(0., 100., 90., 128., "وحده"),
            piece(200., 142., 300., 168., "سطر"),
        ];
        let out = join_pieces(pieces, &offline);
        let texts: Vec<_> = out.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["هذا سطر واحد", "one line", "وحده"]);
        assert_eq!(out[0].bbox, BBox::new(0., 2., 298., 28.));
    }
}
