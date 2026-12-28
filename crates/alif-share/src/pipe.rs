//! A connection between a copy of the book and its keeper, whatever it runs through: whole messages of text in both
//! directions.

use crate::session::Fail;
use alif_team::No;
use anyhow::{bail, Context, Result};
use futures_util::{SinkExt, StreamExt};
use iroh::address_lookup::UserData;
use iroh::endpoint::{presets, Connection, RecvStream, RelayMode, SendStream};
use iroh::{Endpoint, EndpointAddr, RelayUrl, SecretKey};
use iroh_mdns_address_lookup::{DiscoveryEvent, MdnsAddressLookup};
use sha2::{Digest, Sha256};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio_tungstenite::tungstenite::{self, client::IntoClientRequest, Message};

/// The language of this app on a direct connection.
pub const ALPN: &[u8] = b"alif-ocr/team/1";
/// No message is longer: a page with its text, or a picture.
pub const LONGEST: usize = 30 << 20;

/// Both ends of a pipe look like this. It is over when either half is dropped.
pub struct Pipe {
    pub to: mpsc::UnboundedSender<String>,
    pub from: mpsc::Receiver<String>,
}

/// Two ends within this program.
pub fn inside() -> (Pipe, Pipe) {
    let (one, two) = (Middle::new(), Middle::new());
    let pass = |mut from: mpsc::UnboundedReceiver<String>, to: mpsc::Sender<String>| async move {
        while let Some(text) = from.recv().await {
            if to.send(text).await.is_err() {
                break;
            }
        }
    };
    tokio::spawn(pass(one.out, two.into));
    tokio::spawn(pass(two.out, one.into));
    (one.pipe, two.pipe)
}

/// A pipe and what the network side of it holds.
struct Middle {
    pipe: Pipe,
    out: mpsc::UnboundedReceiver<String>,
    into: mpsc::Sender<String>,
}

impl Middle {
    fn new() -> Self {
        let (to, out) = mpsc::unbounded_channel();
        let (into, from) = mpsc::channel(64);
        Self { pipe: Pipe { to, from }, out, into }
    }
}

async fn write(stream: &mut SendStream, text: &str) -> Result<()> {
    stream.write_all(&(text.len() as u32).to_be_bytes()).await?;
    Ok(stream.write_all(text.as_bytes()).await?)
}

async fn read(stream: &mut RecvStream) -> Result<String> {
    let mut length = [0; 4];
    stream.read_exact(&mut length).await?;
    let length = u32::from_be_bytes(length) as usize;
    if length > LONGEST {
        bail!("a message is too long");
    }
    // Grows with what really comes, so that nobody can take the memory with a number alone.
    let mut bytes = Vec::with_capacity(length.min(1 << 16));
    while bytes.len() < length {
        let most = (length - bytes.len()).min(1 << 16);
        let part = stream.read_chunk(most).await?.context("the connection ended")?;
        bytes.extend_from_slice(&part);
    }
    Ok(String::from_utf8(bytes)?)
}

/// Runs a pipe through a direct connection. `own` is an end that was opened for this connection alone.
fn direct(connection: Connection, mut send: SendStream, mut receive: RecvStream, own: Option<Endpoint>) -> Pipe {
    let Middle { pipe, mut out, into } = Middle::new();
    let closing = connection.clone();
    tokio::spawn(async move {
        while let Some(text) = out.recv().await {
            if write(&mut send, &text).await.is_err() {
                break;
            }
        }
        // What was said last has to arrive first.
        let _ = send.finish();
        let _ = tokio::time::timeout(Duration::from_secs(3), send.stopped()).await;
        closing.close(0u32.into(), b"");
        if let Some(own) = own {
            own.close().await;
        }
    });
    tokio::spawn(async move {
        while let Ok(text) = read(&mut receive).await {
            if into.send(text).await.is_err() {
                break;
            }
        }
        connection.close(0u32.into(), b"");
    });
    pipe
}

pub async fn accept(connection: Connection) -> Result<Pipe> {
    let (send, receive) = connection.accept_bi().await?;
    Ok(direct(connection, send, receive, None))
}

/// What finds a leader by the short code. Only a hash of the code is told around on the network.
fn sign(code: &str) -> String {
    let hash = Sha256::digest(format!("alif-ocr {code}").as_bytes());
    format!("alif:{}", hash.iter().take(12).map(|b| format!("{b:02x}")).collect::<String>())
}

pub fn show_code(endpoint: &Endpoint, code: Option<&str>) {
    endpoint.set_user_data_for_address_lookup(code.and_then(|c| UserData::try_from(sign(c)).ok()));
}

fn mdns() -> iroh_mdns_address_lookup::MdnsAddressLookupBuilder {
    MdnsAddressLookup::builder()
}

fn relay_of(relay: Option<&str>) -> Result<Option<RelayMode>> {
    let relay = relay.map(str::trim).filter(|r| !r.is_empty());
    let url = relay.map(|r| r.parse::<RelayUrl>().context("the address of the relay is wrong")).transpose()?;
    Ok(url.map(|url| RelayMode::custom([url])))
}

