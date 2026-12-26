//! Shows the hadiths found in text files: hadiths <hadith file> <text>...
use alif_core::{hadith::Hadiths, BBox, Line};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let start = std::time::Instant::now();
    let hadiths = Hadiths::new(std::fs::read_to_string(args.next().expect("the hadith file"))?)?;
    eprintln!("ready in {:?}", start.elapsed());
    for path in args {
        let text = std::fs::read_to_string(&path)?;
        let lines: Vec<Line> = text.lines().map(|l| Line::new(BBox::new(0., 0., 1., 1.), l)).collect();
        let start = std::time::Instant::now();
        for found in hadiths.find(&lines) {
            let words = found.words.iter().map(|(w, same)| if *same { w.clone() } else { format!("[{w}]") });
            let sources: Vec<_> = found.sources.iter().map(|s| format!("{} {}", s.book, s.number)).collect();
            println!("{path} {:?} {}\n   {}", found.lines, sources.join(", "), words.collect::<Vec<_>>().join(" "));
            for l in &found.lines {
                println!("   > {}", lines[*l].text);
            }
        }
        eprintln!("{path}: {:?}", start.elapsed());
    }
    Ok(())
}
