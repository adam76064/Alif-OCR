//! Makes curved pages flat, as in photos of thick books. Model: UVDoc, converted by PaddlePaddle (Apache-2.0). It only
//! tells where the points of the flat page stand on the curved one, so the page keeps its sharpness.

use crate::{find_folder, Runtime};
use anyhow::{ensure, Result};
use image::imageops::{resize, FilterType};
use image::RgbImage;
use ort::session::Session;
use ort::value::Tensor;
use std::sync::Mutex;

/// The size of the picture that the model looks at.
const LOOK: (usize, usize) = (488, 712);

pub(crate) fn flatten(page: &RgbImage) -> Result<RgbImage> {
    /// Loaded with the first curved page, which most books never have.
    static MODEL: Mutex<Option<Session>> = Mutex::new(None);
    let small = resize(page, LOOK.0 as u32, LOOK.1 as u32, FilterType::Triangle);
    let input: Vec<f32> = (0..3).flat_map(|k| small.pixels().map(move |p| p[k] as f32 / 255.0)).collect();
    let input = Tensor::from_array(([1usize, 3, LOOK.1, LOOK.0], input))?;
    let mut model = MODEL.lock().unwrap_or_else(|e| e.into_inner());
    if model.is_none() {
        let runtime = Runtime::load(&find_folder("runtime", "ALIF_RUNTIME")?, 0)?;
        *model = Some(runtime.session(&find_folder("models", "ALIF_MODELS")?.join("flatten.onnx"))?);
    }
    let outputs = model.as_mut().expect("just loaded").run(ort::inputs![input])?;
    let (shape, grid) = outputs[0].try_extract_tensor::<f32>()?;
    ensure!(shape.len() == 4 && shape[1] == 2, "the model that flattens pages is another one than expected");
    Ok(follow(page, grid, shape[3] as usize, shape[2] as usize))
}

/// Takes every point of the new page from where the grid tells. The grid has first all places from left to right, then
/// all from top to bottom, from -1 to 1.
fn follow(page: &RgbImage, grid: &[f32], columns: usize, rows: usize) -> RgbImage {
    let (w, h) = ((page.width() - 1) as f32, (page.height() - 1) as f32);
    let (across, down) = grid.split_at(columns * rows);
    alif_clean::warp(page, page.dimensions(), |x, y| {
        let (gx, gy) = (x / w.max(1.0) * (columns - 1) as f32, y / h.max(1.0) * (rows - 1) as f32);
        let (i, j) = ((gx as usize).min(columns - 2), (gy as usize).min(rows - 2));
        let (fx, fy) = (gx - i as f32, gy - j as f32);
        let at = |all: &[f32]| {
            let row = |j: usize| all[j * columns + i] * (1.0 - fx) + all[j * columns + i + 1] * fx;
            row(j) * (1.0 - fy) + row(j + 1) * fy
        };
        ((at(across) + 1.0) / 2.0 * w, (at(down) + 1.0) / 2.0 * h)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_follows_the_grid() {
        let page = RgbImage::from_fn(9, 9, |x, y| image::Rgb([x as u8 * 20, y as u8 * 20, 0]));
        let same = follow(&page, &[-1.0, 1.0, -1.0, 1.0, -1.0, -1.0, 1.0, 1.0], 2, 2);
        assert_eq!(same, page);
        // Only the left half, twice as wide.
        let half = follow(&page, &[-1.0, 0.0, -1.0, 0.0, -1.0, -1.0, 1.0, 1.0], 2, 2);
        assert_eq!((half.get_pixel(0, 3)[0], half.get_pixel(4, 3)[0], half.get_pixel(8, 3)[0]), (0, 40, 80));
    }
}
