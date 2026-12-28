use alif_core::{Project, Tongue};
use alif_export::{save_book, Kind, Options};
use alif_ocr::{
    add_files, book_font, choose_font, clean_files, find_folder, read_waiting, AiSettings, Fonts, Reader, Readers,
    Runtime, Service, Steps, Vowels, CORRECT_VERSES, PRICES,
};
use anyhow::{Context, Result};
use clap::{Parser, Subcommand, ValueEnum};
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
        /// Where to save. The ending says how: .docx, .pdf (with text to search), .epub, .txt or .json.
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
        /// Read with ScreenAI from your own copy of Chrome, together with the built-in reader. Nothing leaves your
        /// computer.
        #[arg(long, conflicts_with_all = ["google_lens", "ai"])]
        screen_ai: bool,
        /// Read with Google Lens. EVERY PAGE PICTURE IS SENT TO GOOGLE. Without this, nothing
        /// leaves your computer. It is not an official Google service and can stop working.
        #[arg(long)]
        google_lens: bool,
        /// Read with an AI service and your own key, which is taken from the variable ALIF_AI_KEY. EVERY PAGE
        /// PICTURE IS SENT TO THAT SERVICE, WHICH MAY BILL YOU FOR IT.
        #[arg(long, value_name = "SERVICE", conflicts_with = "google_lens")]
        ai: Option<AiService>,
        /// The AI model to use, if not the usual one of that service.
        #[arg(long, requires = "ai")]
        ai_model: Option<String>,
        /// Where the `other` service is, such as https://openrouter.ai/api/v1 or http://localhost:11434/v1.
        #[arg(long, requires = "ai")]
        ai_address: Option<String>,
        /// Leave verses of the Quran as they were read. Otherwise clear ones are corrected (Hafs).
        #[arg(long)]
        keep_verses: bool,
        /// The language of the text. English is read beside each of them.
        #[arg(long, value_enum, default_value = "arabic")]
        language: Language,
        /// Add tashkeel to all Arabic words. The app guesses it: about 6 words in 100 come out wrong.
        #[arg(long)]
        tashkeel: bool,
        /// The font for Word and EPUB files. Without it, the font on this computer that looks like the book.
        #[arg(long, value_name = "NAME")]
        font: Option<String>,
        /// Give every page of the scan a page of its own in Word and text files, instead of one flowing text
        #[arg(long)]
        same_pages: bool,
    },
    /// Clean PDFs or pictures and save them, without reading any text.
    Clean {
        /// PDFs and pictures, in book order.
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Where to save: a .pdf file, or a folder for one picture a page.
        #[arg(short, long)]
        output: PathBuf,
        /// Make curved pages flat, for photos of thick books. Notes far out on the margin can be lost.
        #[arg(long)]
        flatten: bool,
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

#[derive(Clone, Copy, ValueEnum)]
enum Language {
    Arabic,
    Persian,
    /// Also for books in Arabic and French.
    French,
}

#[derive(Clone, Copy, ValueEnum)]
enum AiService {
    Gemini,
    Claude,
    Openai,
    /// Any service, or program on this computer, that understands OpenAI's chat requests.
    Other,
}

fn ai_settings(service: AiService, model: Option<String>, address: Option<String>) -> Result<AiSettings> {
    let service = match service {
        AiService::Gemini => Service::Gemini,
        AiService::Claude => Service::Claude,
        AiService::Openai => Service::OpenAi,
        AiService::Other => Service::Other,
    };
    let usual = PRICES.iter().find(|p| p.service == service).map(|p| p.model.to_owned());
    let settings = AiSettings {
        service,
        model: model.or(usual).context("say which model to use with --ai-model")?,
        address: address.unwrap_or_default(),
        key: std::env::var("ALIF_AI_KEY").unwrap_or_default(),
    };
    settings.check()?;
    Ok(settings)
}

fn main() -> Result<()> {
    match Args::parse().command {
        Command::Read {
            files,
            output,
            project,
            threads,
            as_is,
            screen_ai,
            google_lens,
            ai,
            ai_model,
            ai_address,
            keep_verses,
            language,
            tashkeel,
            font,
            same_pages,
        } => {
            let ai = ai.map(|service| ai_settings(service, ai_model, ai_address)).transpose()?;
            let reader = match (&ai, google_lens) {
                _ if screen_ai => Reader::ScreenAi,
                (Some(_), _) => Reader::Ai,
                (None, true) => Reader::Lens,
                (None, false) => Reader::Offline,
            };
            read(files, output, project, threads, as_is, reader, ai, keep_verses, language, tashkeel, font, same_pages)
        }
        Command::Clean {
            files,
            output,
            flatten,
            no_split,
            no_straighten,
            no_trim,
            no_whiten,
            no_specks,
            black_white,
        } => {
            let steps = Steps {
                split: !no_split,
                flatten,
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

#[allow(clippy::too_many_arguments)]
fn read(
    files: Vec<PathBuf>,
    output: PathBuf,
    project: Option<PathBuf>,
    threads: usize,
    as_is: bool,
    reader: Reader,
    ai: Option<AiSettings>,
    keep_verses: bool,
    language: Language,
    tashkeel: bool,
    font: Option<String>,
    same_pages: bool,
) -> Result<()> {
    // Known before hours of reading, not after.
    Kind::of(&output)?;
    let font = font.map(|f| f.trim().to_owned()).filter(|f| !f.is_empty());
    if let Some(name) = font.as_ref().filter(|name| !Fonts::installed().names().contains(name)) {
        eprintln!("The font {name} is not on this computer. The file will name it all the same.");
    }
    let runtime = find_folder("runtime", "ALIF_RUNTIME")?;
    let models = find_folder("models", "ALIF_MODELS")?;
    let folder = tempfile::tempdir()?;
    let path = project.unwrap_or_else(|| folder.path().join("book.alif"));
    let title = files[0].file_stem().map_or_else(String::new, |s| s.to_string_lossy().into_owned());

    let mut project = Project::create(&path, &title)?;
    project.set_note(CORRECT_VERSES, (!keep_verses).then_some("yes"))?;
    project.set_tongue(match language {
        Language::Arabic => Tongue::Arabic,
        Language::Persian => Tongue::Persian,
        Language::French => Tongue::French,
    })?;
    let steps = (!as_is).then(Steps::for_reading);
    add_files(&mut project, &files, &runtime, steps, reader, &mut show("Opening"))?;
    let runtime = Runtime::load(&runtime, threads)?;
    let mut vowels = tashkeel.then(|| Vowels::load(&runtime, &models)).transpose()?;
    let mut readers = Readers::load(&runtime, &models)?;
    readers.speak(project.tongue()?)?;
    if let Some(ai) = ai {
        readers.use_ai(ai, None)?;
    }
    read_waiting(&mut project, &mut |reader, image| readers.read(reader, image), &mut show("Reading"))?;
    if let Some(vowels) = &mut vowels {
        for info in project.pages()? {
            let mut page = project.page(info.id)?;
            let changed = vowels.add(&mut page.lines, |_| true)?;
            project.correct_lines(&changed.iter().map(|&i| &page.lines[i]).collect::<Vec<_>>())?;
        }
    }

    choose_font(&mut project, font.as_deref())?;
    let font = if Kind::of(&output)?.has_font() { book_font(&project)? } else { None };
    save_book(&project, &output, &Options { same_pages, ..Options::default() }, font.as_deref())?;
    let list = project.pages()?;
    for p in list.iter().filter(|p| p.error.is_some()) {
        eprintln!("Page {} was not read: {}", p.position + 1, p.error.as_deref().unwrap_or_default());
    }
    for p in list.iter().filter(|p| p.error.is_none()) {
        let number = p.position + 1;
        if (p.shape.turn, p.shape.part_turn) != (0, 0) {
            eprintln!("Page {number} did not lie the right way up and was turned.");
        }
        if project.page(p.id)?.lines.iter().all(|l| l.text.trim().is_empty()) {
            let why = if p.sideways { " It seems to lie on its side." } else { "" };
            eprintln!("No text was found on page {number}.{why}");
        }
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
