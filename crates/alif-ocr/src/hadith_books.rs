//! Fetches the hadith books, once, when the person asks for them.

use alif_core::hadith::{book_from_csv, WHOLE};
use anyhow::{anyhow, bail, ensure, Context, Result};
use std::io::Read;
use std::path::Path;
use std::time::Duration;

const PLACE: &str =
    "https://raw.githubusercontent.com/mhashim6/Open-Hadith-Data/1515f6cba21efed20d8916bf55acef1dffa0d2d5";
/// The files in the order of `alif_core::hadith::BOOKS`, with their sizes.
const FILES: [(&str, usize); 9] = [
    ("Sahih_Al-Bukhari/sahih_al-bukhari", 4_613_832),
    ("Sahih_Muslim/sahih_muslim", 4_234_470),
    ("Sunan_Abu-Dawud/sunan_abu-dawud", 2_935_209),
    ("Sunan_Al-Tirmidhi/sunan_al-tirmidhi", 3_209_201),
    ("Sunan_Al-Nasai/sunan_al-nasai", 3_005_937),
    ("Sunan_Ibn-Maja/sunan_ibn-maja", 2_149_011),
    ("Maliks_Muwataa/maliks_muwataa", 718_991),
    ("Musnad_Ahmad_Ibn-Hanbal/musnad_ahmad_ibn-hanbal", 14_546_451),
    ("Sunan_Al-Darimi/sunan_al-darimi", 1_468_403),
];

/// Saves the nine books (Open-Hadith-Data, Open Database License) as one file. The file is only there once all
/// of them have come. `progress` gets the bytes that have come and those of all.
pub fn fetch_hadiths(to: &Path, progress: &mut dyn FnMut(usize, usize)) -> Result<()> {
    let agent = crate::lens::agent(Duration::from_secs(600));
    let total = FILES.iter().map(|f| f.1).sum();
    let mut done = 0;
    let mut text = String::new();
    for (book, (name, size)) in FILES.iter().enumerate() {
        let answer = agent.get(format!("{PLACE}/{name}_ahadith.utf8.csv")).call();
        let mut answer = answer.map_err(|e| anyhow!("the hadith books could not be fetched: {e}"))?;
        if !answer.status().is_success() {
            bail!("the hadith books could not be fetched: {}", answer.status());
        }
        let mut body = answer.body_mut().with_config().limit(*size as u64 + 1).reader();
        let mut csv = Vec::with_capacity(*size);
        let mut part = vec![0; 1 << 16];
        loop {
            let n = body.read(&mut part).map_err(|e| anyhow!("the hadith books could not be fetched: {e}"))?;
            if n == 0 {
                break;
            }
            csv.extend_from_slice(&part[..n]);
            progress(done + csv.len(), total);
        }
        ensure!(csv.len() == *size, "the hadith books could not be fetched: a file is not whole");
        done += size;
        text += &book_from_csv(book, std::str::from_utf8(&csv).context("the hadith file is broken")?)?;
    }
    text += WHOLE;
    if let Some(folder) = to.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let part = to.with_extension("part");
    std::fs::write(&part, text)
        .and_then(|()| std::fs::rename(&part, to))
        .with_context(|| format!("cannot save {}", to.display()))
}
