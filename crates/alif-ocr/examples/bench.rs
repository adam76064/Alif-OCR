//! Reads a book and prints JSON lines: cargo run --release --example bench -- book.pdf
use alif_ocr::{find_folder, Engine, PdfFile, Runtime, WaraqaEngine};
use std::{path::Path, time::Instant};

fn main() -> anyhow::Result<()> {
    let runtime = find_folder("runtime", "ALIF_RUNTIME")?;
    let started = Instant::now();
    let mut engine = WaraqaEngine::load(&Runtime::load(&runtime, 0)?, &find_folder("models", "ALIF_MODELS")?)?;
    eprintln!("load {:.1?}", started.elapsed());
    let book = PdfFile::open(Path::new(&std::env::args().nth(1).expect("a PDF")), &runtime)?;
    for i in 0..book.page_count() {
        let t = Instant::now();
        let image = book.render(i)?;
        let drawn = t.elapsed();
        let mut page = engine.read_page(&image)?;
        page.index = i as u32;
        eprintln!("page {} draw {drawn:.1?} total {:.1?} lines {}", i + 1, t.elapsed(), page.lines.len());
        println!("{}", serde_json::to_string(&page)?);
    }
    Ok(())
}
