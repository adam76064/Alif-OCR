use alif_core::Project;
use alif_export::{write_docx, write_text};
use alif_ocr::{add_files, clean_files, find_folder, read_waiting, Reader, Readers, Runtime, Steps};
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
        /// Read the pages exactly as they are: no splitting, straightening or trimming first.
        #[arg(long)]
        as_is: bool,
        /// Read with Google Lens. EVERY PAGE PICTURE IS SENT TO GOOGLE. Without this, nothing
        /// leaves your computer. It is not an official Google service and can stop working.
        #[arg(long)]
        google_lens: bool,
    },
    /// Clean PDFs or pictures and save them, without reading any text.
    Clean {
        /// PDFs and pictures, in book order.
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Where to save: a .pdf file, or a folder for one picture a page.
        #[arg(short, long)]
        output: PathBuf,
        /// Keep facing pages together.
        #[arg(long)]
        no_split: bool,
        /// Leave tilted pages as they are.
        #[arg(long)]
        no_straighten: bool,
        /// Keep dark edges and wide margins.
        #[arg(long)]
        no_trim: bool,
        /// Keep the paper's colour.
        #[arg(long)]
        no_whiten: bool,
        /// Keep lone specks.
        #[arg(long)]
        no_specks: bool,
        /// Pure black on white, for the smallest files.
        #[arg(long)]
        black_white: bool,
    },
}

fn main() -> Result<()> {
    match Args::parse().command {
        Command::Read { files, output, project, threads, as_is, google_lens } => {
            let reader = if google_lens { Reader::Lens } else { Reader::Offline };
            read(files, output, project, threads, as_is, reader)
        }
        Command::Clean { files, output, no_split, no_straighten, no_trim, no_whiten, no_specks, black_white } => {
            let steps = Steps {
                split: !no_split,
                straighten: !no_straighten,
                trim: !no_trim,
                whiten: !no_whiten,
                specks: !no_specks,
                black_white,
            };
            clean_files(&files, &output, &find_folder("runtime", "ALIF_RUNTIME")?, &steps, &mut show("Cleaning"))?;
            println!("Saved {}", output.display());
            Ok(())
        }
    }
}

fn read(
    files: Vec<PathBuf>,
    output: PathBuf,
    project: Option<PathBuf>,
    threads: usize,
    as_is: bool,
    reader: Reader,
) -> Result<()> {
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
    let steps = (!as_is).then(Steps::for_reading);
    add_files(&mut project, &files, &runtime, steps.as_ref(), reader, &mut show("Opening"))?;
    let mut readers = Readers::load(&Runtime::load(&runtime, threads)?, &models)?;
    read_waiting(&mut project, &mut |reader, image| readers.read(reader, image), &mut show("Reading"))?;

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
