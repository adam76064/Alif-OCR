//! Suggests what a picture shows, for people who cannot see it. All three ways invent details now and then, so
//! what they say is for a person to check, and is never kept by itself.

use crate::ai::{Ai, AiSettings, Purse};
use crate::Runtime;
use alif_core::Tongue;
use anyhow::{anyhow, bail, ensure, Context, Result};
use image::imageops::FilterType;
use image::RgbImage;
use libloading::Library;
use ort::session::Session;
use ort::value::{DynValue, Tensor};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_ulonglong, CStr};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Who suggests the words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Describer {
    /// Mirage by Cactus Compute: a list of what it sees, in English. Small, and poor at old drawings.
    #[default]
    Mirage,
    /// LFM2.5-VL-450M by Liquid AI: a sentence in Arabic.
    Arabic,
    /// The AI service the person set up.
    Ai,
}

struct Part {
    name: &'static str,
    address: &'static str,
    size: u64,
    sum: &'static str,
}

const MIRAGE: [Part; 1] = [Part {
    name: "mirage.cact",
    address:
        "https://huggingface.co/Cactus-Compute/mirage/resolve/3d03cee88c0acbe4e71b94b567ab14e6e55f40c9/mirage.cact",
    size: 21_611_043,
    sum: "4249a0f7515272ff76b9414bec17d7e7daf84b15b66c7fb4f17fce1e66f9f237",
}];
macro_rules! lfm {
    ($name:literal, $size:literal, $sum:literal) => {
        Part {
            // The models look for their data by this name.
            name: $name,
            address: concat!(
                "https://huggingface.co/onnx-community/LFM2.5-VL-450M-ONNX/resolve/24e63007ff1aaafbde27c89eb01a0513f4f61482/",
                $name
            ),
            size: $size,
            sum: $sum,
        }
    };
}
const LFM: [Part; 7] = [
    lfm!("tokenizer.json", 3_297_554, "d3f7877aa8c9ce603604f2cf78c280c24d8b6087c24669610f3391bcd3f703cf"),
    lfm!("onnx/vision_encoder_q4.onnx", 184_713, "3457fe118939ecd52183660abafbbd32c810f41a0e8d1119a1f07ca2d4d9dcfc"),
    lfm!(
        "onnx/vision_encoder_q4.onnx_data",
        61_450_240,
        "03171ff302af006d2e5f55f9c09531d7938565626334809c94e6de54afc840b5"
    ),
    lfm!("onnx/embed_tokens_q4.onnx", 853, "f0d663cbf75fc6a0c7b9669177335139b0c5a63575c6413037d48501eea0c4a5"),
    lfm!(
        "onnx/embed_tokens_q4.onnx_data",
        42_991_616,
        "255994cbb7269ea24b43d3d57a7e64dcb54da69c77ea612f9c32af3dbb95158e"
    ),
    lfm!(
        "onnx/decoder_model_merged_q4.onnx",
        187_425,
        "00b4c0ed1008194b6ed813e5d17724db122ef71e963197424022aaf93966515a"
    ),
    lfm!(
        "onnx/decoder_model_merged_q4.onnx_data",
        260_075_520,
        "0440e6e97953a70705ef1901cb1267bc80cb69ae7d4ca25010891c5770e989d5"
    ),
];

