use crate::ink::{Blob, Ink};
use crate::paper::fill_colour;
use image::RgbImage;

/// Removes tiny marks with no text near them. Arabic dots, tashkeel and full stops always sit
/// close to a letter, and the dots of a dotted line stand in a row, so neither is touched.
pub fn remove(page: &mut RgbImage) {
    let ink = Ink::of(&image::imageops::grayscale(page));
    let blobs = ink.blobs();
    let Some(letter) = Ink::letter_height(&blobs) else { return };
    let tiny = |size: usize| (size as f32) < 0.35 * letter;
    let (specks, others): (Vec<_>, Vec<_>) = blobs.into_iter().partition(|b| tiny(b.width()) && tiny(b.height()));

    // Mark the surroundings of everything that is not tiny on a coarse grid.
    let cell = (letter / 4.0).max(1.0) as usize;
    let (gw, gh) = (ink.width / cell + 1, ink.height / cell + 1);
    let mut near = vec![false; gw * gh];
    for i in others.iter().flat_map(|b| &b.pixels) {
        near[(*i as usize / ink.width / cell) * gw + *i as usize % ink.width / cell] = true;
    }
    let fill = fill_colour(page);
    const REACH: usize = 6; // cells: one and a half letters
    let middle = |b: &Blob| ((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0);
    for s in &specks {
        let (cx, cy) = ((s.x0 + s.x1) / 2 / cell, (s.y0 + s.y1) / 2 / cell);
        let beside = (cy.saturating_sub(REACH)..(cy + REACH + 1).min(gh))
            .any(|y| near[y * gw + cx.saturating_sub(REACH)..y * gw + (cx + REACH + 1).min(gw)].contains(&true));
        let (x, y) = middle(s);
        let in_row = || {
            specks.iter().map(middle).any(|(ox, oy)| {
                let along = (ox - x).abs();
                along > 0.0 && along < 2.0 * letter && (oy - y).abs() < 0.3 * letter
            })
        };
        if beside || in_row() {
            continue;
        }
        for y in s.y0.saturating_sub(1)..=(s.y1 + 1).min(ink.height - 1) {
            for x in s.x0.saturating_sub(1)..=(s.x1 + 1).min(ink.width - 1) {
                page.put_pixel(x as u32, y as u32, fill);
            }
        }
    }
}
