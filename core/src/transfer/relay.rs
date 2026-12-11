//! Talks to the transfer server, which passes messages between two devices. Its protocol is written up at
//! <https://srv-video.org/transfer>.
use futures_util::{SinkExt as _, StreamExt as _};
use serde::{Deserialize, Serialize};
use std::{collections::VecDeque, sync::Arc, time::Duration};
use tokio::{net::TcpStream, time::Instant};
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream, connect_async_tls_with_config, tungstenite::{Message, protocol::WebSocketConfig}};

use crate::{Error, Result};

/// How long the server keeps a session.
const SESSION: Duration = Duration::from_secs(10 * 60);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// More than the server ever sends.
const MAX_MESSAGE: usize = 64 * 1024;

#[derive(Debug, Serialize)]
#[serde(tag = "action", rename_all = "lowercase")]
enum Say<'a> {
    Create,
    Join { session: &'a str },
    Send { data: &'a str },
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Heard {
    Created { session: String, expires_at: u64 },
    Joined,
    Sent,
    Data { data: String },
    Left,
    Error { message: String },
}

pub struct Relay {
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
    /// What the other device said while this was waiting to hear that something had been sent.
    early: VecDeque<String>,
    /// The session doesn't last longer than this, and the server doesn't say when it ends.
    until: Instant,
}

fn invalid(message: impl Into<String>) -> Error {
    Error::Invalid(message.into())
}

/// Says which cryptography to use, as programs with more than one built in have no default.
fn tls() -> Connector {
    let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .expect("ring has the default versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
    Connector::Rustls(Arc::new(config))
}

impl Relay {
    async fn connect(server: &str) -> Result<Self> {
        let config = WebSocketConfig::default().max_message_size(Some(MAX_MESSAGE)).max_frame_size(Some(MAX_MESSAGE));
        let connecting = connect_async_tls_with_config(server, Some(config), true, Some(tls()));
        let (socket, _) = tokio::time::timeout(CONNECT_TIMEOUT, connecting)
            .await
            .map_err(|_| invalid("the transfer server took too long to answer"))?
            .map_err(|e| invalid(format!("couldn't reach the transfer server: {e}")))?;
        Ok(Self { socket, early: VecDeque::new(), until: Instant::now() + SESSION })
    }

    /// Starts a session, giving its id and when it ends.
    pub async fn create(server: &str) -> Result<(Self, String, u64)> {
        let mut relay = Self::connect(server).await?;
        relay.say(&Say::Create).await?;
        match relay.hear().await? {
            Heard::Created { session, expires_at } => Ok((relay, session, expires_at)),
            other => Err(unexpected(&other)),
        }
    }

    pub async fn join(server: &str, session: &str) -> Result<Self> {
        let mut relay = Self::connect(server).await?;
        relay.say(&Say::Join { session }).await?;
        relay.joined().await?;
        Ok(relay)
    }

    /// Waits for the other device.
    pub async fn joined(&mut self) -> Result<()> {
        match self.hear().await? {
            Heard::Joined => Ok(()),
            other => Err(unexpected(&other)),
        }
    }

    /// Sends, then waits until it's been passed on, as messages sent together can arrive in any order.
    pub async fn send(&mut self, data: &str) -> Result<()> {
        self.say(&Say::Send { data }).await?;
        loop {
            match self.hear().await? {
                Heard::Sent => return Ok(()),
                // Its answer can get here first.
                Heard::Data { data } => self.early.push_back(data),
                other => return Err(unexpected(&other)),
            }
        }
    }

    /// The next thing the other device says.
    pub async fn receive(&mut self) -> Result<String> {
        if let Some(data) = self.early.pop_front() {
            return Ok(data);
        }
        match self.hear().await? {
            Heard::Data { data } => Ok(data),
            other => Err(unexpected(&other)),
        }
    }

    pub async fn close(mut self) {
        // It's over either way.
        let _ = tokio::time::timeout(Duration::from_secs(2), self.socket.close(None)).await;
    }

    async fn say(&mut self, message: &Say<'_>) -> Result<()> {
        let text = serde_json::to_string(message)?;
        self.socket.send(Message::text(text)).await.map_err(|e| invalid(format!("the connection was lost: {e}")))
    }

    async fn hear(&mut self) -> Result<Heard> {
        loop {
            let next = tokio::time::timeout_at(self.until, self.socket.next()).await.map_err(|_| invalid("that took too long: start again with a new code"))?;
            return match next {
                Some(Ok(Message::Text(text))) => match serde_json::from_str(&text)? {
                    Heard::Left => Err(invalid("the other device left")),
                    Heard::Error { message } => Err(invalid(message)),
                    heard => Ok(heard),
                },
                Some(Ok(Message::Close(_))) | None => Err(invalid("the transfer server closed the connection")),
                Some(Ok(_)) => continue,
                Some(Err(e)) => Err(invalid(format!("the connection was lost: {e}"))),
            };
        }
    }
}

/// Not its debug form, as that could have what's being sent in it.
fn unexpected(heard: &Heard) -> Error {
    let what = match heard {
        Heard::Created { .. } => "created",
        Heard::Joined => "joined",
        Heard::Sent => "sent",
        Heard::Data { .. } => "data",
        Heard::Left => "left",
        Heard::Error { .. } => "error",
    };
    invalid(format!("the transfer server said \"{what}\" when it shouldn't have"))
}
