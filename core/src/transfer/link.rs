//! What one device shows another to start a transfer: `srv://transfer?code=…`. It's what a QR code has in
//! it, and opens the phone app.
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use std::{fmt, net::IpAddr};

use super::cipher::KEY_BYTES;
use crate::{Error, Result};

/// The transfer server that's used unless something says otherwise.
pub const DEFAULT_SERVER: &str = "wss://transfer.srv-video.org";
/// Uses another transfer server, such as one of your own.
const SERVER_ENV: &str = "SRV_TRANSFER_SERVER";

const PREFIX: &str = "srv://transfer?";
const VERSION: &str = "1";
const SESSION_CHARS: usize = 22;

/// The server to send through: the default, or what `SRV_TRANSFER_SERVER` says.
pub fn server() -> String {
    std::env::var(SERVER_ENV).ok().filter(|url| !url.trim().is_empty()).unwrap_or_else(|| DEFAULT_SERVER.into())
}

/// Everything needed to take what's on offer. Whoever has one can, so it's only for showing to the other
/// device.
#[derive(Clone, PartialEq, Eq)]
pub struct Link {
    pub(super) server: String,
    pub(super) session: String,
    pub(super) key: [u8; KEY_BYTES],
}

impl Link {
    /// Reads a link, or only the code from one.
    pub fn parse(text: &str) -> Result<Self> {
        let text = text.trim();
        let (mut code, mut server) = (text.to_string(), server());
        if let Some(query) = text.strip_prefix(PREFIX) {
            let query: Vec<(String, String)> = reqwest::Url::parse(&format!("srv://transfer/?{query}"))
                .map(|url| url.query_pairs().into_owned().collect())
                .unwrap_or_default();
            let find = |name: &str| query.iter().find(|(key, _)| key == name).map(|(_, value)| value.clone());
            code = find("code").unwrap_or_default();
            server = find("server").unwrap_or_else(|| DEFAULT_SERVER.into());
        }
        check_server(&server)?;

        let invalid = || Error::Invalid("that isn't a transfer code".into());
        let [version, session, key] = code.split('.').collect::<Vec<_>>().try_into().map_err(|_| invalid())?;
        let is_session = session.len() == SESSION_CHARS && session.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        let key = URL_SAFE_NO_PAD.decode(key).ok().and_then(|key| key.try_into().ok()).filter(|_| is_session).ok_or_else(invalid)?;
        if version != VERSION {
            return Err(Error::Invalid("that code is from a different version of srv: update both devices".into()));
        }
        Ok(Self { server, session: session.into(), key })
    }
}

impl fmt::Display for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{PREFIX}code={VERSION}.{}.{}", self.session, URL_SAFE_NO_PAD.encode(self.key))?;
        if self.server != DEFAULT_SERVER {
            let server: String = reqwest::Url::parse_with_params("srv://transfer/", [("server", &self.server)]).map_err(|_| fmt::Error)?.query().unwrap_or_default().into();
            write!(f, "&{server}")?;
        }
        Ok(())
    }
}

/// Leaves the key out, as this ends up in logs.
impl fmt::Debug for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Link").field("server", &self.server).finish_non_exhaustive()
    }
}

/// A link can come from anywhere, so this only goes where one should lead. What's sent is encrypted either
/// way, but plain `ws://` would show others when, and is only any use on your own network.
pub(super) fn check_server(server: &str) -> Result<()> {
    let refused = |why: &str| Err(Error::Invalid(format!("\"{server}\" can't be used as a transfer server: {why}")));
    let Ok(url) = reqwest::Url::parse(server) else { return refused("it isn't an address") };
    match url.scheme() {
        "wss" => Ok(()),
        "ws" if url.host_str().is_some_and(is_nearby) => Ok(()),
        "ws" => refused("it needs wss://"),
        _ => refused("it needs to start with wss://"),
    }
}

fn is_nearby(host: &str) -> bool {
    match host.trim_matches(['[', ']']).parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        Ok(IpAddr::V6(ip)) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
        Err(_) => host == "localhost" || host.ends_with(".local"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CODE: &str = "1.AAAAAAAAAAAAAAAAAAAAAA.AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";

    #[test]
    fn links_are_read_back() {
        let usual = Link::parse(CODE).unwrap();
        assert_eq!((usual.key[31], usual.server.as_str()), (31, DEFAULT_SERVER));
        assert_eq!(usual.to_string(), format!("srv://transfer?code={CODE}"));
        let elsewhere = Link { server: "ws://192.168.1.5:3002/a?b=c&d".into(), ..usual.clone() };
        for link in [usual, elsewhere] {
            assert_eq!(Link::parse(&format!(" {link}\n")).unwrap(), link);
        }
    }

    #[test]
    fn what_isnt_a_link_is_refused() {
        for bad in ["", "hello", "1.a.b", "srv://transfer?", "srv://transfer?code=", "https://srv-video.org/transfer", &CODE[..60], &format!("{CODE}.x")] {
            assert!(Link::parse(bad).is_err(), "{bad}");
        }
        assert!(Link::parse(&CODE.replacen('1', "2", 1)).unwrap_err().to_string().contains("version"));
    }

    #[test]
    fn links_only_lead_to_transfer_servers() {
        for ok in ["wss://relay.example", "ws://127.0.0.1:1", "ws://localhost:1", "ws://10.0.2.2:3002", "ws://[::1]:2", "ws://desk.local"] {
            assert!(check_server(ok).is_ok(), "{ok}");
        }
        for bad in ["ws://relay.example", "ws://8.8.8.8", "https://relay.example", "file:///etc/passwd", "relay.example", ""] {
            assert!(check_server(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn keys_stay_out_of_logs() {
        assert!(!format!("{:?}", Link::parse(CODE).unwrap()).contains("31"));
    }
}
