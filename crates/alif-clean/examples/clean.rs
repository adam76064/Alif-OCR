//! Cleans pictures into a folder: cargo run --release --example clean -- out in.png...
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    for path in &args[1..] {
        let name = std::path::Path::new(path).file_stem().unwrap().to_string_lossy().into_owned();
        let image = image::open(path).unwrap().into_rgb8();
        let started = std::time::Instant::now();
        let pages = alif_clean::clean(&image, &Default::default(), &|page| Ok(page.clone())).expect("cleaned");
        println!("{name}: {} page(s), {:.2?}", pages.len(), started.elapsed());
        for (i, p) in pages.iter().enumerate() {
            p.0.save(format!("{}/{name}{}.png", args[0], ["", "-left"][i])).unwrap();
        }
    }
}