impl Describer {
    fn parts(self) -> &'static [Part] {
        match self {
            Describer::Mirage => &MIRAGE,
            Describer::Arabic => &LFM,
            Describer::Ai => &[],
        }
    }

    /// Where its files are, in the folder for all of them.
    fn home(self, folder: &Path) -> PathBuf {
        folder.join(match self {
            Describer::Mirage => "mirage",
            Describer::Arabic => "lfm2.5-vl-450m",
            Describer::Ai => "",
        })
    }

    /// The bytes to be fetched, or 0 when everything is there.
    pub fn missing(self, folder: &Path) -> u64 {
        let home = self.home(folder);
        let there = |p: &Part| std::fs::metadata(home.join(p.name)).is_ok_and(|m| m.len() == p.size);
        self.parts().iter().filter(|p| !there(p)).map(|p| p.size).sum()
    }

    /// The bytes its files take, with those that have not come whole.
    pub fn size(self, folder: &Path) -> u64 {
        let home = self.home(folder);
        let names = self.parts().iter().flat_map(|p| [p.name.to_owned(), format!("{}.part", p.name)]);
        names.filter_map(|name| Some(std::fs::metadata(home.join(name)).ok()?.len())).sum()
    }

    /// Fetches its files. Each is only there once it is whole, and goes on from where it stopped. `progress` gets the bytes that have come and those
    /// of all.
    pub fn fetch(self, folder: &Path, progress: &mut dyn FnMut(u64, u64)) -> Result<()> {
        let agent = crate::lens::agent(Duration::from_secs(3600));
        let home = self.home(folder);
        let total = self.parts().iter().map(|p| p.size).sum();
        let mut done = 0;
        for part in self.parts() {
            let to = home.join(part.name);
            if !std::fs::metadata(&to).is_ok_and(|m| m.len() == part.size) {
                std::fs::create_dir_all(to.parent().context("no folder for the model")?)?;
                let beside = PathBuf::from(format!("{}.part", to.display()));
                fetch_part(&agent, part, &beside, &mut |n| progress(done + n, total))?;
                std::fs::rename(&beside, &to)?;
            }
            done += part.size;
            progress(done, total);
        }
        Ok(())
    }

    /// Deletes its files, which can be fetched again.
    pub fn delete(self, folder: &Path) -> Result<()> {
        ensure!(self != Describer::Ai, "there is nothing to delete");
        let home = self.home(folder);
        if home.is_dir() {
            std::fs::remove_dir_all(home)?;
        }
        Ok(())
    }

    /// Says what a picture shows, on this computer. `library` is the folder with the libraries of the app.
    pub fn say(self, picture: &RgbImage, folder: &Path, runtime: &Runtime, library: &Path) -> Result<String> {
        ensure!(self.missing(folder) == 0, "the description model is missing");
        let home = self.home(folder);
        let said = match self {
            Describer::Mirage => mirage(picture, &home, library)?,
            Describer::Arabic => Lfm::load(runtime, &home)?.say(picture)?,
            Describer::Ai => bail!("the AI service is asked in another way"),
        };
        ensure!(!said.is_empty(), "the model found nothing to say");
        Ok(said)
    }
}

/// Asks the AI service of the person what a picture shows. The picture goes there.
pub fn describe_with_ai(
    picture: &RgbImage,
    tongue: Tongue,
    settings: AiSettings,
    purse: Option<Arc<dyn Purse>>,
) -> Result<String> {
    let mut ai = Ai::new(settings)?;
    ai.purse = purse;
    ai.describe(picture, tongue)
}

/// How long to wait for the next piece of a file.
const STUCK: Duration = Duration::from_secs(60);

/// Reads beside, so that a connection that has gone silent can be given up. The last piece is empty.
fn pieces(mut body: impl Read + Send + 'static) -> Receiver<std::io::Result<Vec<u8>>> {
    let (send, pieces) = sync_channel(16);
    std::thread::spawn(move || loop {
        let mut piece = vec![0; 1 << 16];
        let read = body.read(&mut piece).map(|n| {
            piece.truncate(n);
            piece
        });
        let last = !read.as_ref().is_ok_and(|p| !p.is_empty());
        if send.send(read).is_err() || last {
            break;
        }
    });
    pieces
}

