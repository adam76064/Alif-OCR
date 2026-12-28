//! Small things the line finder and the readers pass over: the dash before the words of a speaker, the dot before an
//! entry of a list, and numbers that stand alone or are printed in white.

use crate::image_ops::percentile;
use crate::page::Found;
use alif_clean::{Blob, Ink};
use alif_core::bidi::is_rtl;
use alif_core::BBox;
use image::imageops::crop_imm;
use image::GrayImage;

pub(crate) const DASH: &str = "-";
const DOT: &str = "•";

/// A part of the page in black and white. Its blobs are counted from the corner of the part.
fn ink(image: &GrayImage, part: &BBox) -> Option<(Ink, f32, f32)> {
    let (x0, y0) = (part.x0.max(0.0) as u32, part.y0.max(0.0) as u32);
    let (x1, y1) = ((part.x1.max(0.0) as u32).min(image.width()), (part.y1.max(0.0) as u32).min(image.height()));
    if x1 < x0 + 4 || y1 < y0 + 4 {
        return None;
    }
    let cut = crop_imm(image, x0, y0, x1 - x0, y1 - y0).to_image();
    let (light, dark) = (percentile(&cut, 90.0), percentile(&cut, 1.0));
    if light - dark < 40.0 {
        return None;
    }
    let limit = light - 0.45 * (light - dark);
    let dark = cut.iter().map(|&v| (v as f32) < limit).collect();
    let (width, height) = (cut.width() as usize, cut.height() as usize);
    Some((Ink { width, height, scale: 1.0, dark }, x0 as f32, y0 as f32))
}

/// Gives lines back the dash or dot they begin with. `size` is the usual height of a line.
pub(crate) fn add_signs(image: &GrayImage, lines: &mut [Found], size: f32) {
    let boxes: Vec<BBox> = lines.iter().map(|l| l.bbox).collect();
    let mut found: Vec<(usize, &str, bool, BBox)> = Vec::new();
    for (i, line) in lines.iter_mut().enumerate() {
        plain_dash(line);
        // A line that begins with a number or a mark has nothing before it.
        let bare = line.text.chars().next().is_some_and(char::is_alphabetic) && !is_entry(&line.text);
        if bare && is_rtl(&line.text) {
            found.extend(sign_before(image, &line.bbox, &boxes, size).map(|(sign, far, place)| (i, sign, far, place)));
        }
    }
    let all = found.clone();
    for (i, sign, far, place) in found {
        // A mark far from the text can be dirt. Those of a list stand under each other.
        let company = |f: &&(usize, &str, bool, BBox)| f.1 == sign && (f.3.x0 - place.x0).abs() < 0.3 * size;
        if far && all.iter().filter(company).count() < 2 {
            continue;
        }
        let line = &mut lines[i];
        let words = line.text.split_whitespace().count();
        if line.words.len() == words {
            line.words.insert(0, (place.x0, place.x1));
        }
        line.text = format!("{sign} {}", line.text);
        line.doubts.iter_mut().for_each(|d| *d += 1);
        if sign == DASH {
            line.bbox.x1 = line.bbox.x1.max(place.x1);
        }
    }
}

/// The dash of a speaker is read as a lengthened letter or an equals sign, too.
fn plain_dash(line: &mut Found) {
    if let Some(rest) = ["ـ ", "= ", "– ", "— "].iter().find_map(|sign| line.text.strip_prefix(sign)) {
        if rest.chars().next().is_some_and(char::is_alphabetic) && is_rtl(rest) {
            line.text = format!("{DASH} {rest}");
        }
    }
}

