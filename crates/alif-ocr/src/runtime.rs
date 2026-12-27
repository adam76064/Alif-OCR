//! Loads ONNX Runtime from a folder at run time, so it is never linked into the app.

use anyhow::{anyhow, bail, Context, Result};
use ort::environment::Environment;
use ort::session::Session;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

#[derive(Clone)]
pub struct Runtime {
    env: &'static Environment,
    threads: usize,
}

/// ONNX Runtime can only be started once in a program.
fn environment(library: &Path) -> Result<&'static Environment> {
    static ENVIRONMENT: OnceLock<Environment> = OnceLock::new();
    static STARTING: Mutex<()> = Mutex::new(());
    let _guard = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(env) = ENVIRONMENT.get() {
        return Ok(env);
    }
    let env = ort::init_from(library)
        .map_err(|e| anyhow!("cannot load {}: {e}", library.display()))?
        .with_telemetry(false)
        .build()
        .map_err(|e| anyhow!("cannot start ONNX Runtime: {e}"))?;
    Ok(ENVIRONMENT.get_or_init(|| env))
}

impl Runtime {
    /// `folder` holds the ONNX Runtime library. `threads` 0 means one for each CPU core.
    pub fn load(folder: &Path, threads: usize) -> Result<Self> {
        let library = folder.join(match std::env::consts::OS {
            "windows" => "onnxruntime.dll",
            "macos" => "libonnxruntime.dylib",
            _ => "libonnxruntime.so",
        });
        if !library.is_file() {
            bail!("the reading library is missing: {}", library.display());
        }
        let env = environment(&library)?;
        let threads = match threads {
            0 => std::thread::available_parallelism().map_or(2, |n| n.get()),
            n => n,
        };
        Ok(Self { env, threads })
    }

    pub(crate) fn session(&self, model: &Path) -> Result<Session> {
        if !model.is_file() {
            bail!("a model file is missing: {}", model.display());
        }
        let build = || -> ort::Result<Session> {
            Session::builder(self.env)?
                .with_intra_threads(self.threads)?
                .with_intra_op_spinning(false)?
                // Line widths change all the time, so remembered memory plans only cost memory.
                .with_memory_pattern(false)?
                // Kept memory took 200 MB more and saved no time.
                .with_execution_providers([ort::ep::CPU::default().with_arena_allocator(false).build()])?
                .commit_from_file(model)
        };
        build().with_context(|| format!("cannot open the model {}", model.display()))
    }
}

/// Finds a folder that ships with the app: from an environment variable, beside the program, among the files of
/// a Mac app, or in the current folder while developing.
pub fn find_folder(name: &str, variable: &str) -> Result<PathBuf> {
    if let Some(path) = std::env::var_os(variable) {
        return Ok(PathBuf::from(path));
    }
    let program = std::env::current_exe().ok();
    let folder = program.as_deref().and_then(Path::parent);
    folder
        .into_iter()
        .flat_map(|d| ["", "../Resources", "../lib/Alif-OCR"].map(|place| d.join(place).join(name)))
        .chain([PathBuf::from(name)])
        .find(|p| p.is_dir())
        .with_context(|| format!("the \"{name}\" folder was not found; set {variable} to its place"))
}
