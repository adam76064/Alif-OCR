//! Puts the keeper of shared books into a person's own account at Cloudflare.

use crate::{code, secret};
use anyhow::{anyhow, bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use ureq::http::Request;

const API: &str = "https://api.cloudflare.com/client/v4";
/// What the service is called in the account.
const NAME: &str = "alif-ocr-team";
const PROGRAM: &str = include_str!("../../../cloud/service.js");
const RULES: &[u8] = include_bytes!("../../../cloud/room.wasm");
/// The service was made for a runtime of this day.
const DAY: &str = "2026-12-01";
/// The storage of the service. A new kind of it would get a new tag.
const TAG: &str = "v1";
/// Cloudflare's number for an account that has no address for its services yet.
const NO_ADDRESS: i64 = 10007;

/// A page where a token with just the right permissions can be made.
pub const TOKEN_PAGE: &str = "https://dash.cloudflare.com/?to=/:account/api-tokens&permissionGroupKeys=%5B%7B%22key%22%3A%22workers_scripts%22%2C%22type%22%3A%22edit%22%7D%2C%7B%22key%22%3A%22account_settings%22%2C%22type%22%3A%22read%22%7D%5D&name=Alif-OCR";

/// A service that was set up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Service {
    /// Where it answers, beginning with "https".
    pub url: String,
    /// Lets this person start teams there.
    pub owner: String,
}

impl Service {
    /// A new place there for one book.
    pub fn room(&self) -> String {
        format!("{}/{}", self.url.replacen("http", "ws", 1), secret())
    }

    /// Waits until it answers. A new address takes a while to be known everywhere.
    pub fn wait(&self, patience: Duration) -> Result<()> {
        let start = Instant::now();
        loop {
            let answer = agent().get(&self.url).call();
            if answer.is_ok_and(|mut a| a.body_mut().read_to_string().is_ok_and(|t| t.contains("\"alif\""))) {
                return Ok(());
            }
            ensure!(start.elapsed() < patience, "the new service does not answer yet");
            std::thread::sleep(Duration::from_secs(3));
        }
    }
}

fn agent() -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(60)))
        .http_status_as_error(false)
        // The token goes to Cloudflare and nowhere else.
        .max_redirects(0)
        .tls_config(tls);
    config.build().into()
}

struct Api<'a> {
    base: &'a str,
    token: &'a str,
    agent: ureq::Agent,
}

/// What Cloudflare said no with: its number and its words.
#[derive(Debug)]
struct Refused(i64, String);

impl Api<'_> {
    fn ask(&self, method: &str, path: &str, kind: &str, body: Vec<u8>) -> Result<std::result::Result<Value, Refused>> {
        let request = Request::builder()
            .method(method)
            .uri(format!("{}{path}", self.base))
            .header("Authorization", format!("Bearer {}", self.token))
            .header("Content-Type", kind)
            .body(body)
            .context("Cloudflare refused the token")?;
        let mut answer = self.agent.run(request).map_err(|e| anyhow!("Cloudflare did not answer: {e}"))?;
        let status = answer.status().as_u16();
        let text = answer.body_mut().read_to_string().context("Cloudflare did not answer")?;
        let said: Value = serde_json::from_str(&text).unwrap_or_default();
        if said["success"] == true {
            return Ok(Ok(said["result"].clone()));
        }
        ensure!(!matches!(status, 401 | 403), "Cloudflare refused the token");
        let first = &said["errors"][0];
        let words = first["message"].as_str().map_or(format!("error {status}"), Into::into);
        Ok(Err(Refused(first["code"].as_i64().unwrap_or(0), words)))
    }

    fn get(&self, path: &str) -> Result<std::result::Result<Value, Refused>> {
        self.ask("GET", path, "application/json", Vec::new())
    }

    fn send(&self, method: &str, path: &str, what: Value) -> Result<Value> {
        good(self.ask(method, path, "application/json", what.to_string().into_bytes())?)
    }
}

fn good(answer: std::result::Result<Value, Refused>) -> Result<Value> {
    answer.map_err(|Refused(code, words)| match code {
        // It is not a token, or not a valid one.
        6003 | 9109 | 10000 | 10001 => anyhow!("Cloudflare refused the token"),
        _ => anyhow!("Cloudflare says: {words}"),
    })
}

