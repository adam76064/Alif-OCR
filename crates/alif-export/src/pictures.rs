//! Saves page pictures: as one PDF, with or without text to search, or as a folder of pictures.

use alif_core::bidi::visual_from_logical;
use alif_core::{BBox, Page};
use anyhow::{Context, Result};
use image::codecs::jpeg::JpegEncoder;
use image::{GrayImage, ImageDecoder, ImageFormat, ImageReader, RgbImage};
use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufWriter, Cursor, Write};
use std::path::{Path, PathBuf};

const QUALITY: u8 = 85;

/// What a page needs to look right: the smallest kind that loses nothing.
enum Kind {
    BlackWhite,
    Gray,
    Colour,
}

fn kind(page: &RgbImage) -> Kind {
    if page.pixels().all(|p| p.0 == [0; 3] || p.0 == [255; 3]) {
        Kind::BlackWhite
    } else if page.pixels().filter(|p| p.0.iter().max().unwrap() - p.0.iter().min().unwrap() > 40).count() * 5000
        < page.len() / 3
    {
        Kind::Gray
    } else {
        Kind::Colour
    }
}

/// Writes a PDF page by page, so a long book never has to fit in memory.
///
/// Nothing appears at `path` until [`PicturePdf::finish`], so a stopped job leaves no broken file.
pub struct PicturePdf {
    out: BufWriter<tempfile::NamedTempFile>,
    path: PathBuf,
    at: usize,
    /// Where each object starts. Objects 1 and 2 are the catalogue and the page list.
    objects: Vec<usize>,
    pages: Vec<usize>,
    /// The font of the text, once there is any.
    font: Option<usize>,
}

/// A new file in the folder of `path`, which takes its name only when it is whole.
pub(crate) fn beside(path: &Path) -> Result<tempfile::NamedTempFile> {
    let folder = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = tempfile::Builder::new();
    // Temporary files are private by default; the finished one should be like any other file.
    #[cfg(unix)]
    builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o666));
    builder.tempfile_in(folder).with_context(|| format!("cannot save {}", path.display()))
}

impl PicturePdf {
    pub fn create(path: &Path) -> Result<Self> {
        let file = beside(path)?;
        let mut pdf = Self {
            out: BufWriter::new(file),
            path: path.into(),
            at: 0,
            objects: vec![0, 0],
            pages: Vec::new(),
            font: None,
        };
        pdf.put(b"%PDF-1.5\n%\xe2\xe3\xcf\xd3\n")?;
        Ok(pdf)
    }

    /// `points_per_pixel` sets the paper size: 72 points are one inch.
    pub fn add(&mut self, page: &RgbImage, points_per_pixel: f32) -> Result<()> {
        let (w, h) = page.dimensions();
        let (colours, bits, filter, data) = match kind(page) {
            Kind::BlackWhite => ("DeviceGray", 1, "FlateDecode", pack(page)?),
            Kind::Gray => ("DeviceGray", 8, "DCTDecode", jpeg(|e| e.encode_image(&image::imageops::grayscale(page)))?),
            Kind::Colour => ("DeviceRGB", 8, "DCTDecode", jpeg(|e| e.encode_image(page))?),
        };
        let look = format!("/ColorSpace /{colours} /BitsPerComponent {bits} /Filter /{filter}");
        self.page((w, h), points_per_pixel, &look, &data, "")
    }

    /// Adds a grey or colour JPEG as it is, with its text hidden behind it to be searched and copied.
    pub fn add_read(&mut self, jpeg: &[u8], page: &Page, points_per_pixel: f32) -> Result<()> {
        let colours = match ImageReader::with_format(Cursor::new(jpeg), ImageFormat::Jpeg).into_decoder() {
            Ok(picture) if picture.color_type().channel_count() == 1 => "DeviceGray",
            Ok(_) => "DeviceRGB",
            Err(e) => return Err(e).context("a saved page image is damaged"),
        };
        let look = format!("/ColorSpace /{colours} /BitsPerComponent 8 /Filter /DCTDecode");
        let text = hidden_text(page, points_per_pixel);
        self.page((page.width, page.height), points_per_pixel, &look, jpeg, &text)
    }