fn fetch_part(agent: &ureq::Agent, part: &Part, to: &Path, progress: &mut dyn FnMut(u64)) -> Result<()> {
    let failed = |e: &dyn std::fmt::Display| anyhow!("the description model could not be fetched: {e}");
    let mut file = std::fs::File::options().read(true).write(true).create(true).truncate(false).open(to)?;
    if file.metadata()?.len() > part.size {
        file.set_len(0)?;
    }
    let mut sum = Sha256::new();
    let mut come = std::io::copy(&mut file, &mut sum)?;
    while come < part.size {
        let ask = match come {
            0 => agent.get(part.address),
            _ => agent.get(part.address).header("Range", format!("bytes={come}-")),
        };
        let answer = ask.call().map_err(|e| failed(&e))?;
        if !answer.status().is_success() {
            return Err(failed(&answer.status()));
        }
        // It may send the whole file all the same.
        if come > 0 && answer.status().as_u16() != 206 {
            file.set_len(0)?;
            file.rewind()?;
            (sum, come) = (Sha256::new(), 0);
        }
        let pieces = pieces(answer.into_body().into_with_config().limit(part.size - come + 1).reader());
        loop {
            let piece = pieces.recv_timeout(STUCK).map_err(|_| failed(&"nothing comes any more"))?;
            let piece = piece.map_err(|e| failed(&e))?;
            if piece.is_empty() {
                break;
            }
            file.write_all(&piece)?;
            sum.update(&piece);
            come += piece.len() as u64;
            progress(come);
        }
        ensure!(come >= part.size, failed(&"the connection ended too early"));
    }
    file.sync_all()?;
    drop(file);
    let sum: String = sum.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if come != part.size || sum != part.sum {
        std::fs::remove_file(to)?;
        return Err(failed(&"a file is not as it should be"));
    }
    Ok(())
}

// ---- Mirage

type Load = unsafe extern "C" fn(*const u8, c_ulonglong) -> c_int;
type Describe = unsafe extern "C" fn(
    *const u8,
    c_int,
    c_int,
    *const c_char,
    *const c_char,
    *const c_char,
    *mut c_char,
    c_int,
) -> c_int;
type LastError = unsafe extern "C" fn() -> *const c_char;

/// More than it needs: everything it finds in a picture comes with it.
const ROOM: usize = 16 << 20;
/// It looks at small pictures anyway.
const MIRAGE_SIDE: u32 = 1024;

fn mirage(picture: &RgbImage, home: &Path, library: &Path) -> Result<String> {
    // The engine keeps one model, and answers one question at a time.
    static ENGINE: Mutex<Option<Library>> = Mutex::new(None);
    let mut engine = ENGINE.lock().unwrap_or_else(|e| e.into_inner());
    let problem = |lib: &Library| -> anyhow::Error {
        // SAFETY: the function takes nothing and returns a text that stays until the next call, or null.
        let said = unsafe {
            lib.get::<LastError>(b"cactus_last_error")
                .ok()
                .map(|f| f())
                .filter(|p| !p.is_null())
                .map(|p| CStr::from_ptr(p))
        };
        anyhow!("Mirage failed: {}", said.map(CStr::to_string_lossy).unwrap_or_default())
    };
    if engine.is_none() {
        let file = library.join(match std::env::consts::OS {
            "windows" => "libcactus.dll",
            "macos" => "libcactus.dylib",
            _ => "libcactus.so",
        });
        let model = std::fs::read(home.join(MIRAGE[0].name))?;
        // SAFETY: this is the library that comes with the app, and its functions are as cactus.h of version 4.2.2
        // says. It copies the model.
        let (lib, code) = unsafe {
            let lib = Library::new(&file).with_context(|| format!("cannot load {}", file.display()))?;
            let code = lib.get::<Load>(b"cactus_load")?(model.as_ptr(), model.len() as c_ulonglong);
            (lib, code)
        };
        if code < 0 {
            return Err(problem(&lib));
        }
        *engine = Some(lib);
    }
    let lib = engine.as_ref().expect("just loaded");
    let picture = shrink(picture, MIRAGE_SIDE);
    let mut out = vec![0u8; ROOM];
    // SAFETY: the picture has three bytes for each of its points, and the engine writes no more than there is
    // room for, with a zero at the end.
    let code = unsafe {
        lib.get::<Describe>(b"cactus_describe")?(
            picture.as_ptr(),
            picture.width() as c_int,
            picture.height() as c_int,
            c"{}".as_ptr(),
            c"en".as_ptr(),
            std::ptr::null(),
            out.as_mut_ptr().cast(),
            ROOM as c_int,
        )
    };
    if code < 0 {
        return Err(problem(lib));
    }
    let answer = CStr::from_bytes_until_nul(&out).context("Mirage sent a broken answer")?;
    let answer: Value = serde_json::from_slice(answer.to_bytes()).context("Mirage sent a broken answer")?;
    Ok(what_is_seen(answer["reasoning"].as_str().unwrap_or_default()))
}