/// One end of direct connections. When it is not `online`, it talks to nobody outside the same network.
pub async fn endpoint(
    key: Option<[u8; 32]>,
    online: bool,
    relay: Option<&str>,
    code: Option<&str>,
) -> Result<Endpoint> {
    let mut builder = if online { Endpoint::builder(presets::N0) } else { Endpoint::builder(presets::Minimal) };
    match relay_of(relay)? {
        Some(relay) if online => builder = builder.relay_mode(relay),
        _ if !online => builder = builder.relay_mode(RelayMode::Disabled),
        _ => {}
    }
    if let Some(key) = key {
        builder = builder.secret_key(SecretKey::from_bytes(&key));
    }
    let endpoint = builder.alpns(vec![ALPN.to_vec()]).bind().await?;
    // Some networks and computers do not allow looking around. A whole invitation still works there.
    if let Ok(around) = mdns().advertise(code.is_some() || key.is_some()).build(endpoint.id()) {
        endpoint.address_lookup()?.add(around);
        // The code is for the same network only, so it is not told to the services of the internet.
        if let Some(code) = code.filter(|_| !online) {
            show_code(&endpoint, Some(code));
        }
    }
    Ok(endpoint)
}

/// Another door for the same network, beside one that is online. Only this one tells the code around.
pub async fn near(key: [u8; 32], code: Option<&str>) -> Result<Endpoint> {
    // It is another computer to the network, but always the same one.
    let key = Sha256::digest([&key[..], b"near"].concat()).into();
    endpoint(Some(key), false, None, code).await
}

/// Looks on the same network for the leader who shows a code.
pub async fn find(code: &str) -> Result<EndpointAddr> {
    let endpoint = Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Disabled).bind().await?;
    let around = mdns().advertise(false).build(endpoint.id()).context("this network does not allow looking around")?;
    let mut events = around.subscribe().await;
    let sign = sign(code);
    let look = async {
        while let Some(event) = events.next().await {
            if let DiscoveryEvent::Discovered { endpoint_info, .. } = event {
                if endpoint_info.data.user_data().is_some_and(|d| d.as_ref() == sign) {
                    return Some(EndpointAddr::from(endpoint_info));
                }
            }
        }
        None
    };
    let found = tokio::time::timeout(Duration::from_secs(12), look).await.ok().flatten();
    endpoint.close().await;
    found.context("nobody on this network shows this code. The firewall of the leader's computer may block Alif-OCR")
}

pub async fn connect(at: &EndpointAddr, online: bool, relay: Option<&str>) -> Result<Pipe> {
    let endpoint = endpoint(None, online, relay, None).await?;
    let connect = async {
        // A try that began before the leader was there goes on calling the old address, less and less often. So a
        // fresh one starts beside it every few seconds, and the first that gets through counts.
        let mut tries = JoinSet::new();
        let mut fresh = tokio::time::interval(Duration::from_secs(4));
        loop {
            tokio::select! {
                _ = fresh.tick() => {
                    let (endpoint, at) = (endpoint.clone(), at.clone());
                    tries.spawn(async move {
                        let connection = endpoint.connect(at, ALPN).await?;
                        let (send, receive) = connection.open_bi().await?;
                        anyhow::Ok((connection, send, receive))
                    });
                }
                Some(done) = tries.join_next() => match done? {
                    Err(e) if tries.is_empty() => return Err(e),
                    Err(_) => {}
                    good => return good,
                },
            }
        }
    };
    match tokio::time::timeout(Duration::from_secs(30), connect).await.context("no answer") {
        Ok(Ok((connection, send, receive))) => Ok(direct(connection, send, receive, Some(endpoint))),
        Ok(Err(e)) | Err(e) => {
            endpoint.close().await;
            Err(e)
        }
    }
}

/// Connects to the service on Cloudflare. `owner` proves that a team may be started there.
pub async fn web(url: &str, owner: Option<&str>) -> Result<Pipe> {
    let mut request = url.into_client_request()?;
    if let Some(owner) = owner {
        request.headers_mut().insert("Authorization", format!("Bearer {owner}").parse()?);
    }
    let connect = tokio_tungstenite::connect_async(request);
    let (socket, _) = match tokio::time::timeout(Duration::from_secs(30), connect).await.context("no answer")? {
        // The service keeps no such book any more.
        Err(tungstenite::Error::Http(no)) if no.status() == 404 && owner.is_none() => {
            return Err(Fail::No(No::NotMember).into())
        }
        done => done?,
    };
    let (mut send, mut receive) = socket.split();
    let Middle { pipe, mut out, into } = Middle::new();
    tokio::spawn(async move {
        // Answered by the network of Cloudflare without waking the service, so it costs nothing.
        let mut beat = tokio::time::interval(Duration::from_secs(25));
        loop {
            let sent = tokio::select! {
                text = out.recv() => match text {
                    Some(text) => send.send(Message::text(text)).await,
                    None => break,
                },
                _ = beat.tick() => send.send(Message::Ping(Vec::new().into())).await,
            };
            if sent.is_err() {
                break;
            }
        }
        let _ = send.close().await;
    });
    tokio::spawn(async move {
        // The answers to the beats come here too. Without any, the connection is dead.
        while let Ok(Some(Ok(message))) = tokio::time::timeout(Duration::from_secs(70), receive.next()).await {
            match message {
                Message::Text(text) if into.send(text.to_string()).await.is_err() => break,
                Message::Close(_) => break,
                _ => {}
            }
        }
    });
    Ok(pipe)
}