    fn page(&mut self, (w, h): (u32, u32), scale: f32, look: &str, picture: &[u8], text: &str) -> Result<()> {
        let font = match (text.is_empty(), self.font) {
            (true, _) => String::new(),
            (false, Some(font)) => format!("/Font << /F {font} 0 R >> "),
            (false, None) => format!("/Font << /F {} 0 R >> ", self.add_font()?),
        };
        let picture =
            self.object(&format!("/Type /XObject /Subtype /Image /Width {w} /Height {h} {look}"), Some(picture))?;
        let (pw, ph) = (w as f32 * scale, h as f32 * scale);
        let drawing = format!("{text}{pw:.2} 0 0 {ph:.2} 0 0 cm /P Do");
        let drawing = self.object("/Filter /FlateDecode", Some(&deflate(drawing.as_bytes())?))?;
        let page = self.object(
            &format!(
                "/Type /Page /Parent 2 0 R /MediaBox [0 0 {pw:.2} {ph:.2}] /Resources << {font}/XObject << /P {picture} 0 R >> >> /Contents {drawing} 0 R"
            ),
            None,
        )?;
        self.pages.push(page);
        Ok(())
    }

    /// A font whose every letter is empty. It only tells which letter stands where.
    fn add_font(&mut self) -> Result<usize> {
        let file = empty_font();
        let entries = format!("/Filter /FlateDecode /Length1 {}", file.len());
        let file = self.object(&entries, Some(&deflate(&file)?))?;
        let about = self.object(
            &format!(
                "/Type /FontDescriptor /FontName /Empty /Flags 4 /FontBBox [0 -250 500 750] /ItalicAngle 0 /Ascent 750 /Descent -250 /CapHeight 750 /StemV 80 /FontFile2 {file} 0 R"
            ),
            None,
        )?;
        let glyphs = self.object("/Filter /FlateDecode", Some(&deflate(&[0; 1 << 17])?))?;
        let letters = self.object(
            &format!(
                "/Type /Font /Subtype /CIDFontType2 /BaseFont /Empty /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /DW 500 /FontDescriptor {about} 0 R /CIDToGIDMap {glyphs} 0 R"
            ),
            None,
        )?;
        // The codes are Unicode itself. A range may not run over the end of a first byte.
        let ranges: Vec<String> = (0..=255).map(|b| format!("<{b:02X}00> <{b:02X}FF> <{b:02X}00>")).collect();
        let ranges: String =
            ranges.chunks(100).map(|c| format!("{} beginbfrange\n{}\nendbfrange\n", c.len(), c.join("\n"))).collect();
        let map = format!(
            "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n{ranges}endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend"
        );
        let map = self.object("/Filter /FlateDecode", Some(&deflate(map.as_bytes())?))?;
        let font = self.object(
            &format!(
                "/Type /Font /Subtype /Type0 /BaseFont /Empty /Encoding /Identity-H /DescendantFonts [{letters} 0 R] /ToUnicode {map} 0 R"
            ),
            None,
        )?;
        self.font = Some(font);
        Ok(font)
    }

    pub fn finish(mut self) -> Result<()> {
        self.objects[0] = self.at;
        self.put(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n")?;
        self.objects[1] = self.at;
        let kids: String = self.pages.iter().map(|p| format!("{p} 0 R ")).collect();
        let count = self.pages.len();
        self.put(format!("2 0 obj\n<< /Type /Pages /Count {count} /Kids [{kids}] >>\nendobj\n").as_bytes())?;
        let start = self.at;
        let size = self.objects.len() + 1;
        let places: String = self.objects.iter().map(|o| format!("{o:010} 00000 n \n")).collect();
        self.put(
            format!(
                "xref\n0 {size}\n0000000000 65535 f \n{places}trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n"
            )
            .as_bytes(),
        )?;
        let file = self.out.into_inner().map_err(|e| e.into_error())?;
        file.persist(&self.path).with_context(|| format!("cannot save {}", self.path.display()))?;
        Ok(())
    }

    fn object(&mut self, entries: &str, data: Option<&[u8]>) -> Result<usize> {
        self.objects.push(self.at);
        let number = self.objects.len();
        match data {
            Some(data) => {
                self.put(format!("{number} 0 obj\n<< {entries} /Length {} >>\nstream\n", data.len()).as_bytes())?;
                self.put(data)?;
                self.put(b"\nendstream\nendobj\n")?;
            }
            None => self.put(format!("{number} 0 obj\n<< {entries} >>\nendobj\n").as_bytes())?,
        }
        Ok(number)
    }

    fn put(&mut self, bytes: &[u8]) -> Result<()> {
        self.out.write_all(bytes)?;
        self.at += bytes.len();
        Ok(())
    }
}

/// A part of a page picture, as a JPEG of its own.
pub fn cut(page: &[u8], place: &BBox) -> Result<Vec<u8>> {
    let page = image::load_from_memory(page).context("a saved page image is damaged")?;
    let (x, y) = (place.x0.max(0.0) as u32, place.y0.max(0.0) as u32);
    let (x, y) = (x.min(page.width() - 1), y.min(page.height() - 1));
    let part = page.crop_imm(x, y, (place.width() as u32).max(1), (place.height() as u32).max(1));
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 92).encode_image(&part)?;
    Ok(jpeg)
}

