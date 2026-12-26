//! Looks for other copies of a picture with Google Lens.

use anyhow::{anyhow, Context, Result};
use std::time::Duration;

/// The page a browser sends a picture to for "Search with Google Lens".
const ADDRESS: &str = "https://lens.google.com/v3/upload?ep=ccm";
/// A line that does not stand in a JPEG.
const EDGE: &str = "alif-ocr-9f1c7be2d05a48c3";

/// Sends a picture, a JPEG, to Google and returns the address of the page with what it found. That page is for
/// a person to look at in a browser: Google may first ask them whether they are one.
pub fn search_picture(jpeg: &[u8], language: &str) -> Result<String> {
    let mut body = format!(
        "--{EDGE}\r\nContent-Disposition: form-data; name=\"encoded_image\"; filename=\"picture.jpg\"\r\nContent-Type: image/jpeg\r\n\r\n"
    )
    .into_bytes();
    body.extend_from_slice(jpeg);
    body.extend_from_slice(format!("\r\n--{EDGE}--\r\n").as_bytes());
    let answer = crate::lens::agent(Duration::from_secs(60))
        .post(format!("{ADDRESS}&hl={language}"))
        .config()
        .max_redirects(0)
        .max_redirects_will_error(false)
        .build()
        .header("Content-Type", format!("multipart/form-data; boundary={EDGE}"))
        .send(&body[..])
        .map_err(|e| anyhow!("Google did not take the picture: {e}"))?;
    let place = answer.headers().get("Location").and_then(|l| l.to_str().ok());
    place
        .filter(|p| p.starts_with("https://www.google.com/") || p.starts_with("https://lens.google.com/"))
        .map(str::to_owned)
        .with_context(|| format!("Google did not take the picture: {}", answer.status()))
}
