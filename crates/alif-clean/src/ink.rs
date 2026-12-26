//! A small black-and-white view of a page, used to decide what each step should do.

use crate::paper::paper_of;
use image::imageops::{thumbnail, FilterType};
use image::{GrayImage, RgbImage};

/// Long side of the small view.
const VIEW: u32 = 1400;
/// Darker than this share of the paper's brightness counts as ink.
const DARK: f32 = 0.72;

pub struct Ink {
    pub width: usize,
    pub height: usize,
    /// How many page pixels one pixel of this view covers.
    pub scale: f32,
    pub dark: Vec<bool>,
}

/// A connected group of ink pixels.
#[derive(Debug, Clone)]
pub struct Blob {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
    pub pixels: Vec<u32>,
}

impl Blob {
    pub fn width(&self) -> usize {
        self.x1 - self.x0 + 1
    }
    pub fn height(&self) -> usize {
        self.y1 - self.y0 + 1
    }
}

impl Ink {
    /// The view at a reduced size.
    pub fn small(page: &RgbImage) -> Ink {
        Self::small_with_gray(page).0
    }

    pub fn small_with_gray(page: &RgbImage) -> (Ink, GrayImage) {
        let scale = (page.width().max(page.height()) as f32 / VIEW as f32).max(1.0);
        let (w, h) = ((page.width() as f32 / scale) as u32, (page.height() as f32 / scale) as u32);
        let gray =
            image::imageops::grayscale(&if scale > 1.0 { thumbnail(page, w.max(1), h.max(1)) } else { page.clone() });
        (Ink { scale, ..Ink::of(&gray) }, gray)
    }

    /// The view at full size.
    pub fn of(gray: &GrayImage) -> Ink {
        let paper = paper_of(gray);
        let paper = image::imageops::resize(&paper, gray.width(), gray.height(), FilterType::Triangle);
        let dark = gray.iter().zip(paper.iter()).map(|(g, p)| (*g as f32) < DARK * *p as f32).collect();
        Ink { width: gray.width() as usize, height: gray.height() as usize, scale: 1.0, dark }
    }

    pub fn blobs(&self) -> Vec<Blob> {
        let (w, h) = (self.width, self.height);
        let mut left = self.dark.clone();
        let mut out = Vec::new();
        for start in 0..w * h {
            if !left[start] {
                continue;
            }
            left[start] = false;
            let mut pixels = vec![start as u32];
            let mut next = 0;
            let mut b = Blob { x0: w, y0: h, x1: 0, y1: 0, pixels: Vec::new() };
            while next < pixels.len() {
                let i = pixels[next] as usize;
                next += 1;
                let (x, y) = (i % w, i / w);
                (b.x0, b.x1) = (b.x0.min(x), b.x1.max(x));
                (b.y0, b.y1) = (b.y0.min(y), b.y1.max(y));
                for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                    for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                        let n = ny * w + nx;
                        if left[n] {
                            left[n] = false;
                            pixels.push(n as u32);
                        }
                    }
                }
            }
            b.pixels = pixels;
            out.push(b);
        }
        out
    }

    /// Takes away long marks that touch the edge of the picture: the scanner's dark borders and
    /// the shadow of the binding. Letters cut by the edge are far smaller and stay.
    pub fn without_edges(mut self) -> Ink {
        let long = self.width.min(self.height) / 8;
        for b in self.blobs() {
            if self.touches_edge(&b) && b.width().max(b.height()) > long {
                b.pixels.iter().for_each(|i| self.dark[*i as usize] = false);
            }
        }
        self
    }

    pub fn touches_edge(&self, b: &Blob) -> bool {
        b.x0 == 0 || b.y0 == 0 || b.x1 + 1 == self.width || b.y1 + 1 == self.height
    }

    /// The usual height of a word or letter group, or `None` on a page without text.
    pub fn letter_height(blobs: &[Blob]) -> Option<f32> {
        let mut heights: Vec<usize> =
            blobs.iter().filter(|b| b.pixels.len() > 12 && b.width() < 30 * b.height()).map(Blob::height).collect();
        if heights.len() < 5 {
            return None;
        }
        heights.sort_unstable();
        Some(heights[heights.len() * 2 / 3] as f32)
    }
}