/// The longest thing Mirage names. Beyond this it has lost its way.
const LONGEST: usize = 60;

/// Mirage thinks in parts: "lang: en | what it sees | what it makes of that | what it cannot know". On drawings it
/// can say one thing dozens of times, or a word without an end, which nobody wants read aloud.
fn what_is_seen(thoughts: &str) -> String {
    let seen = thoughts.split('|').map(str::trim).find(|p| !p.is_empty() && !p.starts_with("lang:"));
    let mut things: Vec<&str> = Vec::new();
    for thing in seen.unwrap_or_default().split(',').map(str::trim).filter(|t| (1..=LONGEST).contains(&t.len())) {
        if !things.contains(&thing) {
            things.push(thing);
        }
    }
    things.join(", ")
}

/// The picture with no side longer than `most`.
pub(crate) fn shrink(picture: &RgbImage, most: u32) -> RgbImage {
    let long = picture.width().max(picture.height());
    if long <= most {
        return picture.clone();
    }
    let side = |v: u32| ((v as u64 * most as u64 / long as u64) as u32).max(1);
    image::imageops::resize(picture, side(picture.width()), side(picture.height()), FilterType::Triangle)
}

// ---- LFM2.5-VL

/// What it is asked, as the numbers of its words: "<|startoftext|><|im_start|>user\n<|image_start|>", then the
/// picture, then "<|image_end|>صف هذه الصورة في جملة أو جملتين قصيرتين لقارئ كفيف. اذكر ما يظهر فيها فقط.<|im_end|>\n
/// <|im_start|>assistant\n".
const BEFORE: [i64; 5] = [1, 6, 6423, 708, 498];
const AFTER: [i64; 42] = [
    499, 45318, 23504, 13067, 29660, 3940, 8158, 10353, 1582, 15628, 8158, 10353, 1796, 4298, 7234, 3928, 5442, 1796,
    4298, 3090, 1961, 3721, 12264, 5307, 1777, 15617, 523, 730, 34727, 20596, 16099, 4463, 9683, 24845, 56236, 60969,
    523, 7, 708, 6, 64015, 708,
];
const DONE: i64 = 7;
const MOST_WORDS: usize = 100;
/// How much less likely a word gets that was just said.
const AGAIN: f32 = 1.1;
const WIDTH: usize = 1024;
/// The model cuts pictures into patches of this many points, and looks at two by two of them together.
const PATCH: usize = 16;
const STEP: f64 = 32.0;
/// The fewest and the most points of a picture.
const POINTS: (f64, f64) = (64.0 * 1024.0, 256.0 * 1024.0);

struct Lfm {
    eyes: Session,
    words: Session,
    mind: Session,
    /// The bytes of each word.
    vocabulary: HashMap<i64, Vec<u8>>,
}

impl Lfm {
    fn load(runtime: &Runtime, home: &Path) -> Result<Self> {
        let session = |name: &str| runtime.session(&home.join(format!("onnx/{name}_q4.onnx")));
        let tokenizer: Value = serde_json::from_slice(&std::fs::read(home.join("tokenizer.json"))?)?;
        Ok(Self {
            eyes: session("vision_encoder")?,
            words: session("embed_tokens")?,
            mind: session("decoder_model_merged")?,
            vocabulary: vocabulary(&tokenizer["model"]["vocab"])?,
        })
    }

