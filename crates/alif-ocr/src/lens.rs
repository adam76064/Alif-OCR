//! Reads a page picture with Google Lens, the way the Chrome browser does.
//!
//! This sends the picture to Google. It is not an official service for apps, so it can change or
//! stop at any time. The request follows chrome-lens-py (MIT) and Chromium's `lens_overlay`
//! messages.

use alif_core::{BBox, Role};
use anyhow::{anyhow, Context, Result};
use image::codecs::jpeg::JpegEncoder;
use image::GrayImage;
use prost::Message;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const ADDRESS: &str = "https://lensfrontend-pa.googleapis.com/v1/crupload";
/// The key every copy of Chrome sends; it does not belong to a person.
const KEY: &str = "AIzaSyDr2UxVnv_U85AbhhY8XSHSIavUW0DC-sY";
const BROWSER: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";
/// Chrome never sends a longer side than this.
const MAX_SIDE: u32 = 1600;
const TRIES: u32 = 3;

/// Google or an AI service could not be reached or refused to answer. Other pages would fail too, so the work
/// should stop and can go on later.
#[derive(Debug)]
pub struct Unavailable(pub String);

impl std::fmt::Display for Unavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Unavailable {}

fn no_answer(why: impl std::fmt::Display) -> Unavailable {
    Unavailable(format!("Google Lens did not answer: {why}"))
}

/// A line that came back from a service.
#[derive(Debug, Clone, PartialEq)]
pub struct OnlineLine {
    pub bbox: BBox,
    pub text: String,
    /// What the line is, when the service says so.
    pub role: Option<Role>,
}

pub struct Lens {
    agent: ureq::Agent,
}

impl Default for Lens {
    fn default() -> Self {
        Self { agent: agent(Duration::from_secs(60)) }
    }
}

/// Asks servers for things. An answer that takes longer than `most` counts as none.
pub(crate) fn agent(most: Duration) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(most))
        .timeout_connect(Some(Duration::from_secs(10)))
        .http_status_as_error(false)
        .tls_config(tls)
        .build();
    config.into()
}

impl Lens {
    /// Sends the picture to Google and returns its lines, in no particular order.
    pub fn read(&self, page: &GrayImage) -> Result<Vec<OnlineLine>> {
        let body = request(page)?.encode_to_vec();
        let mut last = String::new();
        for turn in 0..TRIES {
            if turn > 0 {
                std::thread::sleep(Duration::from_secs(2 << turn));
            }
            let answer = self
                .agent
                .post(ADDRESS)
                .header("Content-Type", "application/x-protobuf")
                .header("User-Agent", BROWSER)
                .header("X-Goog-Api-Key", KEY)
                .send(&body[..]);
            match answer {
                Ok(mut answer) if answer.status().is_success() => {
                    let bytes = answer.body_mut().read_to_vec().map_err(|e| no_answer(e))?;
                    return lines(&bytes, page.width() as f32, page.height() as f32);
                }
                Ok(answer) => {
                    last = answer.status().to_string();
                    // Only these can get better by waiting.
                    if !matches!(answer.status().as_u16(), 429 | 500..=504) {
                        break;
                    }
                }
                Err(e) => last = e.to_string(),
            }
        }
        Err(anyhow!(no_answer(last)))
    }
}

fn request(page: &GrayImage) -> Result<ServerRequest> {
    let scale = MAX_SIDE as f32 / page.width().max(page.height()) as f32;
    let small;
    let page = if scale < 1.0 {
        let side = |v: u32| ((v as f32 * scale).round() as u32).max(1);
        small = crate::image_ops::resize_area(page, side(page.width()), side(page.height()));
        &small
    } else {
        page
    };
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 80).encode_image(page)?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    Ok(ServerRequest {
        objects: Some(ObjectsRequest {
            context: Some(RequestContext {
                id: Some(RequestId {
                    // Only has to differ between requests.
                    uuid: now.as_nanos() as u64 >> 1,
                    sequence: 1,
                    image_sequence: 1,
                    time_usec: now.as_micros() as u64,
                }),
                client: Some(ClientContext {
                    platform: 3, // web
                    surface: 4,  // Chromium
                    // Chrome's own default region, not the person's.
                    locale: Some(Locale {
                        language: "ar".into(),
                        region: "US".into(),
                        time_zone: "America/New_York".into(),
                    }),
                    filters: Some(Filters { filter: vec![Filter { kind: 7 }] }), // automatic
                    rendering: Some(Rendering { environment: 14 }),              // Lens overlay
                }),
            }),
            image: Some(ImageData {
                payload: Some(Payload { bytes: jpeg }),
                size: Some(Size { width: page.width() as i32, height: page.height() as i32 }),
            }),
        }),
    })
}

fn lines(answer: &[u8], width: f32, height: f32) -> Result<Vec<OnlineLine>> {
    let answer = ServerResponse::decode(answer).context("Google Lens sent an answer this version cannot read")?;
    if let Some(error) = answer.error {
        return Err(anyhow!(no_answer(format!("error {}", error.kind))));
    }
    let layout = answer.objects.and_then(|o| o.text).and_then(|t| t.layout).unwrap_or_default();
    let mut out = Vec::new();
    for line in layout.paragraphs.into_iter().flat_map(|p| p.lines) {
        let mut text = String::new();
        for word in &line.words {
            text.push_str(&word.text);
            text.push_str(word.separator.as_deref().unwrap_or(" "));
        }
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let Some(b) = line.geometry.and_then(|g| g.bbox) else { continue };
        if text.is_empty() || b.coordinates > 1 {
            continue;
        }
        // The box is turned around its middle; the page needs an upright one around it.
        let (w, h) = (b.width * width, b.height * height);
        let (sin, cos) = b.rotation.sin_cos();
        let half_w = (w * cos.abs() + h * sin.abs()) / 2.0;
        let half_h = (w * sin.abs() + h * cos.abs()) / 2.0;
        let (cx, cy) = (b.center_x * width, b.center_y * height);
        let bbox = BBox::new(
            (cx - half_w).max(0.0),
            (cy - half_h).max(0.0),
            (cx + half_w).min(width),
            (cy + half_h).min(height),
        );
        out.push(OnlineLine { bbox, text, role: None });
    }
    Ok(out)
}