/// A page made small, as a JPEG of this many pixels across.
pub fn small(page: &[u8], width: u32) -> Result<Vec<u8>> {
    let page = image::load_from_memory(page).context("a saved page image is damaged")?;
    let height = (page.height() * width / page.width().max(1)).clamp(1, 4 * width);
    let mut jpeg = Vec::new();
    // `thumbnail_exact` takes the mean of what it leaves out, so that thin letters stay visible.
    let small = image::DynamicImage::ImageRgb8(page.thumbnail_exact(width, height).into_rgb8());
    JpegEncoder::new_with_quality(&mut jpeg, 75).encode_image(&small)?;
    Ok(jpeg)
}

/// Saves one page as `001.png`, `002.jpg`... in `folder`. Black and white pages become PNG.
pub fn write_picture(page: &RgbImage, folder: &Path, number: usize) -> Result<()> {
    let (ending, data) = match kind(page) {
        Kind::BlackWhite => {
            let mut png = std::io::Cursor::new(Vec::new());
            image::imageops::grayscale(page).write_to(&mut png, image::ImageFormat::Png)?;
            ("png", png.into_inner())
        }
        Kind::Gray => ("jpg", jpeg(|e| e.encode_image(&image::imageops::grayscale(page)))?),
        Kind::Colour => ("jpg", jpeg(|e| e.encode_image(page))?),
    };
    let path = folder.join(format!("{number:03}.{ending}"));
    // Never write over a picture that is already there.
    let mut file = File::create_new(&path).with_context(|| format!("cannot save {}", path.display()))?;
    Ok(file.write_all(&data)?)
}

fn jpeg(encode: impl FnOnce(&mut JpegEncoder<&mut Vec<u8>>) -> image::ImageResult<()>) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    encode(&mut JpegEncoder::new_with_quality(&mut data, QUALITY))?;
    Ok(data)
}

/// Every line where it stands on the page, spread over its width. The letters go from left to right as
/// printed, because programs that copy text from a PDF turn Arabic round themselves.
fn hidden_text(page: &Page, scale: f32) -> String {
    let mut out = String::new();
    for line in page.lines.iter().filter(|l| !l.text.trim().is_empty()) {
        let printed = visual_from_logical(line.text.trim());
        // Letters outside the first plane of Unicode have no code here.
        let codes: Vec<u16> = printed.chars().map(|c| u16::try_from(c as u32).unwrap_or(0xFFFD)).collect();
        let b = &line.bbox;
        let size = (b.height() * scale * 0.8).max(1.0);
        let stretch = 100.0 * b.width() * scale / (0.5 * size * codes.len() as f32);
        let (x, y) = (b.x0 * scale, (page.height as f32 - b.y1 + 0.2 * b.height()) * scale);
        let codes: String = codes.iter().map(|c| format!("{c:04X}")).collect();
        let _ = writeln!(out, "BT 3 Tr /F {size:.2} Tf {stretch:.2} Tz {x:.2} {y:.2} Td <{codes}> Tj ET");
    }
    out
}

