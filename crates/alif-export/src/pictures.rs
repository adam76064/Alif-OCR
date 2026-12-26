//! Saves page pictures without any text: as one PDF, or as a folder of pictures.

use anyhow::{Context, Result};
use image::codecs::jpeg::JpegEncoder;
use image::{GrayImage, RgbImage};
use std::fs::File;
use std::io::{BufWriter, Write};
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
}

impl PicturePdf {
    pub fn create(path: &Path) -> Result<Self> {
        let folder = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let mut builder = tempfile::Builder::new();
        // Temporary files are private by default; the finished PDF should be like any other file.
        #[cfg(unix)]
        builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o666));
        let file = builder.tempfile_in(folder).with_context(|| format!("cannot write in {}", folder.display()))?;
        let mut pdf =
            Self { out: BufWriter::new(file), path: path.into(), at: 0, objects: vec![0, 0], pages: Vec::new() };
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
        let picture = self.object(
            &format!(
                "/Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /{colours} /BitsPerComponent {bits} /Filter /{filter}"
            ),
            Some(&data),
        )?;
        let (pw, ph) = (w as f32 * points_per_pixel, h as f32 * points_per_pixel);
        let drawing = self.object("", Some(format!("{pw:.2} 0 0 {ph:.2} 0 0 cm /P Do").as_bytes()))?;
        let page = self.object(
            &format!(
                "/Type /Page /Parent 2 0 R /MediaBox [0 0 {pw:.2} {ph:.2}] /Resources << /XObject << /P {picture} 0 R >> >> /Contents {drawing} 0 R"
            ),
            None,
        )?;
        self.pages.push(page);
        Ok(())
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

/// Eight pixels to a byte, then compressed.
fn pack(page: &RgbImage) -> Result<Vec<u8>> {
    let gray: GrayImage = image::imageops::grayscale(page);
    let mut out = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    for row in gray.as_raw().chunks(page.width() as usize) {
        let bytes: Vec<u8> = row
            .chunks(8)
            .map(|c| c.iter().enumerate().fold(0, |byte, (i, v)| byte | (((*v > 127) as u8) << (7 - i))))
            .collect();
        out.write_all(&bytes)?;
    }
    Ok(out.finish()?)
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
    fn pictures_never_replace_others() {
        let dir = tempfile::tempdir().unwrap();
        let page = RgbImage::from_pixel(20, 30, Rgb([90; 3]));
        write_picture(&page, dir.path(), 1).unwrap();
        assert!(dir.path().join("001.jpg").exists());
        assert!(write_picture(&page, dir.path(), 1).is_err());
    }
}