    fn embed(&mut self, ids: &[i64]) -> Result<Vec<f32>> {
        let ids = Tensor::from_array(([1, ids.len()], ids.to_vec()))?;
        let out = self.words.run(ort::inputs!["input_ids" => ids])?;
        Ok(out["inputs_embeds"].try_extract_tensor::<f32>()?.1.to_vec())
    }

    fn look(&mut self, picture: &RgbImage) -> Result<Vec<f32>> {
        let (w, h) = fit(picture.width(), picture.height());
        let picture = image::imageops::resize(picture, w, h, FilterType::Triangle);
        let (rows, columns) = (h as usize / PATCH, w as usize / PATCH);
        let mut points = Vec::with_capacity(rows * columns * PATCH * PATCH * 3);
        for (row, column) in (0..rows).flat_map(|r| (0..columns).map(move |c| (r, c))) {
            for (y, x) in (0..PATCH).flat_map(|y| (0..PATCH).map(move |x| (y, x))) {
                let point = picture.get_pixel((column * PATCH + x) as u32, (row * PATCH + y) as u32);
                points.extend(point.0.map(|v| v as f32 / 127.5 - 1.0));
            }
        }
        let n = rows * columns;
        let out = self.eyes.run(ort::inputs![
            "pixel_values" => Tensor::from_array(([1, n, PATCH * PATCH * 3], points))?,
            "pixel_attention_mask" => Tensor::from_array(([1, n], vec![1i64; n]))?,
            "spatial_shapes" => Tensor::from_array(([1usize, 2], vec![rows as i64, columns as i64]))?,
        ])?;
        Ok(out["image_features"].try_extract_tensor::<f32>()?.1.to_vec())
    }

    fn say(&mut self, picture: &RgbImage) -> Result<String> {
        let mut input = self.embed(&BEFORE)?;
        input.extend(self.look(picture)?);
        input.extend(self.embed(&AFTER)?);
        let mut length = input.len() / WIDTH;
        // What it remembers of the words before.
        let mut memory: Vec<(String, DynValue)> = Vec::new();
        for name in self.mind.inputs().iter().map(|i| i.name()).filter(|n| n.starts_with("past_")) {
            let empty = if name.starts_with("past_conv") {
                Tensor::from_array(([1usize, WIDTH, 3], vec![0f32; WIDTH * 3]))?
            } else {
                Tensor::from_array(([1usize, 8, 0, 64], Vec::<f32>::new()))?
            };
            memory.push((name.to_owned(), empty.into_dyn()));
        }
        let mut said: Vec<i64> = Vec::new();
        while said.len() < MOST_WORDS {
            let mut inputs = ort::inputs![
                "inputs_embeds" => Tensor::from_array(([1, input.len() / WIDTH, WIDTH], input))?,
                "attention_mask" => Tensor::from_array(([1, length], vec![1i64; length]))?,
                "num_logits_to_keep" => Tensor::from_array(((), vec![1i64]))?,
            ];
            let names: Vec<String> = memory.iter().map(|(name, _)| name.clone()).collect();
            inputs.extend(memory.drain(..).map(|(name, value)| (name.into(), value.into())));
            let mut out = self.mind.run(inputs)?;
            let mut scores = out["logits"].try_extract_tensor::<f32>()?.1.to_vec();
            let mut again = said.clone();
            again.sort_unstable();
            again.dedup();
            for id in again {
                let score = &mut scores[id as usize];
                *score = if *score > 0.0 { *score / AGAIN } else { *score * AGAIN };
            }
            let next = (0..scores.len()).max_by(|&a, &b| scores[a].total_cmp(&scores[b])).unwrap_or(0) as i64;
            if next == DONE {
                break;
            }
            for name in names {
                let new = name.replace("past_conv", "present_conv").replace("past_key_values", "present");
                memory.push((name, out.remove(&new).context("the description model is of another kind")?));
            }
            drop(out);
            said.push(next);
            input = self.embed(&[next])?;
            length += 1;
        }
        let bytes: Vec<u8> = said.iter().filter_map(|id| self.vocabulary.get(id)).flatten().copied().collect();
        let text = String::from_utf8_lossy(&bytes);
        Ok(whole(text.trim(), said.len() == MOST_WORDS).to_owned())
    }
}

