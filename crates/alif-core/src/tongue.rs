//! The language a book is written in.

use crate::Project;
use anyhow::Result;
use serde::{Deserialize, Serialize};

/// English is read beside every one of them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tongue {
    #[default]
    Arabic,
    Persian,
    /// Also a book in Arabic and French.
    French,
}

const TONGUE: &str = "tongue";

impl Tongue {
    /// As it is written in files.
    pub fn code(self) -> &'static str {
        match self {
            Tongue::Arabic => "ar",
            Tongue::Persian => "fa",
            Tongue::French => "fr",
        }
    }
}

impl Project {
    pub fn tongue(&self) -> Result<Tongue> {
        let kept = self.note(TONGUE)?;
        Ok(kept.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default())
    }

    /// Counts for the pages that are read from now on.
    pub fn set_tongue(&mut self, tongue: Tongue) -> Result<()> {
        self.set_note(TONGUE, Some(&serde_json::to_string(&tongue)?))
    }
}
