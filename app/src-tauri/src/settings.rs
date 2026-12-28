//! What the person chose for the whole app, kept in one file on this computer.

use alif_export::Options;
use alif_ocr::{Describer, Reader, Steps, Strictness, Tongue};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

/// The window reads and writes all of these. Only some of them matter to the work done here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// "ar" or "en"; before the person chose, that of the computer.
    pub language: Option<String>,
    /// "library" or "last": what the window shows first.
    pub start: String,
    /// The theme: "system", "light", "dark", "sepia", "contrast-light" or "contrast-dark".
    pub colours: String,
    /// "lapis", "emerald", "burgundy", "teal" or "plum".
    pub accent: String,
    /// Show the paper of the book white whatever the theme.
    pub white_paper: bool,
    pub size: f32,
    pub font: String,
    pub text_size: f32,
    /// Where new books go; without one, in the documents.
    pub folder: Option<PathBuf>,
    pub reader: Reader,
    /// The language most books are in.
    pub tongue: Tongue,
    /// Offer another reader for pages that were hard to read.
    pub offer: bool,
    /// Leave half of the processor to other programs while reading.
    pub quiet: bool,
    pub steps: Steps,
    /// Correct clear verses of the Quran while reading.
    pub verses: bool,
    pub hadiths: bool,
    /// Who suggests what a picture shows.
    pub describer: Describer,
    /// "side", "blocks", "lines" or "words": how a page is shown beside its text at first.
    pub view: String,
    /// How soon a word is marked as doubtful.
    pub strict: Strictness,
    /// Suggest other words for the doubtful ones.
    pub suggest: bool,
    /// Go on to the next doubtful word after settling one.
    pub go_on: bool,
    /// Whether the readers that send pages away are offered at all.
    pub lens: bool,
    pub ai: bool,
    /// The most to spend on AI in a month, in US dollars. 0 is no limit.
    pub ai_limit: f64,
    /// Wait with reading while the computer runs on its battery.
    pub save_battery: bool,
    /// Look for a new version of the app now and then.
    pub updates: bool,
    /// What others in a team call this person.
    pub name: String,
    /// Read pages for the teams this person is in.
    pub help_read: bool,
    /// Another relay for connections through the internet than the public ones.
    pub relay: String,
    /// The kind of file offered first when a book is saved.
    pub file: String,
    /// How the files of a book are made, unless the person chose otherwise for it.
    pub export: Options,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: None,
            start: "library".into(),
            colours: "system".into(),
            accent: "lapis".into(),
            white_paper: true,
            size: 1.0,
            font: "Amiri".into(),
            text_size: 1.35,
            folder: None,
            reader: Reader::Offline,
            tongue: Tongue::Arabic,
            offer: true,
            quiet: false,
            steps: Steps::for_reading(),
            verses: true,
            hadiths: false,
            describer: Describer::Mirage,
            view: "side".into(),
            strict: Strictness::Usual,
            suggest: true,
            go_on: true,
            lens: false,
            ai: false,
            ai_limit: 0.0,
            save_battery: false,
            updates: false,
            name: String::new(),
            help_read: true,
            relay: String::new(),
            file: "docx".into(),
            export: Options::default(),
        }
    }
}

fn file(app: &AppHandle) -> Result<PathBuf> {
    Ok(app.path().app_config_dir()?.join("settings.json"))
}

pub fn load(app: &AppHandle) -> Settings {
    file(app).map(|f| read_or_default(&f)).unwrap_or_default()
}

pub fn save(app: &AppHandle, settings: &Settings) -> Result<()> {
    write_whole(&file(app)?, settings)
}

/// The folder new books go into.
pub fn books_folder(app: &AppHandle) -> Result<PathBuf> {
    match load(app).folder {
        Some(folder) => Ok(folder),
        None => Ok(app.path().document_dir().or_else(|_| app.path().home_dir())?.join("Alif-OCR")),
    }
}

/// A file that is missing or damaged counts as empty.
pub fn read_or_default<T: Default + for<'a> Deserialize<'a>>(path: &Path) -> T {
    std::fs::read(path).ok().and_then(|s| serde_json::from_slice(&s).ok()).unwrap_or_default()
}

/// Writes a file so that it is never half there, even when the computer goes off.
pub fn write_whole(path: &Path, what: &impl Serialize) -> Result<()> {
    let write = || -> Result<()> {
        std::fs::create_dir_all(path.parent().context("no folder for settings")?)?;
        let part = path.with_extension("part");
        std::fs::write(&part, serde_json::to_vec_pretty(what)?)?;
        // Some of these files say how to get into a team. On Windows the person's own folder is private already.
        #[cfg(unix)]
        std::fs::set_permissions(&part, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
        Ok(std::fs::rename(&part, path)?)
    };
    write().with_context(|| format!("cannot save {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_from_another_version_keep_what_is_known() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new/settings.json");
        assert_eq!(read_or_default::<Settings>(&path), Settings::default());
        let mine = Settings { language: Some("ar".into()), lens: true, ..Settings::default() };
        write_whole(&path, &mine).unwrap();
        assert_eq!(read_or_default::<Settings>(&path), mine);
        std::fs::write(&path, r#"{"language":"en","later":[1],"steps":{"split":false}}"#).unwrap();
        let old = read_or_default::<Settings>(&path);
        assert_eq!((old.language.as_deref(), old.steps.split, old.size), (Some("en"), false, 1.0));
    }
}
