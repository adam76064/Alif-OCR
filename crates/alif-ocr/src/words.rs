//! Finds where each word of a line stands on the page, so that the window can show it.

use image::GrayImage;

/// Where something begins and ends across a line, from left to right.
pub(crate) type Span = (f32, f32);

/// The reader tells roughly where it saw the letters of each word, as parts of the width of the picture. The words
/// are parted at the widest gaps in the ink between them. Returns places in pixels of the picture.
pub(crate) fn fit(cut: &GrayImage, seen: &[Span]) -> Vec<Span> {
    let width = cut.width() as usize;
    let mut out = vec![(0.0, 0.0); seen.len()];
    if width == 0 || seen.is_empty() {
        return out;
    }
    let ink = ink(cut);
    let column = |part: f32| ((part * width as f32) as usize).min(width - 1);
    let mut order: Vec<usize> = (0..seen.len()).collect();
    order.sort_by(|&a, &b| (seen[a].0 + seen[a].1).total_cmp(&(seen[b].0 + seen[b].1)));
    let mut left = ink.iter().position(|&i| i).unwrap_or(0);
    for (n, &k) in order.iter().enumerate() {
        let Some(&next) = order.get(n + 1) else {
            let end = ink.iter().rposition(|&i| i).map_or(width, |i| i + 1);
            out[k] = (left as f32, end.max(left + 1) as f32);
            break;
        };
        let from = column(seen[k].1).max(left);
        let to = column(seen[next].0).max(from + 1).min(width);
        let (start, end) = widest_gap(&ink[from..to])
            .map_or_else(|| ((from + to) / 2, (from + to) / 2), |(a, b)| (from + a, from + b));
        out[k] = (left as f32, start.max(left + 1) as f32);
        left = end.max(left + 1).min(width - 1);
    }
    out
}

/// The columns that have some ink.
fn ink(cut: &GrayImage) -> Vec<bool> {
    let (w, h) = (cut.width() as usize, cut.height() as usize);
    let (dark, light) = cut.as_raw().iter().fold((255u8, 0u8), |(a, b), &v| (a.min(v), b.max(v)));
    let limit = dark as f32 + 0.45 * (light - dark) as f32;
    let mut count = vec![0usize; w];
    for row in cut.as_raw().chunks_exact(w) {
        count.iter_mut().zip(row).for_each(|(c, &v)| *c += usize::from((v as f32) < limit));
    }
    let least = (h / 40).max(1);
    count.into_iter().map(|c| c >= least).collect()
}

fn widest_gap(ink: &[bool]) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    let mut at = 0;
    for part in ink.chunk_by(|a, b| a == b) {
        if !part[0] && best.is_none_or(|(a, b)| part.len() > b - a) {
            best = Some((at, at + part.len()));
        }
        at += part.len();
    }
    best
}

/// Places for words of which only some are known: the others share the room between them by their length.
pub(crate) fn spread(words: &[&str], known: &[Option<Span>], whole: Span, rtl: bool) -> Vec<Span> {
    // Measured in the direction of the text, from where it begins.
    let turn = |(a, b): Span| if rtl { (whole.1 - b, whole.1 - a) } else { (a - whole.0, b - whole.0) };
    let long = |w: &str| w.chars().count() as f32 + 1.0;
    let mut out: Vec<Span> = Vec::with_capacity(words.len());
    let mut from = 0.0f32;
    let mut k = 0;
    while k < words.len() {
        if let Some(place) = known[k].map(turn) {
            out.push((place.0.max(from), place.1.max(from)));
            from = out[k].1;
            k += 1;
            continue;
        }
        let end = (k..words.len()).find(|&e| known[e].is_some()).unwrap_or(words.len());
        let to = known.get(end).copied().flatten().map_or(whole.1 - whole.0, |s| turn(s).0).max(from);
        let all: f32 = words[k..end].iter().map(|w| long(w)).sum();
        for word in &words[k..end] {
            let wide = (to - from) * long(word) / all;
            let start = out.last().map_or(from, |l| l.1.max(from));
            // The last letter's place is the gap after the word.
            out.push((start, start + wide * (long(word) - 1.0) / long(word)));
            let last = out.len() - 1;
            out[last].1 = out[last].1.min(to);
        }
        from = to;
        k = end;
    }
    out.into_iter().map(|(a, b)| if rtl { (whole.1 - b, whole.1 - a) } else { (whole.0 + a, whole.0 + b) }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Luma;

    #[test]
    fn words_are_parted_at_the_widest_gap() {
        // Two words; the left one has a small gap of its own.
        let mut cut = GrayImage::from_pixel(100, 20, Luma([240]));
        for (a, b) in [(10, 30), (33, 45), (58, 90)] {
            (a..b).for_each(|x| (5..15).for_each(|y| cut.put_pixel(x, y, Luma([20]))));
        }
        // The word on the right is read first.
        assert_eq!(fit(&cut, &[(0.6, 0.85), (0.15, 0.31)]), [(58., 90.), (10., 45.)]);
        assert_eq!(fit(&cut, &[(0.2, 0.8)]), [(10., 90.)]);
        assert_eq!(fit(&cut, &[]), []);
    }

    #[test]
    fn words_without_a_place_share_the_room_between_the_others() {
        let words = ["قال", "أبو", "بكر"];
        let known = [Some((80., 100.)), None, Some((0., 20.))];
        let out = spread(&words, &known, (0., 100.), true);
        assert_eq!((out[0], out[2]), ((80., 100.), (0., 20.)));
        assert_eq!(out[1], (35., 80.));
        let out = spread(&["ab", "cd"], &[None, None], (10., 70.), false);
        assert!(out[0].0 == 10. && out[0].1 < out[1].0 + 0.1 && out[1].1 <= 70., "{out:?}");
    }
}
