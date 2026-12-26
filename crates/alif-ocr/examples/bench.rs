//! Reads a book and prints a JSON line for each page of it:
//! cargo run --release --example bench -- book.pdf [clean]
use alif_ocr::{draw_pages, find_folder, Detail, Engine, Runtime, Steps, WaraqaEngine};
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    let runtime = find_folder("runtime", "ALIF_RUNTIME")?;
    let mut engine = WaraqaEngine::load(&Runtime::load(&runtime, 0)?, &find_folder("models", "ALIF_MODELS")?)?;
    let args: Vec<_> = std::env::args().skip(1).collect();
    let steps = args.get(1).map(|_| Steps::for_reading());
    let mut pages = Vec::new();
    let started = Instant::now();
    draw_pages(&[args[0].clone().into()], &runtime, Detail::READING, steps.as_ref(), &mut |_, _| true, &mut |page| {
        pages.push(page?.image);
        Ok(())
    })?;
    eprintln!("drawing {:.1?}", started.elapsed());
    for (i, image) in pages.iter().enumerate() {
        let mut page = engine.read_page(&image::imageops::grayscale(image))?;
        page.index = i as u32;
        println!("{}", serde_json::to_string(&page)?);
    }
    eprintln!("all {:.1?}", started.elapsed());
    Ok(())
}
