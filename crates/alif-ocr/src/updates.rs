//! Looks for a newer version of the app, only when the person wants that.

use anyhow::{anyhow, ensure, Context, Result};
use serde_json::Value;
use std::time::Duration;

const PLACE: &str = "https://api.github.com/repos/adam76064/Alif-OCR/releases/latest";
/// Where a person gets the new version.
pub const DOWNLOADS: &str = "https://github.com/adam76064/Alif-OCR/releases/latest";

/// The number of the newest version, if it is newer than `mine`. Nothing about the person or their books is sent.
pub fn newer_version(mine: &str) -> Result<Option<String>> {
    let failed = |why: String| anyhow!("could not look for a new version: {why}");
    let answer = crate::lens::agent(Duration::from_secs(20)).get(PLACE).call();
    let mut answer = answer.map_err(|e| failed(e.to_string()))?;
    // Nothing was released yet.
    if answer.status() == 404 {
        return Ok(None);
    }
    ensure!(answer.status().is_success(), failed(answer.status().to_string()));
    let answer: Value = serde_json::from_str(&answer.body_mut().read_to_string()?).context("the answer is not JSON")?;
    let newest = answer["tag_name"].as_str().unwrap_or_default().trim_start_matches('v');
    Ok((parts(newest) > parts(mine)).then(|| newest.to_owned()))
}

fn parts(version: &str) -> Vec<u32> {
    version.split('.').map(|p| p.parse().unwrap_or(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_by_their_numbers() {
        assert!(parts("0.10.0") > parts("0.9.3"));
        assert!(parts("1.0") > parts("0.9.9"));
        assert!(parts("0.1.0") <= parts("0.1.0"));
    }
}
