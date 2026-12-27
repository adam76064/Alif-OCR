//! The AI service that the person chose, the key for it, and what was spent there.

use crate::settings::{self, read_or_default, write_whole};
use crate::{text, Answer};
use alif_ocr::{AiSettings, Purse, Service, PRICES};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager};

/// The settings are kept on this computer, for this person, and never in a book.
fn file(app: &AppHandle) -> Result<PathBuf> {
    Ok(app.path().app_config_dir()?.join("ai.json"))
}

/// Where the system keeps passwords. Some Linux desktops have no such place; then the key stays in the file.
fn safe() -> Option<keyring::Entry> {
    keyring::Entry::new("Alif-OCR", "AI key").ok()
}

pub fn load(app: &AppHandle) -> Result<AiSettings> {
    let mut saved: AiSettings = read_or_default(&file(app)?);
    if saved.key.is_empty() {
        saved.key = safe().and_then(|s| s.get_password().ok()).unwrap_or_default();
    } else if keep_safe(&saved.key) {
        // An earlier version kept it in the file.
        save(app, &AiSettings { key: String::new(), ..saved.clone() })?;
    }
    Ok(saved)
}

/// Tells whether the system took the key.
fn keep_safe(key: &str) -> bool {
    safe().is_some_and(|s| s.set_password(key).is_ok() && s.get_password().is_ok_and(|kept| kept == key))
}

fn save(app: &AppHandle, settings: &AiSettings) -> Result<()> {
    let path = file(app)?;
    std::fs::create_dir_all(path.parent().context("no folder for settings")?)?;
    write_private(&path, &serde_json::to_vec(settings)?).context("cannot keep the AI settings")
}

/// Writes a file that other people on this computer cannot read.
fn write_private(path: &Path, what: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    // On Windows the person's own folder is private already.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(what)
}

/// What the window shows of the AI settings. The key itself never goes back to it.
#[derive(Serialize)]
pub struct AiInfo {
    service: Service,
    model: String,
    address: String,
    has_key: bool,
    known: Vec<KnownModel>,
}

/// A model whose price is known, in US dollars for a plain page and for a full one.
#[derive(Serialize)]
struct KnownModel {
    service: Service,
    model: &'static str,
    page: (f64, f64),
}

#[tauri::command(async)]
pub fn ai(app: AppHandle) -> Answer<AiInfo> {
    let saved = load(&app).map_err(text)?;
    let known = PRICES.iter().map(|p| KnownModel { service: p.service, model: p.model, page: p.of_a_page() });
    Ok(AiInfo {
        service: saved.service,
        model: saved.model,
        address: saved.address,
        has_key: !saved.key.is_empty(),
        known: known.collect(),
    })
}

/// Keeps the AI settings. Without a new key, the old one stays if it is still for the same service.
#[tauri::command(async)]
pub fn set_ai(app: AppHandle, mut settings: AiSettings) -> Answer<()> {
    let keep = |settings: &mut AiSettings| -> Result<()> {
        let old = load(&app)?;
        settings.key = settings.key.trim().to_owned();
        if settings.key.is_empty() && (old.service, &old.address) == (settings.service, &settings.address) {
            settings.key = old.key;
        }
        settings.check()?;
        if settings.key.is_empty() {
            forget_key();
        } else if keep_safe(&settings.key) {
            settings.key.clear();
        }
        save(&app, settings)
    };
    keep(&mut settings).map_err(text)
}

fn forget_key() {
    if let Some(safe) = safe() {
        // There may be none.
        let _ = safe.delete_credential();
    }
}

#[tauri::command(async)]
pub fn forget_ai(app: AppHandle) -> Answer<()> {
    forget_key();
    let forget = || -> Result<()> {
        let path = file(&app)?;
        if path.exists() {
            std::fs::remove_file(path)?;
        }
        Ok(())
    };
    forget().map_err(text)
}

/// What the AI service cost in one month, in US dollars.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Spent {
    /// Months since the year 0.
    month: i64,
    dollars: f64,
}

/// Counts what reading with AI costs, and says when the person's limit is reached.
struct Spending(AppHandle);

static COUNTING: Mutex<()> = Mutex::new(());

impl Spending {
    fn file(&self) -> Result<PathBuf> {
        Ok(self.0.path().app_config_dir()?.join("spent.json"))
    }

    fn this_month(&self) -> Spent {
        let spent: Spent = self.file().map(|f| read_or_default(&f)).unwrap_or_default();
        let month = month_now();
        if spent.month == month {
            spent
        } else {
            Spent { month, dollars: 0.0 }
        }
    }
}

impl Purse for Spending {
    fn is_empty(&self) -> bool {
        let limit = settings::load(&self.0).ai_limit;
        limit > 0.0 && self.this_month().dollars >= limit
    }

    fn pay(&self, dollars: f64) {
        let _one = COUNTING.lock().unwrap_or_else(|e| e.into_inner());
        let mut spent = self.this_month();
        spent.dollars += dollars;
        // Not worth stopping the reading for.
        let _ = self.file().and_then(|f| write_whole(&f, &spent));
    }
}

fn month_now() -> i64 {
    let days = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86_400) as i64;
    month_of(days)
}

/// The month a day is in, counted from the year 0. `days` are those since 1 January 1970.
fn month_of(days: i64) -> i64 {
    // Years are taken to begin in March, so that a leap day is the last one.
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day = days.rem_euclid(146_097);
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let in_year = day - (365 * year + year / 4 - year / 100);
    (era * 400 + year) * 12 + (5 * in_year + 2) / 153 + 2
}

pub fn purse(app: &AppHandle) -> Arc<dyn Purse> {
    Arc::new(Spending(app.clone()))
}

/// The dollars that went to the AI service this month, as far as prices are known.
#[tauri::command(async)]
pub fn ai_spent(app: AppHandle) -> f64 {
    Spending(app).this_month().dollars
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn months_begin_on_their_first_day() {
        let month = |year: i64, month: i64| year * 12 + month - 1;
        assert_eq!(month_of(0), month(1970, 1));
        assert_eq!((month_of(20_819), month_of(20_818)), (month(2027, 1), month(2026, 12)));
        assert_eq!((month_of(19_782), month_of(19_783)), (month(2024, 2), month(2024, 3)));
    }
}
