//! Challenge-response login and bearer tokens. The protocol is documented in
//! `srv_core::api::auth`.
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation};
use rand::RngCore as _;
use axum::{
    Json,
    extract::{FromRequestParts, Query, State},
    http::{header::AUTHORIZATION, request::Parts},
};
use srv_core::{
    Error, Result, account,
    api::{
        auth::{
            ChallengeRequest, ChallengeResponse, Claims, NONCE_LIFETIME_SECS, TOKEN_LIFETIME_SECS,
            TokenRequest, TokenResponse, signed_message,
        },
        audience_of,
    },
    dirs,
    host::{HostConfig, nonce},
    unix_now,
};
use std::{collections::HashMap, fs};

use crate::{Engine, error::{HttpError, JsonBody}, with_host};

const SECRET_FILE: &str = "jwt_secret";
/// How long a members-only feed's access tokens last. Each use still re-checks the feed's
/// list, so removing someone takes effect at once.
pub const ACCESS_TOKEN_LIFETIME_SECS: u64 = 6 * 60 * 60;

/// What an access token says: `sub` may watch `feed` (see `host::access`). Signed with a key
/// of its own, so access tokens and login tokens can't stand in for each other.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct AccessClaims {
    sub: String,
    feed: String,
    exp: u64,
}

/// What a nonce says: it was issued to `sub`, until `exp`. Signed, so a challenge needs nothing kept
/// and can be answered by another process. `jti` is what gets recorded once it's used.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct NonceClaims {
    sub: String,
    jti: String,
    exp: u64,
}

/// Token signing keys.
pub struct AuthState {
    encoding: EncodingKey,
    decoding: DecodingKey,
    access_encoding: EncodingKey,
    access_decoding: DecodingKey,
    nonce_encoding: EncodingKey,
    nonce_decoding: DecodingKey,
}

impl AuthState {
    /// Uses the secret in the data dir, creating it on first start. Deleting it logs
    /// everyone out.
    pub fn load_or_create(config: &HostConfig) -> Result<Self> {
        if let Some(secret) = &config.secret {
            return Ok(Self::from_secret(secret.as_bytes()));
        }
        let path = config.data_dir()?.join(SECRET_FILE);
        let secret = if path.try_exists()? {
            fs::read(&path)?
        } else {
            let mut secret = vec![0; 32];
            rand::rngs::OsRng.fill_bytes(&mut secret);
            dirs::write_atomic(&path, &secret, true)?;
            secret
        };
        Ok(Self::from_secret(&secret))
    }

    pub fn from_secret(secret: &[u8]) -> Self {
        use sha2::{Digest as _, Sha256};
        let access_secret = Sha256::new().chain_update(secret).chain_update(b"access").finalize();
        let nonce_secret = Sha256::new().chain_update(secret).chain_update(b"nonce").finalize();
        Self {
            encoding: EncodingKey::from_secret(secret),
            decoding: DecodingKey::from_secret(secret),
            access_encoding: EncodingKey::from_secret(&access_secret),
            access_decoding: DecodingKey::from_secret(&access_secret),
            nonce_encoding: EncodingKey::from_secret(&nonce_secret),
            nonce_decoding: DecodingKey::from_secret(&nonce_secret),
        }
    }

    fn issue(&self, fingerprint: &str) -> Result<(String, u64)> {
        let iat = unix_now();
        let claims = Claims { sub: fingerprint.to_string(), iat, exp: iat + TOKEN_LIFETIME_SECS };
        let token = jsonwebtoken::encode(&Header::new(Algorithm::HS256), &claims, &self.encoding)
            .map_err(|e| Error::Invalid(format!("could not issue token: {e}")))?;
        Ok((token, claims.exp))
    }

    fn verify(&self, token: &str) -> Option<Claims> {
        let validation = Validation::new(Algorithm::HS256);
        jsonwebtoken::decode::<Claims>(token, &self.decoding, &validation).ok().map(|d| d.claims)
    }

    fn issue_nonce(&self, fingerprint: &str) -> Result<String> {
        let mut id = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut id);
        let claims = NonceClaims { sub: fingerprint.into(), jti: URL_SAFE_NO_PAD.encode(id), exp: unix_now() + NONCE_LIFETIME_SECS };
        jsonwebtoken::encode(&Header::new(Algorithm::HS256), &claims, &self.nonce_encoding)
            .map_err(|e| Error::Invalid(format!("could not issue a challenge: {e}")))
    }

    /// What a nonce says, if it's one of ours and hasn't expired.
    fn verify_nonce(&self, nonce: &str) -> Option<NonceClaims> {
        let mut validation = Validation::new(Algorithm::HS256);
        validation.leeway = 0;
        jsonwebtoken::decode::<NonceClaims>(nonce, &self.nonce_decoding, &validation).ok().map(|d| d.claims)
    }

    /// A token letting `fingerprint` watch `feed`, for its video URLs.
    pub fn issue_access(&self, fingerprint: &str, feed: &str) -> Result<String> {
        let claims = AccessClaims { sub: fingerprint.into(), feed: feed.into(), exp: unix_now() + ACCESS_TOKEN_LIFETIME_SECS };
        jsonwebtoken::encode(&Header::new(Algorithm::HS256), &claims, &self.access_encoding)
            .map_err(|e| Error::Invalid(format!("could not issue token: {e}")))
    }

    /// Who an access token for `feed` was issued to, if it's valid.
    pub fn verify_access(&self, token: &str, feed: &str) -> Option<String> {
        let validation = Validation::new(Algorithm::HS256);
        let claims = jsonwebtoken::decode::<AccessClaims>(token, &self.access_decoding, &validation).ok()?.claims;
        (claims.feed == feed).then_some(claims.sub)
    }
}

