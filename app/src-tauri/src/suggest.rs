//! Suggests what a picture shows. A suggestion goes back to the window and nowhere else: only what the person
//! accepts is kept in the book.

use crate::settings::load;
use crate::{ai, picture_bytes, text, Answer, App};
use alif_ocr::{describe_with_ai, find_folder, Describer, Runtime};
use anyhow::{anyhow, Result};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, State};

/// The models are large, so they are not fetched before the person asks for one, and stay out of a roaming profile.
fn folder(app: &AppHandle) -> Result<PathBuf> {
    Ok(app.path().app_local_data_dir()?.join("describers"))
}

/// The bytes that are still to be fetched for the chosen model.
#[tauri::command(async)]
pub fn to_fetch(app: AppHandle) -> Answer<u64> {
    Ok(load(&app).describer.missing(&folder(&app).map_err(text)?))
}

/// One at a time: what is being fetched cannot be used or deleted.
static BUSY: Mutex<()> = Mutex::new(());

/// Fetches a model. The window has asked the person before this is called.
#[tauri::command(async)]
pub fn fetch_describer(app: AppHandle, describer: Describer) -> Answer<()> {
    let _one = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    let mut told = 0;
    let mut tell = |done: u64, total: u64| {
        if done * 100 / total > told {
            told = done * 100 / total;
            let _ = app.emit("describer", told);
        }
    };
    folder(&app).and_then(|f| describer.fetch(&f, &mut tell)).map_err(text)
}

/// The place all the fetched models take.
pub fn size(app: &AppHandle) -> Result<u64> {
    let folder = folder(app)?;
    Ok([Describer::Mirage, Describer::Arabic].iter().map(|d| d.size(&folder)).sum())
}

#[tauri::command(async)]
pub fn delete_describers(app: AppHandle) -> Answer<()> {
    let _one = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    let folder = folder(&app).map_err(text)?;
    [Describer::Mirage, Describer::Arabic].iter().try_for_each(|d| d.delete(&folder)).map_err(text)
}

/// Says what a picture shows. `picture` is its address in the window. With the AI service, the window has asked the
/// person before.
#[tauri::command(async)]
pub fn suggest(app: AppHandle, state: State<App>, picture: String) -> Answer<String> {
    let jpeg = picture_bytes(&state, &picture)?;
    let tongue = state.with(|b| b.project.tongue())?;
    let _one = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    let say = || -> Result<String> {
        let picture = image::load_from_memory(&jpeg).map_err(|_| anyhow!("the picture is gone"))?.into_rgb8();
        let settings = load(&app);
        if settings.describer == Describer::Ai {
            return describe_with_ai(&picture, tongue, ai::load(&app)?, Some(ai::purse(&app)));
        }
        let runtime = find_folder("runtime", "ALIF_RUNTIME")?;
        let half = std::thread::available_parallelism().map_or(1, |n| n.get() / 2).max(1);
        let threads = if settings.quiet { half } else { 0 };
        settings.describer.say(&picture, &folder(&app)?, &Runtime::load(&runtime, threads)?, &runtime)
    };
    say().map_err(text)
}