/// Leaves out a last sentence that was cut short.
fn whole(text: &str, cut: bool) -> &str {
    match text.rfind(['.', '؟', '!']).filter(|_| cut) {
        Some(end) => &text[..=end],
        None => text.trim_end_matches('\u{FFFD}'),
    }
}

/// The size a picture is looked at in: about its shape, in whole steps, neither too small nor too large.
fn fit(width: u32, height: u32) -> (u32, u32) {
    let (w, h) = (width.max(1) as f64, height.max(1) as f64);
    let near = |v: f64| (v / STEP).round_ties_even().max(1.0) * STEP;
    let (mut to_w, mut to_h) = (near(w), near(h));
    if to_w * to_h > POINTS.1 {
        let by = (w * h / POINTS.1).sqrt();
        let less = |v: f64| (v / by / STEP).floor().max(1.0) * STEP;
        (to_w, to_h) = (less(w), less(h));
        // A strip would still be too long after its short side was kept at one step.
        let most = POINTS.1 / STEP;
        (to_w, to_h) = (to_w.min(most / (to_h / STEP)), to_h.min(most / (to_w / STEP)));
    } else if to_w * to_h < POINTS.0 {
        let by = (POINTS.0 / (w * h)).sqrt();
        let more = |v: f64| (v * by / STEP).ceil() * STEP;
        (to_w, to_h) = (more(w), more(h));
    }
    let step = |v: f64| ((v / STEP).floor().max(1.0) * STEP) as u32;
    (step(to_w), step(to_h))
}