/// Audiences this host answers to, one of which logins, comments and ratings must name: its public
/// URL, and if it's a program of its own, loopback on its port. A public URL can have a path if a
/// proxy adds it, so loopback doesn't need it. A host inside another program doesn't know what port
/// it's on, and shouldn't accept what was signed for some other server on this machine.
pub(crate) fn audiences(state: &Engine) -> Vec<String> {
    let public = audience_of(&state.config.public_url);
    if state.shutdown.is_none() {
        return vec![public];
    }
    let port = state.config.server.loopback_port();
    vec![public, format!("127.0.0.1:{port}"), format!("localhost:{port}"), format!("[::1]:{port}")]
}

pub async fn challenge(
    State(state): State<Engine>,
    JsonBody(req): JsonBody<ChallengeRequest>,
) -> std::result::Result<Json<ChallengeResponse>, HttpError> {
    let fingerprint = account::fingerprint(&account::public_key_from_pem(&req.public_key)?);
    Ok(Json(ChallengeResponse { nonce: state.auth.issue_nonce(&fingerprint)? }))
}

pub async fn token(
    State(state): State<Engine>,
    JsonBody(req): JsonBody<TokenRequest>,
) -> std::result::Result<Json<TokenResponse>, HttpError> {
    let key = account::public_key_from_pem(&req.public_key)?;
    let fingerprint = account::fingerprint(&key);
    let denied = |why: &str| Err(Error::Unauthorized(why.to_string()).into());

    let issued = state.auth.verify_nonce(&req.nonce).filter(|claims| claims.sub == fingerprint);
    let Some(NonceClaims { jti, exp, .. }) = issued else { return denied("unknown or expired challenge") };
    // Single use: spent whether or not the rest succeeds.
    if !with_host(&state, move |host| nonce::spend(host, &jti, exp)).await? {
        return denied("unknown or expired challenge");
    }
    if !audiences(&state).contains(&req.audience.to_ascii_lowercase()) {
        return denied("this login was meant for a different host");
    }
    if !account::verify(&key, signed_message(&req.audience, &req.nonce).as_bytes(), &req.signature) {
        return denied("bad signature");
    }

    let (token, expires_at) = state.auth.issue(&fingerprint)?;
    Ok(Json(TokenResponse {
        token,
        expires_at,
        is_admin: state.config.is_admin(&fingerprint),
        fingerprint,
    }))
}

/// A request with a valid bearer token. Admin status is read from the current config, so
/// changes to `admins` apply without logging in again.
#[derive(Debug, Clone)]
pub struct Authed {
    pub fingerprint: String,
    pub is_admin: bool,
}

impl Authed {
    pub fn require_admin(&self) -> Result<()> {
        if self.is_admin {
            Ok(())
        } else {
            Err(Error::Forbidden("only this host's admins can do that".into()))
        }
    }

    /// The owner of something, or an admin.
    pub fn require_owner(&self, owner_fingerprint: &str) -> Result<()> {
        if self.is_admin || self.fingerprint == owner_fingerprint {
            Ok(())
        } else {
            Err(Error::Forbidden("you don't own this".into()))
        }
    }
}

/// Whoever is asking, if they say: a login (bearer token) or a feed access token
/// (`?access=`, for players that can't send headers). Never fails: anonymous viewers are
/// fine on public feeds. Use [`Viewer::fingerprint`] once the feed is known.
#[derive(Debug, Clone, Default)]
pub struct Viewer {
    login: Option<String>,
    access_token: Option<String>,
}

impl Viewer {
    /// The viewer's fingerprint for `feed`: from their login, or an access token issued for
    /// that feed.
    pub fn fingerprint(&self, auth: &AuthState, feed: &str) -> Option<String> {
        self.login.clone().or_else(|| self.access_token.as_deref().and_then(|t| auth.verify_access(t, feed)))
    }
}

fn bearer_claims(parts: &Parts, state: &Engine) -> Option<Claims> {
    let header = parts.headers.get(AUTHORIZATION)?.to_str().ok()?;
    state.auth.verify(header.strip_prefix("Bearer ")?.trim())
}

impl FromRequestParts<Engine> for Viewer {
    type Rejection = HttpError;

    async fn from_request_parts(parts: &mut Parts, state: &Engine) -> std::result::Result<Self, HttpError> {
        let login = bearer_claims(parts, state).map(|claims| claims.sub);
        let access_token = Query::<HashMap<String, String>>::try_from_uri(&parts.uri).ok().and_then(|query| query.0.get("access").cloned());
        Ok(Viewer { login, access_token })
    }
}

impl FromRequestParts<Engine> for Authed {
    type Rejection = HttpError;

    async fn from_request_parts(parts: &mut Parts, state: &Engine) -> std::result::Result<Self, HttpError> {
        match bearer_claims(parts, state) {
            Some(claims) => Ok(Authed { is_admin: state.config.is_admin(&claims.sub), fingerprint: claims.sub }),
            None => Err(Error::Unauthorized("log in first".into()).into()),
        }
    }
}