/// The smallest TrueType font there can be, with one empty letter.
fn empty_font() -> Vec<u8> {
    let words = |w: &[u16]| w.iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<u8>>();
    let head =
        words(&[1, 0, 1, 0, 0, 0, 0x5F0F, 0x3CF5, 0, 1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 500, 750, 0, 8, 2, 0, 0]);
    let hhea = words(&[1, 0, 750, 0xFF06, 0, 500, 0, 0, 500, 1, 0, 0, 0, 0, 0, 0, 0, 1]);
    let maxp = words(&[1, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]);
    // Tables go in the order of their names.
    let tables = [
        ("glyf", vec![0; 4]),
        ("head", head),
        ("hhea", hhea),
        ("hmtx", words(&[500, 0])),
        ("loca", words(&[0, 0])),
        ("maxp", maxp),
    ];
    let sum = |t: &[u8]| {
        t.chunks(4).fold(0u32, |sum, c| {
            let mut four = [0; 4];
            four[..c.len()].copy_from_slice(c);
            sum.wrapping_add(u32::from_be_bytes(four))
        })
    };
    let mut font = words(&[1, 0, tables.len() as u16, 64, 2, 32]);
    let mut at = 12 + 16 * tables.len();
    let mut head_at = 0;
    for (name, table) in &tables {
        if *name == "head" {
            head_at = at;
        }
        font.extend(name.as_bytes());
        [sum(table), at as u32, table.len() as u32].iter().for_each(|v| font.extend(v.to_be_bytes()));
        at += table.len().next_multiple_of(4);
    }
    for (_, table) in tables {
        font.extend(&table);
        font.resize(font.len().next_multiple_of(4), 0);
    }
    let whole = 0xB1B0_AFBAu32.wrapping_sub(sum(&font));
    font[head_at + 8..head_at + 12].copy_from_slice(&whole.to_be_bytes());
    font
}

fn deflate(data: &[u8]) -> Result<Vec<u8>> {
    let mut out = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    out.write_all(data)?;
    Ok(out.finish()?)
}

/// Eight pixels to a byte, then compressed.
fn pack(page: &RgbImage) -> Result<Vec<u8>> {
    let gray: GrayImage = image::imageops::grayscale(page);
    let bytes = |row: &[u8]| -> Vec<u8> {
        row.chunks(8)
            .map(|c| c.iter().enumerate().fold(0, |byte, (i, v)| byte | (((*v > 127) as u8) << (7 - i))))
            .collect()
    };
    deflate(&gray.as_raw().chunks(page.width() as usize).flat_map(bytes).collect::<Vec<u8>>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    #[test]
    fn an_unfinished_pdf_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("كتاب.pdf");
        let page = RgbImage::from_pixel(20, 30, Rgb([255; 3]));
        let mut pdf = PicturePdf::create(&path).unwrap();
        pdf.add(&page, 1.0).unwrap();
        drop(pdf);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);

        let mut pdf = PicturePdf::create(&path).unwrap();
        pdf.add(&page, 1.0).unwrap();
        pdf.add(&RgbImage::from_pixel(20, 30, Rgb([200, 20, 20])), 1.0).unwrap();
        pdf.finish().unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/Count 2") && text.contains("DeviceRGB") && text.contains("/BitsPerComponent 1 "));
    }

    #[test]
    fn the_empty_font_adds_up() {
        let font = empty_font();
        let sum = font.chunks(4).fold(0u32, |s, c| s.wrapping_add(u32::from_be_bytes(c.try_into().unwrap())));
        assert_eq!(sum, 0xB1B0_AFBA);
    }

    #[test]
    fn text_stands_where_its_line_is() {
        let line = alif_core::Line::new(alif_core::BBox::new(10., 20., 110., 40.), "باب 12");
        let page = Page { index: 0, width: 200, height: 100, lines: vec![line] };
        let text = hidden_text(&page, 0.5);
        // Printed from left to right: the number, a space, then the word from its last letter.
        assert_eq!(text, "BT 3 Tr /F 8.00 Tf 208.33 Tz 5.00 32.00 Td <003100320020062806270628> Tj ET\n");
    }

    #[test]
    fn pictures_never_replace_others() {
        let dir = tempfile::tempdir().unwrap();
        let page = RgbImage::from_pixel(20, 30, Rgb([90; 3]));
        write_picture(&page, dir.path(), 1).unwrap();
        assert!(dir.path().join("001.jpg").exists());
        assert!(write_picture(&page, dir.path(), 1).is_err());
    }
}