/// The program with what it needs, as the form that Cloudflare takes.
fn form(owner: &str, is_new: bool) -> (String, Vec<u8>) {
    let mut about = json!({
        "main_module": "service.js",
        "compatibility_date": DAY,
        "bindings": [
            { "type": "durable_object_namespace", "name": "ROOM", "class_name": "Room" },
            { "type": "secret_text", "name": "OWNER", "text": owner },
        ],
    });
    if is_new {
        about["migrations"] = json!({ "new_tag": TAG, "steps": [{ "new_sqlite_classes": ["Room"] }] });
    }
    let edge = format!("alif-{}", secret());
    let mut body = Vec::new();
    let about = about.to_string();
    let parts: [(&str, &str, &[u8]); 3] = [
        ("metadata", "application/json", about.as_bytes()),
        ("service.js", "application/javascript+module", PROGRAM.as_bytes()),
        ("room.wasm", "application/wasm", RULES),
    ];
    for (name, kind, what) in parts {
        let file = if name == "metadata" { String::new() } else { format!("; filename=\"{name}\"") };
        let head = format!("--{edge}\r\nContent-Disposition: form-data; name=\"{name}\"{file}\r\n");
        body.extend(format!("{head}Content-Type: {kind}\r\n\r\n").into_bytes());
        body.extend(what);
        body.extend(b"\r\n");
    }
    body.extend(format!("--{edge}--\r\n").into_bytes());
    (format!("multipart/form-data; boundary={edge}"), body)
}

/// Sets the service up, or brings the one that is there up to date. `before` is what is known of it.
pub fn set_up(token: &str, before: Option<&Service>) -> Result<Service> {
    set_up_at(API, token, before)
}

