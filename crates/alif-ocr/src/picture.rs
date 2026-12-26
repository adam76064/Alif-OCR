//! Opens pictures of pages: photos taken with a turned phone, and TIFF files with many pages.

use anyhow::{bail, Context, Result};
use image::{DynamicImage, ImageDecoder, ImageReader, RgbImage, RgbaImage};
use std::io::Cursor;
use std::path::Path;

/// More pages than any scan has, so a damaged file cannot send the count round in circles.
const MOST_PAGES: usize = 10_000;

/// How many pages a picture file has. Only TIFF files can have more than one.
pub fn page_count(path: &Path) -> Result<usize> {
    let tiff = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("tif") || e.eq_ignore_ascii_case("tiff"));
    if !tiff {
        return Ok(1);
    }
    let bytes = std::fs::read(path).with_context(|| format!("this file cannot be opened: {}", path.display()))?;
    Ok(tiff_pages(&bytes).len().max(1))
}

/// Opens one page of a picture file, counted from 0, the right way up. Clear parts become white paper.
pub fn open_picture(path: &Path, page: usize) -> Result<RgbImage> {
    let mut bytes = std::fs::read(path).with_context(|| format!("this file cannot be opened: {}", path.display()))?;
    if let Some(place) = tiff_pages(&bytes).get(page).copied() {
        // The start of the file says where its first page is, so another page can be put first.
        let place = if bytes[0] == b'I' { place.to_le_bytes() } else { place.to_be_bytes() };
        bytes[4..8].copy_from_slice(&place);
    }
    let decode = || -> image::ImageResult<(DynamicImage, bool)> {
        let mut decoder = ImageReader::new(Cursor::new(&bytes)).with_guessed_format()?.into_decoder()?;
        let turn = decoder.orientation()?;
        let mut image = DynamicImage::from_decoder(decoder)?;
        let cut_short = is_cut_short(&bytes, &image);
        image.apply_orientation(turn);
        Ok((image, cut_short))
    };
    let (image, cut_short) = decode().with_context(|| format!("this picture is damaged: {}", path.display()))?;
    if cut_short {
        bail!("this picture is incomplete: {}", path.display());
    }
    if !image.color().has_alpha() {
        return Ok(image.into_rgb8());
    }
    Ok(on_white(&image.into_rgba8()))
}

/// Makes clear parts white paper.
pub fn on_white(pixels: &RgbaImage) -> RgbImage {
    RgbImage::from_fn(pixels.width(), pixels.height(), |x, y| {
        let [r, g, b, a] = pixels.get_pixel(x, y).0;
        image::Rgb([r, g, b].map(|v| ((v as u32 * a as u32 + 255 * (255 - a as u32)) / 255) as u8))
    })
}

/// Whether a JPEG stops before its end, as after a broken download. The part that did not arrive is one
/// flat colour. Some programs only forget the end mark, so both must be true.
fn is_cut_short(bytes: &[u8], image: &DynamicImage) -> bool {
    let last = |mark: [u8; 2]| bytes.windows(2).rposition(|w| w == mark);
    if !bytes.starts_with(&[0xFF, 0xD8]) || last([0xFF, 0xD9]) > last([0xFF, 0xDA]) {
        return false;
    }
    let grey = image.to_luma8();
    let rows = (grey.height() / 50).max(1);
    let end = &grey.as_raw()[((grey.height() - rows) * grey.width()) as usize..];
    end.iter().all(|v| v.abs_diff(end[0]) <= 1) && end[0] < 250
}

/// Where each page of a TIFF file is described. Empty for other files.
fn tiff_pages(bytes: &[u8]) -> Vec<u32> {
    let little = match bytes.get(..4) {
        Some(b"II*\0") => true,
        Some(b"MM\0*") => false,
        _ => return Vec::new(),
    };
    let short = |at: usize| {
        let b: [u8; 2] = bytes.get(at..at + 2)?.try_into().ok()?;
        Some(if little { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) } as usize)
    };
    let long = |at: usize| {
        let b: [u8; 4] = bytes.get(at..at + 4)?.try_into().ok()?;
        Some(if little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    };
    let mut out = Vec::new();
    let mut next = long(4);
    while let Some(place) = next.filter(|&p| p != 0 && !out.contains(&p) && out.len() < MOST_PAGES) {
        let Some(entries) = short(place as usize) else { break };
        out.push(place);
        next = long(place as usize + 2 + 12 * entries);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{GrayImage, Luma};

    fn encoded(image: &GrayImage, format: image::ImageFormat) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        image.write_to(&mut out, format).unwrap();
        out.into_inner()
    }

    #[test]
    fn a_turned_photo_is_set_right() {
        let jpeg = encoded(&GrayImage::from_pixel(40, 20, Luma([200])), image::ImageFormat::Jpeg);
        // The note phones add: the top of the scene is on the right of the picture.
        let exif = b"\xFF\xE1\0\x22Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.jpg");
        std::fs::write(&path, [&jpeg[..2], exif, &jpeg[2..]].concat()).unwrap();
        assert_eq!(open_picture(&path, 0).unwrap().dimensions(), (20, 40));
        std::fs::write(&path, jpeg).unwrap();
        assert_eq!(open_picture(&path, 0).unwrap().dimensions(), (40, 20));
    }

    #[test]
    fn a_half_downloaded_photo_is_refused() {
        let photo = GrayImage::from_fn(400, 400, |x, y| Luma([(x * 7 + y * 13) as u8]));
        let jpeg = encoded(&photo, image::ImageFormat::Jpeg);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.jpg");
        std::fs::write(&path, &jpeg[..jpeg.len() / 2]).unwrap();
        assert!(open_picture(&path, 0).unwrap_err().to_string().starts_with("this picture is incomplete"));
        // Without its end mark, but with every row there.
        std::fs::write(&path, &jpeg[..jpeg.len() - 2]).unwrap();
        assert!(open_picture(&path, 0).is_ok());
    }

    #[test]
    fn every_page_of_a_tiff_is_found() {
        // Two files put together: the first page's description is made to point to the second.
        let first = encoded(&GrayImage::from_pixel(10, 20, Luma([10])), image::ImageFormat::Tiff);
        let second = encoded(&GrayImage::from_pixel(30, 20, Luma([10])), image::ImageFormat::Tiff);
        let shift = first.len() as u32;
        let le = |b: &[u8], at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
        let entries = |b: &[u8], place: usize| u16::from_le_bytes([b[place], b[place + 1]]) as usize;
        let mut joined = first.clone();
        joined.extend(&second);
        let a = le(&first, 4) as usize;
        let end = a + 2 + 12 * entries(&first, a);
        let b = le(&second, 4);
        joined[end..end + 4].copy_from_slice(&(b + shift).to_le_bytes());
        // Every place written in the second description moves with it.
        let b = b as usize;
        for k in 0..entries(&second, b) {
            let at = b + 2 + 12 * k;
            let (tag, kind, count) = (entries(&second, at), entries(&second, at + 2), le(&second, at + 4));
            let size = count * [0, 1, 1, 2, 4, 8][kind.min(5)];
            if size > 4 || tag == 273 {
                let value = le(&second, at + 8) + shift;
                joined[shift as usize + at + 8..shift as usize + at + 12].copy_from_slice(&value.to_le_bytes());
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.tif");
        std::fs::write(&path, joined).unwrap();
        assert_eq!(page_count(&path).unwrap(), 2);
        assert_eq!(open_picture(&path, 0).unwrap().dimensions(), (10, 20));
        assert_eq!(open_picture(&path, 1).unwrap().dimensions(), (30, 20));
    }
}
