//! Reads page pictures with ScreenAI, the reader that comes with Chrome, on this computer.
//!
//! The library belongs to Google and is not part of Alif-OCR: only a copy the person already has is used, as
//! Locro (MIT) does. It has no published interface, so a small program of its own (`main.rs`) runs it. If a new
//! version of Chrome changes the library, that program may fail, but not the app.

use anyhow::{anyhow, bail, ensure, Context, Result};
use prost::Message;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const LIBRARY: &str = if cfg!(windows) { "chrome_screen_ai.dll" } else { "libchromescreenai.so" };

/// Stands before every answer of the program, because the library may print things of its own.
pub const ANSWER: [u8; 8] = *b"\0alifSA\x01";
/// The length of an answer when the library gave none.
pub const NOTHING: u32 = u32::MAX;

/// Loading the models from a slow disk takes a while.
const LONGEST: Duration = Duration::from_secs(120);

/// A line ScreenAI found, in pixels of the picture.
#[derive(Debug, Clone, PartialEq)]
pub struct ReadLine {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub text: String,
}

/// The newest copy on this computer: Chrome's, Chromium's, or the one Locro keeps.
pub fn find_copy() -> Option<PathBuf> {
    places().iter().find_map(|place| newest(place))
}

fn places() -> Vec<PathBuf> {
    if let Some(place) = std::env::var_os("ALIF_SCREEN_AI") {
        return vec![place.into()];
    }
    let from = |variable: &str, parts: &[&str]| -> Vec<PathBuf> {
        let base = std::env::var_os(variable).filter(|v| !v.is_empty()).map(PathBuf::from);
        base.map(|b| parts.iter().map(|p| b.join(p)).collect()).unwrap_or_default()
    };
    if cfg!(windows) {
        from("LOCALAPPDATA", &["Google/Chrome/User Data/screen_ai", "Chromium/User Data/screen_ai", "locro"])
    } else if cfg!(target_os = "macos") {
        from(
            "HOME",
            &[
                "Library/Application Support/Google/Chrome/screen_ai",
                "Library/Application Support/Chromium/screen_ai",
                "Library/Application Support/locro",
            ],
        )
    } else {
        let mut places = from(
            "HOME",
            &[
                ".config/google-chrome/screen_ai",
                ".config/chromium/screen_ai",
                ".var/app/com.google.Chrome/config/google-chrome/screen_ai",
                ".local/share/locro",
            ],
        );
        places.extend(from("XDG_DATA_HOME", &["locro"]));
        places
    }
}

/// Every version has a folder of its own, named by its number.
fn newest(place: &Path) -> Option<PathBuf> {
    let number = |p: &PathBuf| -> Vec<u32> {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        name.split('.').map(|n| n.parse().unwrap_or(0)).collect()
    };
    let versions = std::fs::read_dir(place).ok()?.filter_map(|e| Some(e.ok()?.path()));
    versions.filter(|p| p.join(LIBRARY).is_file()).max_by_key(number)
}

/// The program that runs the library. It stands beside the app.
pub fn find_program() -> Option<PathBuf> {
    let name = if cfg!(windows) { "alif-screen-ai.exe" } else { "alif-screen-ai" };
    let me = std::env::current_exe().ok()?;
    let folder = me.parent()?;
    // The packages for Linux keep it with the models.
    [folder.join(name), folder.join("../lib/Alif-OCR").join(name)].into_iter().find(|p| p.is_file())
}

/// ScreenAI, ready to read. It stops when this is dropped.
pub struct ScreenAi {
    child: Child,
    to: Option<ChildStdin>,
    from: Receiver<std::io::Result<Option<Vec<u8>>>>,
    max_side: u32,
    stop: Arc<AtomicBool>,
}

impl ScreenAi {
    /// Starts `program` with the copy of ScreenAI in `folder`. Waiting for it ends with an error once `stop` is set.
    pub fn start(program: &Path, folder: &Path, stop: Arc<AtomicBool>) -> Result<Self> {
        let mut command = Command::new(program);
        command.arg(folder).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        // Without a black window on Windows.
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
        let mut child = command.spawn().with_context(|| format!("cannot start {}", program.display()))?;
        let mut out = child.stdout.take().context("no way to hear the program")?;
        let to = child.stdin.take();
        let (tell, from) = channel();
        std::thread::spawn(move || loop {
            let answer = next_answer(&mut out);
            let over = answer.is_err();
            if tell.send(answer).is_err() || over {
                break;
            }
        });
        let mut reader = Self { child, to, from, max_side: 0, stop };
        let first = reader.answer()?.context("ScreenAI could not load its models")?;
        reader.max_side = u32::from_le_bytes(first.try_into().map_err(|_| anyhow!("ScreenAI gave a strange answer"))?);
        ensure!(reader.max_side > 0, "ScreenAI gave a strange answer");
        Ok(reader)
    }

    /// The longest side a picture may have.
    pub fn max_side(&self) -> u32 {
        self.max_side
    }

