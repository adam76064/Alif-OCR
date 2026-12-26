use alif_core::Project;
use alif_export::{write_docx, write_text};
use alif_ocr::{add_files, find_folder, read_waiting, Runtime, WaraqaEngine};
use anyhow::{bail, Result};
use clap::{Parser, Subcommand};
use std::io::Write;
use std::path::PathBuf;

/// Arabic-first OCR that runs on your own computer.
#[derive(Parser)]
#[command(name = "alif", version)]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Read PDFs or pictures and save the text, all in one step.
    Read {
        /// PDFs and pictures, in book order.
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Where to save: a .docx or .txt file.
        #[arg(short, long)]
        output: PathBuf,
        /// Also keep the book as an Alif-OCR project, to review and edit later.
        #[arg(long)]
        project: Option<PathBuf>,
        /// CPU cores to use; 0 uses all of them.
        #[arg(long, default_value_t = 0)]
        threads: usize,
    },
}

fn main() -> Result<()> {
    let Command::Read { files, output, project, threads } = Args::parse().command;
    let kind = output.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    if !matches!(kind.as_str(), "docx" | "txt") {
        bail!("the output must end in .docx or .txt");
    }
    let runtime = find_folder("runtime", "ALIF_RUNTIME")?;
    let models = find_folder("models", "ALIF_MODELS")?;
    let folder = tempfile::tempdir()?;
    let path = project.unwrap_or_else(|| folder.path().join("book.alif"));
    let title = files[0].file_stem().map_or_else(String::new, |s| s.to_string_lossy().into_owned());

    let mut project = Project::create(&path, &title)?;
    add_files(&mut project, &files, &runtime, &mut show("Opening"))?;
    let mut engine = WaraqaEngine::load(&Runtime::load(&runtime, threads)?, &models)?;
    read_waiting(&mut project, &mut engine, &mut show("Reading"))?;

    let list = project.pages()?;
    let pages = list.iter().map(|p| project.page(p.id)).collect::<Result<Vec<_>>>()?;
    match kind.as_str() {
        "docx" => write_docx(&pages, &output)?,
        _ => write_text(&pages, &output)?,
    }
    for p in list.iter().filter(|p| p.error.is_some()) {
        eprintln!("Page {} was not read: {}", p.position + 1, p.error.as_deref().unwrap_or_default());
    }
    println!("Saved {}", output.display());
    Ok(())
}

fn show(what: &'static str) -> impl FnMut(usize, usize) -> bool {
    move |done, total| {
        eprint!("\r{what} page {done} of {total}");
        if done == total {
            eprintln!();
        }
        let _ = std::io::stderr().flush();
        true
    }
}
