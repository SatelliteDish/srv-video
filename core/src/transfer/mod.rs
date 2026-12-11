//! Passes settings from one of someone's devices to another, such as from their computer to their phone.
//! See `Transfer.md`. **This isn't part of the srv spec.**
//!
//! One device [offers](Offer), and shows a [`Link`]. The other [receives](receive) with it. A server passes
//! messages between them, and can't read any.
use rand::RngCore as _;

mod cipher;
mod contents;
mod link;
mod relay;

pub use contents::{Contents, Follow, Parts, Saved};
pub use link::{DEFAULT_SERVER, Link, server};

use crate::{Error, Result};
use cipher::{Cipher, KEY_BYTES, Kind, Role};
use relay::Relay;

/// The most that fits through the server, once it's encrypted and encoded.
const MAX_BYTES: usize = 1024 * 1024;
const CHUNK_BYTES: usize = 16 * 1024;
const MAX_NAME_CHARS: usize = 64;

/// What to call this computer on the other device.
pub fn device_name() -> String {
    gethostname::gethostname().to_string_lossy().chars().take(MAX_NAME_CHARS).collect()
}

fn unexpected() -> Error {
    Error::Invalid("the other device said something unexpected, so this stopped".into())
}

/// Something waiting for whoever has its link.
pub struct Offer {
    relay: Relay,
    ours: Cipher,
    theirs: Cipher,
    link: Link,
    expires_at: u64,
}

/// An offer that someone with the link has answered.
pub struct Answered {
    relay: Relay,
    ours: Cipher,
    theirs: Cipher,
    /// What the other device calls itself. It isn't proof of anything, so ask before sending.
    pub device: String,
}

impl Offer {
    pub async fn start(server: &str) -> Result<Self> {
        link::check_server(server)?;
        let (relay, session, expires_at) = Relay::create(server).await?;
        let mut key = [0; KEY_BYTES];
        rand::rngs::OsRng.fill_bytes(&mut key);
        let (ours, theirs) = (Cipher::new(Role::Sender, &session, &key), Cipher::new(Role::Receiver, &session, &key));
        Ok(Self { relay, ours, theirs, link: Link { server: server.into(), session, key }, expires_at })
    }

    /// For showing to the other device, and nothing else: whoever has it can take what's sent.
    pub fn link(&self) -> &Link {
        &self.link
    }

    /// Unix seconds.
    pub fn expires_at(&self) -> u64 {
        self.expires_at
    }

    /// Waits for the other device.
    pub async fn answered(mut self) -> Result<Answered> {
        self.relay.joined().await?;
        let (Kind::Hello, name) = self.theirs.decrypt(&self.relay.receive().await?)? else { return Err(unexpected()) };
        let device: String = String::from_utf8_lossy(&name).chars().filter(|c| !c.is_control()).take(MAX_NAME_CHARS).collect();
        let device = if device.trim().is_empty() { "A device".into() } else { device.trim().to_string() };
        Ok(Answered { relay: self.relay, ours: self.ours, theirs: self.theirs, device })
    }
}

impl Answered {
    /// Sends it all, and waits for the other device to say that it has it.
    pub async fn send(mut self, contents: &Contents) -> Result<()> {
        let bytes = contents.to_bytes()?;
        if bytes.len() > MAX_BYTES {
            return Err(Error::Invalid("that's too much to send at once".into()));
        }
        let mut chunks = bytes.chunks(CHUNK_BYTES).peekable();
        while let Some(chunk) = chunks.next() {
            let last = chunks.peek().is_none();
            let sent = self.relay.send(&self.ours.encrypt(if last { Kind::Last } else { Kind::Part }, chunk)).await;
            // The other device can have it all, say so and leave before the server says this was sent. If it
            // didn't, then hearing from it fails as well.
            if !last {
                sent?;
            }
        }
        let (Kind::Done, _) = self.theirs.decrypt(&self.relay.receive().await?)? else { return Err(unexpected()) };
        self.relay.close().await;
        Ok(())
    }
}

