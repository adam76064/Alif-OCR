//! Finds the parts of a page: text, headings, footnotes, tables, pictures, margins.
//! Model: Docling Heron with Waraqa's training on classical books (both Apache-2.0).

use crate::Runtime;
use alif_core::{BBox, Role};
use anyhow::{Context, Result};
use image::imageops::{resize, FilterType};
use image::GrayImage;
use ort::session::Session;
use ort::value::Tensor;
use std::path::Path;

const THRESHOLD: f32 = 0.3;

#[derive(Debug, Clone)]
pub struct Region {
    pub role: Role,
    pub bbox: BBox,
    pub score: f32,
}

pub struct LayoutFinder {
    session: Session,
    labels: Vec<String>,
    size: u32,
}

impl LayoutFinder {
    pub fn load(runtime: &Runtime, model: &Path) -> Result<Self> {
        let session = runtime.session(model)?;
        let (labels, size) = {
            let meta = session.metadata()?;
            let labels = meta.custom("labels").context("the layout model has no labels")?;
            (serde_json::from_str(&labels)?, meta.custom("input_size").and_then(|v| v.parse().ok()).unwrap_or(640))
        };
        Ok(Self { session, labels, size })
    }

    pub fn find(&mut self, page: &GrayImage) -> Result<Vec<Region>> {
        let n = self.size as usize;
        let small = resize(page, self.size, self.size, FilterType::Triangle);
        let gray: Vec<f32> = small.iter().map(|p| *p as f32 / 255.0).collect();
        let input = Tensor::from_array(([1usize, 3, n, n], gray.repeat(3)))?;
        let outputs = self.session.run(ort::inputs!["image" => input])?;
        let (shape, logits) = outputs["logits"].try_extract_tensor::<f32>()?;
        let (_, boxes) = outputs["boxes"].try_extract_tensor::<f32>()?;
        let classes = shape[2] as usize;
        let (w, h) = (page.width() as f32, page.height() as f32);
        let mut out = Vec::new();
        for (scores, b) in logits.chunks_exact(classes).zip(boxes.chunks_exact(4)) {
            for (class, logit) in scores.iter().enumerate() {
                let score = 1.0 / (1.0 + (-logit).exp());
                if score > THRESHOLD {
                    let bbox = BBox::new(
                        (b[0] - b[2] / 2.0) * w,
                        (b[1] - b[3] / 2.0) * h,
                        (b[0] + b[2] / 2.0) * w,
                        (b[1] + b[3] / 2.0) * h,
                    );
                    out.push(Region { role: role(&self.labels[class]), bbox, score });
                }
            }
        }
        Ok(out)
    }
}

fn role(label: &str) -> Role {
    match label {
        "section_header" | "title" => Role::Heading,
        "page_header" => Role::Header,
        "page_footer" => Role::PageNumber,
        "footnote" => Role::Footnote,
        "caption" => Role::Caption,
        "table" => Role::Table,
        "picture" => Role::Figure,
        "matn" => Role::Matn,
        "sharh" => Role::Sharh,
        "marginalia" => Role::Marginalia,
        _ => Role::Body,
    }
}