    /// Reads a grey picture. After an error the program is gone and must be started again.
    pub fn read(&mut self, grey: &[u8], width: u32, height: u32) -> Result<Vec<ReadLine>> {
        ensure!(grey.len() == width as usize * height as usize, "the picture has another size");
        ensure!(width.max(height) <= self.max_side && width.min(height) > 0, "the picture does not fit");
        let to = self.to.as_mut().context("ScreenAI has stopped")?;
        let sent =
            [&width.to_le_bytes()[..], &height.to_le_bytes(), grey].iter().try_for_each(|part| to.write_all(part));
        sent.and_then(|_| to.flush()).context("ScreenAI has stopped")?;
        let answer = self.answer()?.context("ScreenAI could not read this page")?;
        let page = Annotation::decode(&answer[..]).context("ScreenAI gave an answer this version cannot read")?;
        Ok(page.lines.into_iter().filter_map(Line::plain).collect())
    }

    fn answer(&mut self) -> Result<Option<Vec<u8>>> {
        let started = Instant::now();
        loop {
            match self.from.recv_timeout(Duration::from_millis(100)) {
                Ok(Ok(answer)) => return Ok(answer),
                Err(RecvTimeoutError::Timeout) if self.stop.load(Ordering::Relaxed) => bail!("stopped"),
                Err(RecvTimeoutError::Timeout) if started.elapsed() < LONGEST => {}
                Err(RecvTimeoutError::Timeout) => bail!("ScreenAI does not answer"),
                Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => bail!("ScreenAI has stopped"),
            }
        }
    }
}

impl Drop for ScreenAi {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn next_answer(from: &mut impl Read) -> std::io::Result<Option<Vec<u8>>> {
    let mut last = [0; ANSWER.len()];
    while last != ANSWER {
        last.rotate_left(1);
        from.read_exact(&mut last[ANSWER.len() - 1..])?;
    }
    let mut length = [0; 4];
    from.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length);
    if length == NOTHING {
        return Ok(None);
    }
    let mut answer = Vec::new();
    from.take(length.into()).read_to_end(&mut answer)?;
    if answer.len() < length as usize {
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    Ok(Some(answer))
}

impl Line {
    fn plain(self) -> Option<ReadLine> {
        // Pictures, drawings, rules and what it calls unreadable.
        let text = self.text.split_whitespace().collect::<Vec<_>>().join(" ");
        let r = self.place.filter(|r| r.width > 0 && r.height > 0)?;
        if text.is_empty() || (2..=5).contains(&self.kind) {
            return None;
        }
        // The box of a slanting line is turned around its first corner.
        let (sin, cos) = r.angle.to_radians().sin_cos();
        let (w, h) = (r.width as f32, r.height as f32);
        let corners = [(0.0, 0.0), (w * cos, w * sin), (-h * sin, h * cos), (w * cos - h * sin, w * sin + h * cos)];
        let (x0, x1) = corners.iter().fold((f32::MAX, f32::MIN), |(a, b), c| (a.min(c.0), b.max(c.0)));
        let (y0, y1) = corners.iter().fold((f32::MAX, f32::MIN), |(a, b), c| (a.min(c.1), b.max(c.1)));
        Some(ReadLine { x: r.x as f32 + x0, y: r.y as f32 + y0, width: x1 - x0, height: y1 - y0, text })
    }
}

// The few parts of Chromium's `chrome_screen_ai.VisualAnnotation` that are needed.

#[derive(Message)]
struct Annotation {
    #[prost(message, repeated, tag = "2")]
    lines: Vec<Line>,
}

#[derive(Message)]
struct Line {
    #[prost(message, optional, tag = "2")]
    place: Option<Place>,
    #[prost(string, tag = "3")]
    text: String,
    #[prost(int32, tag = "8")]
    kind: i32,
}

#[derive(Message)]
struct Place {
    #[prost(int32, tag = "1")]
    x: i32,
    #[prost(int32, tag = "2")]
    y: i32,
    #[prost(int32, tag = "3")]
    width: i32,
    #[prost(int32, tag = "4")]
    height: i32,
    /// Degrees, to the right.
    #[prost(float, tag = "5")]
    angle: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_version_is_found() {
        let folder = tempfile::tempdir().unwrap();
        for (version, whole) in [("99.12", true), ("153.8", true), ("153.10", true), ("160.1", false)] {
            let version = folder.path().join(version);
            std::fs::create_dir(&version).unwrap();
            if whole {
                std::fs::write(version.join(LIBRARY), "").unwrap();
            }
        }
        assert_eq!(newest(folder.path()), Some(folder.path().join("153.10")));
        assert_eq!(newest(&folder.path().join("none")), None);
    }

    #[test]
    fn a_slanting_line_gets_a_box_around_it() {
        let place = Place { x: 100, y: 50, width: 200, height: 20, angle: 90.0 };
        let line = Line { place: Some(place), text: " نص  مائل ".into(), kind: 0 }.plain().unwrap();
        assert_eq!(line.text, "نص مائل");
        assert_eq!([line.x, line.y, line.width, line.height].map(f32::round), [80., 50., 20., 200.]);
    }
}
