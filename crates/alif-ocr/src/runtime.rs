//! Loads ONNX Runtime from a folder at run time, so it is never linked into the app.

use anyhow::{anyhow, bail, Context, Result};
use ort::environment::Environment;
use ort::session::Session;
use std::path::{Path, PathBuf};

pub struct Runtime {
    env: Environment,
    threads: usize,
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
        let env = ort::init_from(&library)
            .map_err(|e| anyhow!("cannot load {}: {e}", library.display()))?
            .with_telemetry(false)
            .build()
            .map_err(|e| anyhow!("cannot start ONNX Runtime: {e}"))?;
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
            Session::builder(&self.env)?
                .with_intra_threads(self.threads)?
                .with_intra_op_spinning(false)?
                // Line widths change all the time, so remembered memory plans only cost memory.
                .with_memory_pattern(false)?
                .commit_from_file(model)
        };
        build().with_context(|| format!("cannot open the model {}", model.display()))
    }
}

/// Finds a folder that ships with the app: from an environment variable, beside the program,
/// or in the current folder while developing.
pub fn find_folder(name: &str, variable: &str) -> Result<PathBuf> {
    if let Some(path) = std::env::var_os(variable) {
        return Ok(PathBuf::from(path));
    }
    let beside = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join(name)));
    beside
        .into_iter()
        .chain([PathBuf::from(name)])
        .find(|p| p.is_dir())
        .with_context(|| format!("the \"{name}\" folder was not found; set {variable} to its place"))
}