/// The words of the model. Each letter of theirs stands for one byte, in the way GPT-2 began.
fn vocabulary(words: &Value) -> Result<HashMap<i64, Vec<u8>>> {
    let shown = |b: &u8| matches!(b, b'!'..=b'~' | 0xA1..=0xAC | 0xAE..=0xFF);
    let mut bytes: HashMap<char, u8> = (0..=255u8).filter(shown).map(|b| (b as char, b)).collect();
    let others = (0..=255u8).filter(|b| !shown(b)).enumerate();
    bytes.extend(others.map(|(i, b)| (char::from_u32(256 + i as u32).expect("a letter"), b)));
    let words = words.as_object().context("the description model is of another kind")?;
    let id = |v: &Value| v.as_i64().context("the description model is of another kind");
    words.iter().map(|(word, n)| Ok((id(n)?, word.chars().filter_map(|c| bytes.get(&c).copied()).collect()))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_mirage_sees_is_kept() {
        let thoughts = "lang: en | white cup on saucer, brown coffee | coffee is served hot | cannot know the cafe";
        assert_eq!(what_is_seen(thoughts), "white cup on saucer, brown coffee");
        let lost = format!("lang: en | group of people, dog, dog, dog, starf{}", "ish".repeat(90));
        assert_eq!(what_is_seen(&lost), "group of people, dog");
        assert_eq!(what_is_seen("lang: en"), "");
        assert_eq!(what_is_seen(""), "");
    }

    #[test]
    fn pictures_of_all_shapes_fit() {
        // As the model was taught: 12.5 steps are 12.
        assert_eq!(fit(600, 400), (608, 384));
        for (w, h) in [(1, 1), (50, 40), (4000, 3000), (10_000, 20), (20, 10_000), (512, 512), (100_000, 1)] {
            let (a, b) = fit(w, h);
            assert!(a % 32 == 0 && b % 32 == 0 && a > 0 && b > 0, "{w} {h}: {a} {b}");
            assert!(a as f64 * b as f64 <= POINTS.1 + 1.0, "{w} {h}: {a} {b}");
        }
    }

    #[test]
    fn words_become_letters() {
        let words = vocabulary(&serde_json::json!({"Ġcup": 5, "ØµÙģ": 6})).unwrap();
        assert_eq!(words[&5], b" cup");
        assert_eq!(String::from_utf8(words[&6].clone()).unwrap(), "صف");
    }

    #[test]
    fn a_file_comes_in_pieces_until_its_end() {
        let whole = vec![7u8; 200_000];
        let pieces = pieces(std::io::Cursor::new(whole.clone()));
        let come: Vec<u8> = pieces.iter().flat_map(|p| p.unwrap()).collect();
        assert_eq!(come, whole);
    }

    /// Answers requests one after another, and says which place each asked to go on from.
    fn server(answers: Vec<(&'static str, Vec<u8>)>) -> (&'static str, std::thread::JoinHandle<Vec<String>>) {
        use std::io::{BufRead, BufReader};
        let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/file", door.local_addr().unwrap());
        let asked = std::thread::spawn(move || {
            let answer = |(status, body): (&str, Vec<u8>)| {
                let mut guest = door.accept().unwrap().0;
                let lines = BufReader::new(&guest).lines().map(|l| l.unwrap().to_lowercase());
                let head: Vec<String> = lines.take_while(|l| !l.is_empty()).collect();
                let size = body.len();
                write!(guest, "HTTP/1.1 {status}\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n").unwrap();
                guest.write_all(&body).unwrap();
                head.into_iter().find(|l| l.starts_with("range:")).unwrap_or_default()
            };
            answers.into_iter().map(answer).collect()
        });
        (address.leak(), asked)
    }

    /// Fetches the letters a to j, with `there` left from before. Gives what is kept and what was asked.
    fn fetched(there: &[u8], answers: Vec<(&'static str, Vec<u8>)>) -> (bool, Option<Vec<u8>>, Vec<String>) {
        let sum = "72399361da6a7754fec986dca5b7cbaf1c810a28ded4abaf56b2106d06cb78b0";
        let (address, asked) = server(answers);
        let folder = tempfile::tempdir().unwrap();
        let to = folder.path().join("file.part");
        std::fs::write(&to, there).unwrap();
        let agent: ureq::Agent = ureq::Agent::config_builder().proxy(None).http_status_as_error(false).build().into();
        let done = fetch_part(&agent, &Part { name: "file", address, size: 10, sum }, &to, &mut |_| {});
        (done.is_ok(), std::fs::read(&to).ok(), asked.join().unwrap())
    }

    #[test]
    fn a_file_goes_on_from_where_it_stopped() {
        let whole = || b"abcdefghij".to_vec();
        let (done, kept, asked) = fetched(b"abcd", vec![("206 Partial Content", b"efghij".to_vec())]);
        assert_eq!((done, kept, asked), (true, Some(whole()), vec!["range: bytes=4-".to_owned()]));
        // A server that sends all of it again.
        let (done, kept, _) = fetched(b"abcd", vec![("200 OK", whole())]);
        assert_eq!((done, kept), (true, Some(whole())));
        // It was whole already, so nothing is asked.
        assert_eq!(fetched(b"abcdefghij", vec![]), (true, Some(whole()), vec![]));
    }

    #[test]
    fn what_has_come_is_kept_unless_it_is_wrong() {
        let (done, kept, _) = fetched(b"abcd", vec![("503 Service Unavailable", vec![])]);
        assert_eq!((done, kept), (false, Some(b"abcd".to_vec())));
        let (done, kept, _) = fetched(b"abcX", vec![("206 Partial Content", b"efghij".to_vec())]);
        assert_eq!((done, kept), (false, None));
    }

    #[test]
    fn a_sentence_cut_short_is_left_out() {
        assert_eq!(whole("رجل يقرأ. وخلفه با", true), "رجل يقرأ.");
        assert_eq!(whole("رجل يقرأ", false), "رجل يقرأ");
    }
}
