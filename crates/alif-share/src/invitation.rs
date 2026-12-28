//! What a leader sends to those who should join: one piece of text that says where the keeper is and lets them ask.

use anyhow::{bail, Context, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use iroh::EndpointAddr;
use serde::{Deserialize, Serialize};

/// Where the keeper of a shared book is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// On the leader's computer.
    Computer {
        at: EndpointAddr,
        /// Also reached through the internet, not only on the same network.
        online: bool,
        /// The leader's own relay, for connections that cannot be direct.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        relay: Option<String>,
    },
    /// A service on Cloudflare, by its address.
    Cloud { url: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Invitation {
    pub place: Place,
    pub secret: String,
    pub title: String,
}

const MARK: &str = "ALIF1-";

impl Invitation {
    pub fn text(&self) -> String {
        let json = serde_json::to_vec(self).expect("an invitation is plain data");
        format!("{MARK}{}", URL_SAFE_NO_PAD.encode(json))
    }

    /// Reads an invitation, also with the spaces and other text that messengers put around it.
    pub fn parse(text: &str) -> Result<Self> {
        let all: String = text.chars().filter(|c| !c.is_whitespace() && !c.is_control()).collect();
        let Some(at) = all.find(MARK) else { bail!("this is not an invitation") };
        let rest = &all[at + MARK.len()..];
        let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_').unwrap_or(rest.len());
        let json = URL_SAFE_NO_PAD.decode(&rest[..end]).ok().context("the invitation is not complete")?;
        let read: Self = serde_json::from_slice(&json).ok().context("the invitation is not complete")?;
        if let Place::Cloud { url } = &read.place {
            // Never without encryption, except to a service being tested on this computer.
            let here = url.starts_with("ws://127.0.0.1:") || url.starts_with("ws://localhost:");
            if !url.starts_with("wss://") && !here {
                bail!("this is not an invitation");
            }
        }
        Ok(read)
    }
}

/// The digits of a short code, whichever numerals were typed, if it is one.
pub fn code_of(text: &str) -> Option<String> {
    let digits = text.chars().filter(|c| !c.is_whitespace() && !matches!(c, '-' | '\u{200e}' | '\u{200f}'));
    let digits: Option<String> = digits
        .map(|c| match c {
            '0'..='9' => Some(c),
            '٠'..='٩' => char::from_digit(c as u32 - '٠' as u32, 10),
            '۰'..='۹' => char::from_digit(c as u32 - '۰' as u32, 10),
            _ => None,
        })
        .collect();
    digits.filter(|d| d.len() == 6)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_invitation_survives_a_messenger() {
        let cloud = |url: &str| Invitation {
            place: Place::Cloud { url: url.into() },
            secret: "s3cret".into(),
            title: "كتاب الأغاني".into(),
        };
        let mine = cloud("wss://x.workers.dev/room/1");
        let text = mine.text();
        let (a, b) = text.split_at(40);
        for sent in [text.clone(), format!("انضم إلينا:\n{a}\n  {b}\n"), format!("«{text}»")] {
            assert_eq!(Invitation::parse(&sent).unwrap(), mine);
        }
        assert!(Invitation::parse(a).unwrap_err().to_string().contains("not complete"));
        assert!(Invitation::parse("hello").is_err());
        assert!(Invitation::parse(&cloud("ws://example.com/1").text()).is_err());
    }

    #[test]
    fn a_code_can_be_typed_in_arabic_numerals() {
        assert_eq!(code_of(" 123 456 ").as_deref(), Some("123456"));
        assert_eq!(code_of("٠٩٨-٧٦٥").as_deref(), Some("098765"));
        assert_eq!(code_of("۱۲۳۴۵۶").as_deref(), Some("123456"));
        assert_eq!(code_of("12345"), None);
        assert_eq!(code_of("ALIF1-12"), None);
    }
}
