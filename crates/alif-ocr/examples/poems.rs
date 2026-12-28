//! Makes a collection of a file of poems, and looks up the verses of a text file in it.
//! cargo run --release --example poems -- poems.csv out.poems [verses.txt]

use alif_core::poems::{find_known_verses, Poems};
use alif_core::{BBox, Line, Role};
use alif_ocr::add_poems;
use std::path::Path;
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let to = Path::new(&args[2]);
    let start = Instant::now();
    if !to.exists() {
        println!("{} verses", add_poems(Path::new(&args[1]), to, &mut |_| {})?);
    }
    println!("{:.1} s", start.elapsed().as_secs_f32());
    let poems = [Poems::open(to)?];
    if let Some(text) = args.get(3) {
        let text = std::fs::read_to_string(text)?;
        let line =
            |l: &str| Line { role: Role::Verse, starts_paragraph: true, ..Line::new(BBox::new(0., 0., 1., 1.), l) };
        let lines: Vec<Line> = text.lines().map(line).collect();
        let start = Instant::now();
        let found = find_known_verses(&poems, &lines)?;
        println!("{} of {} in {:.0} ms", found.len(), lines.len(), start.elapsed().as_secs_f32() * 1000.0);
        for f in found {
            let half = |i: usize| f.halves[i].iter().map(|w| if w.1 { w.0.clone() } else { format!("[{}]", w.0) });
            let halves = [0, 1].map(|i| half(i).collect::<Vec<_>>().join(" "));
            println!("{} | {} | {} *** {}", f.poet, f.title, halves[0], halves[1]);
        }
    }
    Ok(())
}