/// The sign at the right end of a line of Arabic or a little before it, and whether it is far from the words.
fn sign_before(image: &GrayImage, line: &BBox, all: &[BBox], size: f32) -> Option<(&'static str, bool, BBox)> {
    let other = |b: &&BBox| *b != line && b.overlap_y(line) > 0.3 * b.height().min(line.height()) && b.x0 >= line.x1;
    let end = all.iter().filter(other).map(|b| b.x0).fold(line.x1 + 2.2 * size, f32::min);
    // A little more than the line, so that the edge of something larger is seen as such.
    let more = 0.4 * size;
    let part = BBox::new(line.x1 - 2.5 * size, line.y0 - more, end, line.y1 + more);
    let (ink, left, top) = ink(image, &part)?;
    let least = (size / 14.0).powi(2);
    let middle = |b: &Blob| (top + (b.y0 + b.y1 + 1) as f32 / 2.0 - line.y0) / line.height();
    // The ends of letters above and below reach into the line.
    let outside = |b: &Blob| !(0.2..0.85).contains(&middle(b)) && (b.height() as f32) < 0.8 * size;
    let blobs: Vec<Blob> = ink.blobs().into_iter().filter(|b| b.pixels.len() as f32 > least && !outside(b)).collect();
    let sign = blobs.iter().max_by_key(|b| b.x1).filter(|b| !ink.touches_edge(b))?;
    // Shade and dirt come in crowds, a sign has clear paper around it.
    let next = blobs.iter().filter(|b| !std::ptr::eq(*b, sign)).map(|b| b.x1).max()?;
    let gap = sign.x0 as f32 - next as f32;
    let (w, h) = (sign.width() as f32, sign.height() as f32);
    let middle = middle(sign);
    let full = sign.pixels.len() as f32 / (w * h);
    let dash = w > 1.45 * h && w > 0.14 * size && w < 0.9 * size && h < 0.2 * size && (0.3..0.8).contains(&middle);
    let dot = w < 1.45 * h && h < 1.4 * w && h > 0.12 * size && h < 0.4 * size && full > 0.65 && gap > 0.4 * size;
    let place =
        BBox::new(left + sign.x0 as f32, top + sign.y0 as f32, left + sign.x1 as f32 + 1.0, top + sign.y1 as f32 + 1.0);
    if dash && gap > 0.08 * size && full > 0.65 {
        Some((DASH, gap > 0.5 * size, place))
    } else if dot && (0.3..0.7).contains(&middle) {
        Some((DOT, true, place))
    } else {
        None
    }
}

/// The black plates in a small picture, on which a number can be printed in white.
pub(crate) fn plates(image: &GrayImage, picture: &BBox, size: f32) -> Vec<BBox> {
    let around = BBox::new(picture.x0 - 4.0, picture.y0 - 4.0, picture.x1 + 4.0, picture.y1 + 4.0);
    let Some((ink, left, top)) = ink(image, &around) else { return Vec::new() };
    let plate = |b: &Blob| {
        let (w, h) = (b.width() as f32, b.height() as f32);
        let full = b.pixels.len() as f32 / (w * h);
        (0.7 * size..3.0 * size).contains(&h) && w > 0.7 * h && w < 8.0 * size && (0.55..0.97).contains(&full)
    };
    let place = |b: Blob| {
        // Inside its edge, so that no paper is around the number.
        let edge = 2.0;
        BBox::new(
            left + b.x0 as f32 + edge,
            top + b.y0 as f32 + edge,
            left + b.x1 as f32 - edge,
            top + b.y1 as f32 - edge,
        )
    };
    ink.blobs().into_iter().filter(plate).map(place).collect()
}

/// Whether this is a page number, with or without dashes around it.
pub(crate) fn is_number(text: &str) -> bool {
    text.chars().any(char::is_numeric)
        && text.chars().all(|c| c.is_numeric() || c.is_whitespace() || "-ـ–—.()[]".contains(c))
}

/// A number between dashes, of which one was read as something else: «- ٣ .» is «- ٣ -».
pub(crate) fn between_dashes(text: &str) -> Option<String> {
    let dash = |c: char| "-ـ–—".contains(c);
    let (first, last) = (text.chars().next()?, text.chars().last()?);
    if !is_number(text) || !(dash(first) && (last == '.' || dash(last)) || first == '.' && dash(last)) {
        return None;
    }
    let number: String = text.chars().filter(|c| c.is_numeric()).collect();
    Some(format!("- {number} -"))
}

/// Whether a line begins as what somebody says does.
pub(crate) fn begins_with_dash(text: &str) -> bool {
    text.strip_prefix(DASH).is_some_and(|rest| rest.starts_with(' '))
}

/// Whether a text begins like an entry of a list by letters: «ب - …» or "(b) …".
pub(crate) fn is_entry(text: &str) -> bool {
    let mut words = text.split_whitespace();
    let (Some(first), second) = (words.next(), words.next()) else { return false };
    let mut letters = text.chars();
    let bracketed = letters.next() == Some('(') && letters.next().is_some_and(char::is_alphabetic);
    if bracketed && letters.next() == Some(')') {
        return true;
    }
    let sign = |c: char| "()-ـ–.".contains(c);
    let bare = first.trim_matches(sign);
    bare.chars().count() == 1
        && bare.chars().all(char::is_alphabetic)
        && (first.ends_with([')', '-', '–']) || second.is_some_and(|s| s.chars().all(|c| "-–".contains(c))))
}