/// Takes what's on offer, calling this device `name`. Nothing is saved: see [`Contents::save`].
pub async fn receive(link: &Link, name: &str) -> Result<Contents> {
    let mut relay = Relay::join(&link.server, &link.session).await?;
    let (mut ours, mut theirs) = (Cipher::new(Role::Receiver, &link.session, &link.key), Cipher::new(Role::Sender, &link.session, &link.key));
    relay.send(&ours.encrypt(Kind::Hello, name.as_bytes())).await?;

    let mut bytes = Vec::new();
    loop {
        let (kind, part) = theirs.decrypt(&relay.receive().await?)?;
        bytes.extend(part);
        if bytes.len() > MAX_BYTES {
            return Err(Error::Invalid("the other device sent too much".into()));
        }
        match kind {
            Kind::Part => {}
            Kind::Last => break,
            Kind::Hello | Kind::Done => return Err(unexpected()),
        }
    }
    // It's all here, so it doesn't matter if the other device leaves as soon as it hears that.
    let _ = relay.send(&ours.encrypt(Kind::Done, &[])).await;
    relay.close().await;
    Contents::from_bytes(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{account::tests::sample_named, watch::FeedSummary};
    use futures_util::{SinkExt as _, StreamExt as _};
    use serde_json::{Value, json};
    use std::sync::{Arc, Mutex};
    use tokio::{net::TcpListener, sync::mpsc};
    use tokio_tungstenite::{accept_async, tungstenite::Message};

    const SESSION: &str = "AAAAAAAAAAAAAAAAAAAAAA";

    /// A transfer server that only ever has one session, and remembers everything it saw. With `hasty`, it
    /// says that something was sent as late as the real one can: after the other device's answer.
    async fn server(hasty: bool) -> (String, Arc<Mutex<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(String::new()));
        let peers: Arc<Mutex<Vec<mpsc::UnboundedSender<Value>>>> = Arc::default();
        tokio::spawn({
            let seen = seen.clone();
            async move {
                while let Ok((stream, _)) = listener.accept().await {
                    let (seen, peers) = (seen.clone(), peers.clone());
                    tokio::spawn(async move {
                        let (mut out, mut incoming) = accept_async(stream).await.unwrap().split();
                        let (tx, mut rx) = mpsc::unbounded_channel::<Value>();
                        tokio::spawn(async move {
                            while let Some(message) = rx.recv().await {
                                if out.send(Message::text(message.to_string())).await.is_err() {
                                    break;
                                }
                            }
                        });
                        let mut me = 0;
                        let tell = |who: usize, message: Value| peers.lock().unwrap().get(who).map(|peer| peer.send(message));
                        while let Some(Ok(message)) = incoming.next().await {
                            let Message::Text(text) = message else { continue };
                            seen.lock().unwrap().push_str(&text);
                            let said: Value = serde_json::from_str(&text).unwrap();
                            match said["action"].as_str().unwrap() {
                                "create" => {
                                    peers.lock().unwrap().push(tx.clone());
                                    tell(0, json!({ "type": "created", "session": SESSION, "expires_at": 5 }));
                                }
                                "join" if said["session"] != SESSION || peers.lock().unwrap().len() != 1 => {
                                    let _ = tx.send(json!({ "type": "error", "code": "not-found", "message": "That session isn't available" }));
                                }
                                "join" => {
                                    me = 1;
                                    peers.lock().unwrap().push(tx.clone());
                                    tell(0, json!({ "type": "joined" }));
                                    tell(1, json!({ "type": "joined" }));
                                }
                                _ => {
                                    tell(1 - me, json!({ "type": "data", "data": said["data"] }));
                                    if hasty {
                                        tokio::time::sleep(std::time::Duration::from_millis(60)).await;
                                    }
                                    tell(me, json!({ "type": "sent" }));
                                }
                            }
                        }
                        tell(1 - me, json!({ "type": "left" }));
                    });
                }
            }
        });
        (url, seen)
    }

    fn contents(follows: usize) -> Contents {
        let follow = |i: usize| Follow {
            url: format!("https://host.example/feeds/{i}.xml"),
            summary: FeedSummary { title: format!("Feed {i}"), description: "About it".into(), link: String::new(), image: None },
        };
        Contents { follows: (0..follows).map(follow).collect(), host: Some("https://host.example".into()), accounts: vec![sample_named("Alice")] }
    }

    #[tokio::test]
    async fn a_transfer_arrives_and_the_server_sees_none_of_it() {
        for (follows, hasty) in [(0, false), (2000, false), (3, true)] {
            let (url, seen) = server(hasty).await;
            let offer = Offer::start(&url).await.unwrap();
            let link = Link::parse(&offer.link().to_string()).unwrap();
            let receiving = tokio::spawn(async move { receive(&link, "Phone\n📱").await });
            let key = base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, offer.link().key);
            let answered = offer.answered().await.unwrap();
            assert_eq!(answered.device, "Phone📱");
            let sent = contents(follows);
            answered.send(&sent).await.unwrap();
            let received = receiving.await.unwrap().unwrap();
            assert_eq!((&received.follows, &received.host), (&sent.follows, &sent.host));
            assert_eq!(received.accounts[0].fingerprint(), sent.accounts[0].fingerprint());

            let seen = seen.lock().unwrap();
            assert!(!seen.is_empty() && !seen.contains(&key) && !seen.contains("host.example") && !seen.contains("PRIVATE"));
        }
    }

    #[tokio::test]
    async fn knowing_the_session_isnt_enough() {
        let (url, _) = server(false).await;
        let offer = Offer::start(&url).await.unwrap();
        let guess = Link { key: [0; KEY_BYTES], ..offer.link().clone() };
        let guessing = tokio::spawn(async move { receive(&guess, "Trust me").await.map(|_| ()) });
        assert!(offer.answered().await.is_err_and(|e| e.to_string().contains("trusted")));
        assert!(guessing.await.unwrap().is_err());
    }

    #[tokio::test]
    async fn giving_up_is_heard_on_the_other_side() {
        let (url, _) = server(false).await;
        let offer = Offer::start(&url).await.unwrap();
        let link = offer.link().clone();
        let receiving = tokio::spawn(async move { receive(&link, "Phone").await });
        drop(offer.answered().await.unwrap());
        assert!(receiving.await.unwrap().unwrap_err().to_string().contains("left"));
        let (url, _) = server(false).await;
        let nobody = Link { server: url, session: SESSION.into(), key: [0; KEY_BYTES] };
        assert!(receive(&nobody, "Phone").await.unwrap_err().to_string().contains("isn't available"));
    }
}
