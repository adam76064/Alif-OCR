//! The collections of poetry that the person added, and the verses of a page that are in them.

use crate::{text, Answer, App};
use alif_core::poems::{find_known_verses, use_verse, FoundVerse, Poems};
use alif_ocr::add_poems;
use anyhow::{Context, Result};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;

/// Where the largest free collection is, for the person to fetch.
const ASHAAR: &str = "https://huggingface.co/datasets/arbml/ashaar/tree/main/data";
const ENDING: &str = "poems";

/// The collections, once they were needed.
#[derive(Default)]
pub struct Poetry(Mutex<Option<Arc<Vec<Poems>>>>);

impl Poetry {
    fn all(&self, app: &AppHandle) -> Result<Arc<Vec<Poems>>> {
        let mut kept = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if kept.is_none() {
            // A broken one is left out here. The settings show that it is broken.
            let good = files(&folder(app)?).iter().filter_map(|f| Poems::open(f).ok()).collect();
            *kept = Some(Arc::new(good));
        }
        Ok(kept.clone().expect("just opened"))
    }

    /// Windows does not replace or delete a file that is open.
    fn close(&self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

fn folder(app: &AppHandle) -> Result<PathBuf> {
    Ok(app.path().app_local_data_dir()?.join("poetry"))
}

fn files(folder: &Path) -> Vec<PathBuf> {
    let all = std::fs::read_dir(folder).into_iter().flatten().filter_map(|f| Some(f.ok()?.path()));
    let mut files: Vec<PathBuf> = all.filter(|f| f.extension().is_some_and(|e| e == ENDING)).collect();
    files.sort();
    files
}

#[derive(Serialize)]
pub struct Collection {
    name: String,
    /// Nothing when the file is broken.
    verses: Option<usize>,
    bytes: u64,
}

#[tauri::command(async)]
pub fn poem_collections(app: AppHandle) -> Answer<Vec<Collection>> {
    let files = files(&folder(&app).map_err(text)?);
    let collection = |f: &PathBuf| Collection {
        name: f.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
        verses: Poems::open(f).ok().map(|p| p.verses),
        bytes: std::fs::metadata(f).map_or(0, |m| m.len()),
    };
    Ok(files.iter().map(collection).collect())
}

/// Adds the poems of a file, and tells how many verses it has. The file itself is not needed any more.
#[tauri::command(async)]
pub fn add_poem_file(app: AppHandle, poetry: State<Poetry>, path: PathBuf) -> Answer<usize> {
    let mut told = 0;
    let mut tell = |part: f32| {
        let now = (part * 100.0) as usize;
        if now > told {
            told = now;
            let _ = app.emit("poems", told);
        }
    };
    let mut add = || -> Result<usize> {
        let folder = folder(&app)?;
        std::fs::create_dir_all(&folder)?;
        let name = path.file_stem().context("no poems were found in the file")?;
        let to = folder.join(format!("{}.{ENDING}", name.to_string_lossy()));
        poetry.close();
        add_poems(&path, &to, &mut tell)
    };
    let added = add().map_err(text);
    poetry.close();
    added
}

#[tauri::command(async)]
pub fn remove_poems(app: AppHandle, poetry: State<Poetry>, name: String) -> Answer<()> {
    poetry.close();
    let remove = || -> Result<()> {
        // Only a file of the list, whatever the name says.
        let found = files(&folder(&app)?).into_iter().find(|f| f.file_stem().is_some_and(|s| *s == *name));
        Ok(std::fs::remove_file(found.context("the file is not there any more")?)?)
    };
    remove().map_err(text)
}

#[tauri::command]
pub fn open_ashaar(app: AppHandle) -> Answer<()> {
    app.opener().open_url(ASHAAR, None::<&str>).map_err(|e| e.to_string())
}

/// The verses of a page that are in a collection, each with its first line.
#[tauri::command(async)]
pub fn known_verses(
    app: AppHandle,
    state: State<App>,
    poetry: State<Poetry>,
    id: i64,
) -> Answer<Vec<(i64, FoundVerse)>> {
    let collections = poetry.all(&app).map_err(text)?;
    if collections.is_empty() {
        return Ok(Vec::new());
    }
    let page = state.with(|b| b.project.page(id))?;
    let found = find_known_verses(&collections, &page.lines).map_err(text)?;
    Ok(found.into_iter().map(|f| (page.lines[f.lines[0]].id, f)).collect())
}

/// Writes verses of a page as the collection has them. `lines` are their first lines.
#[tauri::command(async)]
pub fn use_known_verses(
    app: AppHandle,
    state: State<App>,
    poetry: State<Poetry>,
    id: i64,
    lines: Vec<i64>,
) -> Answer<()> {
    let collections = poetry.all(&app).map_err(text)?;
    state.with(|b| {
        let mut page = b.project.page(id)?;
        let found = find_known_verses(&collections, &page.lines)?;
        let chosen: Vec<_> = found.iter().filter(|f| lines.contains(&page.lines[f.lines[0]].id)).collect();
        chosen.iter().for_each(|f| use_verse(f, &mut page.lines));
        let changed = chosen.iter().flat_map(|f| &f.lines).map(|&i| &page.lines[i]);
        b.project.correct_lines(&changed.collect::<Vec<_>>())
    })
}