fn set_up_at(base: &str, token: &str, before: Option<&Service>) -> Result<Service> {
    let api = Api { base, token, agent: agent() };
    let accounts = good(api.get("/accounts?per_page=5")?)?;
    let account = match accounts.as_array().map(Vec::as_slice) {
        Some([one]) => one["id"].as_str().context("Cloudflare refused the token")?,
        Some([]) | None => bail!("Cloudflare refused the token"),
        _ => bail!("the token is not for one account"),
    };
    let workers = format!("/accounts/{account}/workers");
    let scripts = good(api.get(&format!("{workers}/scripts"))?)?;
    let mut scripts = scripts.as_array().into_iter().flatten();
    let is_new = !scripts.any(|s| s["id"] == NAME && s["migration_tag"] == TAG);
    let owner = before.map_or_else(secret, |b| b.owner.clone());
    let (kind, body) = form(&owner, is_new);
    good(api.ask("PUT", &format!("{workers}/scripts/{NAME}"), &kind, body)?)?;
    let address = match api.get(&format!("{workers}/subdomain"))? {
        Err(Refused(NO_ADDRESS, _)) => Value::Null,
        other => good(other)?,
    };
    let address = match address["subdomain"].as_str() {
        Some(address) => address.to_owned(),
        None => {
            let address = format!("alif-{}{}", code(), code());
            api.send("PUT", &format!("{workers}/subdomain"), json!({ "subdomain": address }))?;
            address
        }
    };
    let on = json!({ "enabled": true, "previews_enabled": false });
    api.send("POST", &format!("{workers}/scripts/{NAME}/subdomain"), on)?;
    Ok(Service { url: format!("https://{NAME}.{address}.workers.dev"), owner })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// A stand-in for Cloudflare that gives these answers in turn, and notes what it was asked.
    fn cloudflare(answers: Vec<(u16, Value)>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let door = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", door.local_addr().unwrap());
        let work = move || {
            let answer = |(status, what): (u16, Value)| {
                let (mut link, _) = door.accept().unwrap();
                let (mut heard, mut some) = (Vec::new(), [0; 65536]);
                loop {
                    let n = link.read(&mut some).unwrap();
                    heard.extend(&some[..n]);
                    let text = String::from_utf8_lossy(&heard).to_lowercase();
                    let Some(end) = heard.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                    let long = text.split("content-length: ").nth(1).and_then(|t| t.split("\r\n").next()?.parse().ok());
                    if heard.len() >= end + 4 + long.unwrap_or(0) {
                        break;
                    }
                }
                let what = what.to_string();
                let head =
                    format!("HTTP/1.1 {status} x\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", what.len());
                link.write_all(format!("{head}{what}").as_bytes()).unwrap();
                String::from_utf8_lossy(&heard).into_owned()
            };
            answers.into_iter().map(answer).collect()
        };
        (base, std::thread::spawn(work))
    }

    fn fine(result: Value) -> (u16, Value) {
        (200, json!({ "success": true, "errors": [], "result": result }))
    }

    #[test]
    fn a_new_account_gets_a_service_and_an_address() {
        let none = json!({ "success": false, "errors": [{ "code": NO_ADDRESS, "message": "no subdomain" }] });
        let accounts = fine(json!([{ "id": "abc" }]));
        let ok = || fine(json!({}));
        let (base, heard) = cloudflare(vec![accounts, fine(json!([])), ok(), (404, none), ok(), ok()]);
        let service = set_up_at(&base, "t0ken", None).unwrap();
        let heard = heard.join().unwrap();
        let first: Vec<&str> = heard.iter().map(|h| h.split(" HTTP").next().unwrap()).collect();
        assert_eq!(
            first,
            [
                "GET /accounts?per_page=5",
                "GET /accounts/abc/workers/scripts",
                "PUT /accounts/abc/workers/scripts/alif-ocr-team",
                "GET /accounts/abc/workers/subdomain",
                "PUT /accounts/abc/workers/subdomain",
                "POST /accounts/abc/workers/scripts/alif-ocr-team/subdomain",
            ]
        );
        assert!(heard.iter().all(|h| h.to_lowercase().contains("authorization: bearer t0ken")));
        assert!(heard[2].contains(&service.owner) && heard[2].contains("new_sqlite_classes"));
        assert!(service.url.starts_with("https://alif-ocr-team.alif-") && service.url.ends_with(".workers.dev"));
        assert!(service.room().starts_with("wss://alif-ocr-team."));
    }

    #[test]
    fn a_service_that_is_there_keeps_its_owner() {
        let before = Service { url: String::new(), owner: "mine".into() };
        let scripts = json!([{ "id": NAME, "migration_tag": TAG }]);
        let address = fine(json!({ "subdomain": "someone" }));
        let ok = || fine(json!({}));
        let (base, heard) = cloudflare(vec![fine(json!([{ "id": "abc" }])), fine(scripts), ok(), address, ok()]);
        let service = set_up_at(&base, "t", Some(&before)).unwrap();
        let url = "https://alif-ocr-team.someone.workers.dev";
        assert_eq!(service, Service { url: url.into(), owner: "mine".into() });
        assert!(!heard.join().unwrap()[2].contains("new_sqlite_classes"));
    }

    #[test]
    fn a_wrong_token_is_told_of() {
        let no = json!({ "success": false, "errors": [{ "code": 9109, "message": "Invalid access token" }] });
        let (base, _) = cloudflare(vec![(403, no)]);
        assert_eq!(set_up_at(&base, "t", None).unwrap_err().to_string(), "Cloudflare refused the token");
        let two = json!([{ "id": "a" }, { "id": "b" }]);
        let (base, _) = cloudflare(vec![fine(two)]);
        assert_eq!(set_up_at(&base, "t", None).unwrap_err().to_string(), "the token is not for one account");
    }

    /// When this fails, run cloud/build.sh.
    #[test]
    fn the_rules_at_cloudflare_are_those_of_the_app() {
        let sources = [
            include_str!("../../alif-team/src/lib.rs"),
            include_str!("../../alif-team/src/room.rs"),
            include_str!("../../alif-team/src/words.rs"),
            include_str!("../../../cloud/src/lib.rs"),
        ];
        let all = sources.concat().replace('\r', "");
        let hash: String = Sha256::digest(all).iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hash, include_str!("../../../cloud/room.from").trim(), "run cloud/build.sh");
    }
}