/// Parts a page number from the title it was read together with, and takes out «ﷺﷺﷺ», as which ornaments are read.
pub(crate) fn tidy(line: &mut Found) {
    let digits = line.text.chars().take_while(|c| c.is_numeric() || *c == '.').count();
    let letters = line.text.chars().skip(digits).take_while(|c| c.is_alphabetic()).count();
    let ornament = |w: &str| w.chars().count() > 1 && w.chars().all(|c| c == 'ﷺ');
    if digits > 0 && letters > 2 && is_rtl(&line.text) {
        let (number, title): (String, String) =
            (line.text.chars().take(digits).collect(), line.text.chars().skip(digits).collect());
        let first = line.doubts.contains(&0);
        line.doubts.iter_mut().for_each(|d| *d += 1);
        if first {
            line.doubts.insert(0, 0);
        }
        line.text = format!("{number} {title}");
        line.words.clear();
    }
    let words: Vec<&str> = line.text.split_whitespace().collect();
    let kept = words.iter().rposition(|w| !ornament(w)).map_or(0, |k| k + 1);
    if kept < words.len() {
        line.text = words[..kept].join(" ");
        line.doubts.retain(|d| (*d as usize) < kept);
        line.words.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Luma;

    fn page(ink: &[[u32; 4]]) -> GrayImage {
        GrayImage::from_fn(600, 200, |x, y| {
            let dark = ink.iter().any(|[x0, y0, x1, y1]| (*x0..*x1).contains(&x) && (*y0..*y1).contains(&y));
            Luma([if dark { 20 } else { 240 }])
        })
    }

    fn line(y: f32, text: &str) -> Found {
        let bbox = BBox::new(100., y, 400., y + 40.);
        let words = vec![(300., 380.), (100., 200.)];
        Found { bbox, text: text.into(), confidence: 1., doubts: vec![1], guesses: Vec::new(), words, role: None }
    }

    #[test]
    fn a_dash_before_a_line_is_seen() {
        let words = [100, 10, 370, 40];
        let mut lines = [line(5., "نعم خرج")];
        add_signs(&page(&[words, [378, 23, 392, 27]]), &mut lines, 40.);
        assert_eq!((lines[0].text.as_str(), &lines[0].doubts[..], lines[0].words.len()), ("- نعم خرج", &[2][..], 3));
        let mut lines = [line(5., "نعم خرج")];
        add_signs(&page(&[words]), &mut lines, 40.);
        assert_eq!(lines[0].text, "نعم خرج");
        let mut lines = [line(5., "= نعم"), line(5., "ـ نعم"), line(5., "= 5")];
        lines.iter_mut().for_each(plain_dash);
        assert_eq!(lines.map(|l| l.text), ["- نعم", "- نعم", "= 5"]);
    }

    #[test]
    fn only_dots_under_each_other_are_a_list() {
        let (a, b) = ([100, 10, 370, 40], [100, 110, 370, 140]);
        let dots = [[430, 20, 440, 30], [430, 120, 440, 130]];
        let mut lines = [line(5., "أول"), line(105., "ثان")];
        add_signs(&page(&[a, b, dots[0], dots[1]]), &mut lines, 40.);
        assert_eq!(lines.clone().map(|l| l.text), ["• أول", "• ثان"]);
        let mut lines = [line(5., "أول"), line(105., "ثان")];
        add_signs(&page(&[a, b, dots[0]]), &mut lines, 40.);
        assert_eq!(lines.map(|l| l.text), ["أول", "ثان"]);
    }

    #[test]
    fn a_black_plate_is_found() {
        let mut page = page(&[[50, 50, 120, 90]]);
        (70..90).for_each(|x| (60..80).for_each(|y| page.put_pixel(x, y, Luma([240]))));
        assert_eq!(plates(&page, &BBox::new(40., 40., 130., 120.), 40.), [BBox::new(52., 52., 117., 87.)]);
    }

    #[test]
    fn numbers_and_ornaments_are_parted_from_the_words() {
        let mut lines = [line(5., "١٠٤الفصل الثاني"), line(5., "مشكلة القراءة ﷺﷺﷺ"), line(5., "٣م طول")];
        lines.iter_mut().for_each(tidy);
        assert_eq!(lines[0].doubts, [2]);
        assert_eq!(lines.map(|l| l.text), ["١٠٤ الفصل الثاني", "مشكلة القراءة", "٣م طول"]);
    }

    #[test]
    fn numbers_between_dashes() {
        let read = ["- ٣ .", ". 33 -", "ـ ١ ـ", "٣", "- نعم -", "٣ .", "-32 -"].map(between_dashes);
        let some = |s: &str| Some(s.to_owned());
        assert_eq!(read, [some("- ٣ -"), some("- 33 -"), some("- ١ -"), None, None, None, some("- 32 -")]);
    }
}
