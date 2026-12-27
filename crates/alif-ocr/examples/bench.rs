//! Reads a book and prints a JSON line for each page of it:
//! cargo run --release --example bench -- book.pdf [clean] [lens]
use alif_ocr::{draw_pages, find_folder, Detail, Reader, Readers, Runtime, Steps};
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    let runtime = find_folder("runtime", "ALIF_RUNTIME")?;
    let mut readers = Readers::load(&Runtime::load(&runtime, 0)?, &find_folder("models", "ALIF_MODELS")?)?;
    let args: Vec<_> = std::env::args().skip(1).collect();
    let reader = if args.iter().any(|a| a == "lens") { Reader::Lens } else { Reader::Offline };
    let steps = args.iter().any(|a| a == "clean").then(|| Steps::for_reading());
    let mut pages = Vec::new();
    let started = Instant::now();
    draw_pages(
        &[args[0].clone().into()],
        &runtime,
        Detail::READING,
        steps.as_ref(),
        &[],
        0,
        &mut |_, _| true,
        &mut |new| {
            new.pages.into_iter().try_for_each(|page| {
                pages.push(page?.image);
                Ok(())
            })
        },
    )?;
    eprintln!("drawing {:.1?}", started.elapsed());
    for (i, image) in pages.iter().enumerate() {
        let (_, mut page) = readers.read(reader, &image::imageops::grayscale(image))?;
        page.index = i as u32;
        println!("{}", serde_json::to_string(&page)?);
    }
    eprintln!("all {:.1?}", started.elapsed());
    Ok(())
}