// The few parts of Chromium's `lens_overlay` messages that are needed.

#[derive(Clone, PartialEq, Message)]
struct ServerRequest {
    #[prost(message, optional, tag = "1")]
    objects: Option<ObjectsRequest>,
}
#[derive(Clone, PartialEq, Message)]
struct ObjectsRequest {
    #[prost(message, optional, tag = "1")]
    context: Option<RequestContext>,
    #[prost(message, optional, tag = "3")]
    image: Option<ImageData>,
}
#[derive(Clone, PartialEq, Message)]
struct RequestContext {
    #[prost(message, optional, tag = "3")]
    id: Option<RequestId>,
    #[prost(message, optional, tag = "4")]
    client: Option<ClientContext>,
}
#[derive(Clone, PartialEq, Message)]
struct RequestId {
    #[prost(uint64, tag = "1")]
    uuid: u64,
    #[prost(int32, tag = "2")]
    sequence: i32,
    #[prost(int32, tag = "3")]
    image_sequence: i32,
    #[prost(uint64, tag = "7")]
    time_usec: u64,
}
#[derive(Clone, PartialEq, Message)]
struct ClientContext {
    #[prost(int32, tag = "1")]
    platform: i32,
    #[prost(int32, tag = "2")]
    surface: i32,
    #[prost(message, optional, tag = "4")]
    locale: Option<Locale>,
    #[prost(message, optional, tag = "17")]
    filters: Option<Filters>,
    #[prost(message, optional, tag = "20")]
    rendering: Option<Rendering>,
}
#[derive(Clone, PartialEq, Message)]
struct Locale {
    #[prost(string, tag = "1")]
    language: String,
    #[prost(string, tag = "2")]
    region: String,
    #[prost(string, tag = "3")]
    time_zone: String,
}
#[derive(Clone, PartialEq, Message)]
struct Filters {
    #[prost(message, repeated, tag = "1")]
    filter: Vec<Filter>,
}
#[derive(Clone, PartialEq, Message)]
struct Filter {
    #[prost(int32, tag = "1")]
    kind: i32,
}
#[derive(Clone, PartialEq, Message)]
struct Rendering {
    #[prost(int32, tag = "2")]
    environment: i32,
}
#[derive(Clone, PartialEq, Message)]
struct ImageData {
    #[prost(message, optional, tag = "1")]
    payload: Option<Payload>,
    #[prost(message, optional, tag = "3")]
    size: Option<Size>,
}
#[derive(Clone, PartialEq, Message)]
struct Payload {
    #[prost(bytes = "vec", tag = "1")]
    bytes: Vec<u8>,
}
#[derive(Clone, PartialEq, Message)]
struct Size {
    #[prost(int32, tag = "1")]
    width: i32,
    #[prost(int32, tag = "2")]
    height: i32,
}
#[derive(Clone, PartialEq, Message)]
struct ServerResponse {
    #[prost(message, optional, tag = "1")]
    error: Option<ServerError>,
    #[prost(message, optional, tag = "2")]
    objects: Option<ObjectsResponse>,
}
#[derive(Clone, PartialEq, Message)]
struct ServerError {
    #[prost(int32, tag = "1")]
    kind: i32,
}
#[derive(Clone, PartialEq, Message)]
struct ObjectsResponse {
    #[prost(message, optional, tag = "3")]
    text: Option<Text>,
}
#[derive(Clone, PartialEq, Message)]
struct Text {
    #[prost(message, optional, tag = "1")]
    layout: Option<Layout>,
}
#[derive(Clone, PartialEq, Message)]
struct Layout {
    #[prost(message, repeated, tag = "1")]
    paragraphs: Vec<Paragraph>,
}
#[derive(Clone, PartialEq, Message)]
struct Paragraph {
    #[prost(message, repeated, tag = "2")]
    lines: Vec<TextLine>,
}
#[derive(Clone, PartialEq, Message)]
struct TextLine {
    #[prost(message, repeated, tag = "1")]
    words: Vec<Word>,
    #[prost(message, optional, tag = "2")]
    geometry: Option<Geometry>,
}
#[derive(Clone, PartialEq, Message)]
struct Word {
    #[prost(string, tag = "2")]
    text: String,
    #[prost(string, optional, tag = "3")]
    separator: Option<String>,
}
#[derive(Clone, PartialEq, Message)]
struct Geometry {
    #[prost(message, optional, tag = "1")]
    bbox: Option<TurnedBox>,
}
/// Sizes are shares of the picture's width and height; the turn is in radians.
#[derive(Clone, PartialEq, Message)]
struct TurnedBox {
    #[prost(float, tag = "1")]
    center_x: f32,
    #[prost(float, tag = "2")]
    center_y: f32,
    #[prost(float, tag = "3")]
    width: f32,
    #[prost(float, tag = "4")]
    height: f32,
    #[prost(float, tag = "5")]
    rotation: f32,
    #[prost(int32, tag = "6")]
    coordinates: i32,
}
