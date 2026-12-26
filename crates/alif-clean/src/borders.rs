//! Dark scan edges, binding rings and the shadow of the fold.

use crate::ink::{Blob, Ink};
use crate::paper::{fill_colour, window};
use image::{GrayImage, Luma, RgbImage};

/// Below this share of the paper's brightness an edge is solid dark and is painted out. Above it,
/// it is a shadow with readable text in it and is only lightened.
const SOLID: f32 = 0.4;

pub fn remove(page: &mut RgbImage) {
    let (ink, gray) = Ink::small_with_gray(page);
    let (w, h) = (ink.width, ink.height);
    let blobs = ink.blobs();
    let letter = Ink::letter_height(&blobs).unwrap_or(16.0);
    let reach = ((letter / 5.0) as u32).max(3);

    let mut mask = GrayImage::new(w as u32, h as u32);
    let long = w.min(h) / 8;
    let mut found = false;
    for b in blobs.iter().filter(|b| ink.touches_edge(b) && b.width().max(b.height()) > long) {
        found |= mark_thick(&mut mask, b, w, reach);
    }
    for rings in [binding(&blobs, letter, |b| b.x0 <= 2), binding(&blobs, letter, |b| b.x1 + 3 >= w)] {
        for b in rings {
            found = true;
            b.pixels.iter().for_each(|i| mask.as_mut()[*i as usize] = 255);
        }
    }
    if !found {
        return;
    }
    let mask = window(&mask, 2, u8::max);

    // The light behind the letters: letters are thinner than this window, shadows are not.
    let light = window(&window(&gray, reach + 1, u8::max), reach + 1, u8::min);
    let fill = fill_colour(page);
    let bright = 0.3 * fill[0] as f32 + 0.59 * fill[1] as f32 + 0.11 * fill[2] as f32;
    for (x, y, p) in page.enumerate_pixels_mut() {
        let sx = ((x as f32 / ink.scale) as u32).min(w as u32 - 1);
        let sy = ((y as f32 / ink.scale) as u32).min(h as u32 - 1);
        if mask.get_pixel(sx, sy)[0] == 0 {
            continue;
        }
        let light = light.get_pixel(sx, sy)[0] as f32;
        if light < SOLID * bright {
            *p = fill;
        } else {
            p.0.iter_mut().for_each(|v| *v = (*v as f32 * bright / light).min(255.0) as u8);
        }
    }
}

/// Marks the thick part of an edge mark, leaving out letters that merely touch it.
fn mark_thick(mask: &mut GrayImage, b: &Blob, width: usize, reach: u32) -> bool {
    if b.width().min(b.height()) <= 3 * reach as usize {
        b.pixels.iter().for_each(|i| mask.as_mut()[*i as usize] = 255);
        return true;
    }
    // Padded towards the picture's edge, where the mark goes on out of sight.
    let mut own = GrayImage::from_pixel(b.width() as u32, b.height() as u32, Luma([0]));
    for i in &b.pixels {
        let (x, y) = (*i as usize % width - b.x0, *i as usize / width - b.y0);
        own.put_pixel(x as u32, y as u32, Luma([255]));
    }
    let core = window(&window(&own, reach, u8::min), reach, u8::max);
    let mut any = false;
    for (x, y, p) in core.enumerate_pixels() {
        if p[0] > 0 && own.get_pixel(x, y)[0] > 0 {
            any = true;
            mask.put_pixel(x + b.x0 as u32, y + b.y0 as u32, Luma([255]));
        }
    }
    any
}

/// Rings of a bound report: a row of solid blocks along one side.
fn binding(blobs: &[Blob], letter: f32, at_side: impl Fn(&Blob) -> bool) -> Vec<&Blob> {
    let blocks: Vec<&Blob> = blobs
        .iter()
        .filter(|b| at_side(b) && b.height() as f32 > 0.8 * letter && b.height() as f32 <= 8.0 * letter)
        .filter(|b| b.pixels.len() * 10 > b.width() * b.height() * 6)
        .collect();
    let Some((first, last)) = blocks.first().zip(blocks.last()) else { return Vec::new() };
    // Lines of text cut off by the scan are not evenly solid blocks along the whole side.
    if blocks.len() >= 6 && last.y0 as f32 - first.y0 as f32 > 30.0 * letter {
        blocks
    } else {
        Vec::new()
    }
}
