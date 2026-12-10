//! Logging in: prove you hold an account's private key, get a short-lived bearer token.
//!
//! 1. `POST CHALLENGE { public_key }` → `{ nonce }` (single-use, expires in a minute)
//! 2. Sign [`signed_message`]`(audience, nonce)`, where `audience` is the
//!    [`audience_of`](super::audience_of) the host you connected to: its `host[:port]`, plus its
//!    path if it's mounted under one.
//! 3. `POST TOKEN { public_key, nonce, audience, signature }` → `{ token, expires_at, .. }`
//! 4. Send `Authorization: Bearer <token>` on every other request.
//!
//! The server only accepts an audience naming itself: its public URL, or
//! loopback on its own port (for clients on the same machine). So a host you log in to can't
//! relay your signature to log in elsewhere as you. `Host` headers are never trusted for
//! this, since whoever sends the request controls them.
use serde::{Deserialize, Serialize};

pub const CHALLENGE: &str = "/api/v1/auth/challenge";
pub const TOKEN: &str = "/api/v1/auth/token";

/// Tokens last this long; clients log in again after.
pub const TOKEN_LIFETIME_SECS: u64 = 60 * 60;
/// Nonces must be used within this long.
pub const NONCE_LIFETIME_SECS: u64 = 60;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChallengeRequest {
    /// SPKI PEM.
    pub public_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChallengeResponse {
    pub nonce: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenRequest {
    pub public_key: String,
    pub nonce: String,
    pub audience: String,
    /// Base64 RSASSA-PSS/SHA-256 signature of [`signed_message`].
    pub signature: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenResponse {
    pub token: String,
    /// Unix seconds.
    pub expires_at: u64,
    pub fingerprint: String,
    pub is_admin: bool,
}

/// What a bearer token says. Issued and checked only by the host that signed it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Claims {
    /// Account fingerprint.
    pub sub: String,
    pub iat: u64,
    pub exp: u64,
}

/// The exact bytes a client signs to log in.
pub fn signed_message(audience: &str, nonce: &str) -> String {
    format!("srv-auth-v1\n{audience}\n{nonce}")
}

#[cfg(feature = "client")]
impl super::ApiClient {
    pub(super) async fn login(&self) -> crate::Result<super::Session> {
        use crate::account;

        let public_key = account::public_key_to_pem(&self.account().public_key());
        let challenge: ChallengeResponse = super::client::parse(
            self.http()
                .post(self.url(CHALLENGE))
                .json(&ChallengeRequest { public_key: public_key.clone() })
                .send()
                .await?,
        )
        .await?;

        let audience = super::audience_of(self.base_url());
        let signature = self.account().sign(signed_message(&audience, &challenge.nonce).as_bytes());
        let token: TokenResponse = super::client::parse(
            self.http()
                .post(self.url(TOKEN))
                .json(&TokenRequest { public_key, nonce: challenge.nonce, audience, signature })
                .send()
                .await?,
        )
        .await?;

        Ok(super::Session {
            token: token.token,
            expires_at: token.expires_at,
            fingerprint: token.fingerprint,
            is_admin: token.is_admin,
        })
    }
}
