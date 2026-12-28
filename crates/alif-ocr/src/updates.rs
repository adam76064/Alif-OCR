//! Looks for a newer version of the app, only when the person wants that.

use anyhow::{anyhow, ensure, Context, Result};
use semver::Version;
use serde_json::Value;
use std::time::Duration;

const PLACE: &str = "https://api.github.com/repos/adam76064/Alif-OCR/releases?per_page=30";
/// Where a person gets the new version.
pub const DOWNLOADS: &str = "https://github.com/adam76064/Alif-OCR/releases";

/// The number of the newest version, if it is newer than `mine`. Nothing about the person or their books is sent.
pub fn newer_version(mine: &str) -> Result<Option<String>> {
    let failed = |why: String| anyhow!("could not look for a new version: {why}");
    let answer = crate::lens::agent(Duration::from_secs(20)).get(PLACE).call();
    let mut answer = answer.map_err(|e| failed(e.to_string()))?;
    ensure!(answer.status().is_success(), failed(answer.status().to_string()));
    let releases: Value =
        serde_json::from_str(&answer.body_mut().read_to_string()?).context("the answer is not JSON")?;
    Ok(newest(&releases, &Version::parse(mine)?).map(|v| v.to_string()))
}

/// The newest release after `mine`. Beta versions are only for those who have one already.
fn newest(releases: &Value, mine: &Version) -> Option<Version> {
    let names = releases.as_array()?.iter().filter_map(|r| r["tag_name"].as_str());
    let versions = names.filter_map(|name| Version::parse(name.trim_start_matches('v')).ok());
    versions.filter(|v| v > mine && (v.pre.is_empty() || !mine.pre.is_empty())).max()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn beta_versions_are_only_for_those_who_have_one() {
        let releases = json!([{"tag_name": "v0.3.0-beta.1"}, {"tag_name": "v0.2.0"}, {"tag_name": "v0.2.0-beta.10"}, {"tag_name": "test"}]);
        let after = |mine: &str| newest(&releases, &Version::parse(mine).unwrap()).map(|v| v.to_string());
        assert_eq!(after("0.1.0").as_deref(), Some("0.2.0"));
        assert_eq!(after("0.2.0"), None);
        assert_eq!(after("0.2.0-beta.2").as_deref(), Some("0.3.0-beta.1"));
        assert_eq!(after("0.3.0-beta.1"), None);
        assert_eq!(newest(&json!([]), &Version::new(0, 1, 0)), None);
    }

    #[test]
    fn a_finished_version_comes_after_its_betas() {
        let releases = json!([{"tag_name": "v0.2.0"}, {"tag_name": "v0.2.0-beta.10"}]);
        assert_eq!(newest(&releases, &Version::parse("0.2.0-beta.9").unwrap()).unwrap().to_string(), "0.2.0");
    }
}
