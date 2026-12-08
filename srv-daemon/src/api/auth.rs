//! Challenge-response login and bearer tokens. The protocol is documented in
//! `srv_core::api::auth`.
use actix_web::{FromRequest, HttpRequest, dev::Payload, http::header::AUTHORIZATION, web};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation};
use rand::RngCore as _;
use srv_core::{
    Error, Result, account,
    api::{
        auth::{
            ChallengeRequest, ChallengeResponse, Claims, NONCE_LIFETIME_SECS, TOKEN_LIFETIME_SECS,
            TokenRequest, TokenResponse, signed_message,
        },
        authority_of,
    },
    dirs,
    host::HostConfig,
    unix_now,
};
use std::{collections::HashMap, fs, future::{Ready, ready}, sync::Mutex};

use crate::{AppState, error::HttpError};

const SECRET_FILE: &str = "jwt_secret";
/// Outstanding challenges are capped, so nobody can fill memory by requesting them.
const MAX_PENDING: usize = 10_000;

/// Token signing keys plus the challenges waiting to be answered.
pub struct AuthState {
    encoding: EncodingKey,
    decoding: DecodingKey,
    /// nonce → (fingerprint it was issued to, expiry)
    pending: Mutex<HashMap<String, (String, u64)>>,
}

impl AuthState {
    /// Uses the secret in the data dir, creating it on first start. Deleting it logs
    /// everyone out.
    pub fn load_or_create(config: &HostConfig) -> Result<Self> {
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
        Self {
            encoding: EncodingKey::from_secret(secret),
            decoding: DecodingKey::from_secret(secret),
            pending: Mutex::new(HashMap::new()),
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
}

/// Audiences this host answers to: its public authority, and loopback on its own port.
fn audiences(config: &HostConfig) -> [String; 4] {
    let port = config.server.port;
    [
        authority_of(&config.public_url),
        format!("127.0.0.1:{port}"),
        format!("localhost:{port}"),
        format!("[::1]:{port}"),
    ]
}

pub async fn challenge(
    state: web::Data<AppState>,
    req: web::Json<ChallengeRequest>,
) -> std::result::Result<web::Json<ChallengeResponse>, HttpError> {
    let fingerprint = account::fingerprint(&account::public_key_from_pem(&req.public_key)?);
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let nonce = URL_SAFE_NO_PAD.encode(bytes);

    let now = unix_now();
    let mut pending = state.auth.pending.lock().expect("not poisoned");
    pending.retain(|_, (_, expires)| *expires > now);
    if pending.len() >= MAX_PENDING {
        return Err(HttpError::unavailable("Too many logins in progress, try again shortly"));
    }
    pending.insert(nonce.clone(), (fingerprint, now + NONCE_LIFETIME_SECS));
    Ok(web::Json(ChallengeResponse { nonce }))
}

pub async fn token(
    state: web::Data<AppState>,
    req: web::Json<TokenRequest>,
) -> std::result::Result<web::Json<TokenResponse>, HttpError> {
    let key = account::public_key_from_pem(&req.public_key)?;
    let fingerprint = account::fingerprint(&key);
    let denied = |why: &str| Err(Error::Unauthorized(why.to_string()).into());

    // Single use: removed whether or not the rest succeeds.
    let issued = state.auth.pending.lock().expect("not poisoned").remove(&req.nonce);
    match issued {
        Some((issued_to, expires)) if issued_to == fingerprint && expires > unix_now() => {}
        _ => return denied("unknown or expired challenge"),
    }
    if !audiences(&state.config).contains(&req.audience.to_ascii_lowercase()) {
        return denied("this login was meant for a different host");
    }
    if !account::verify(&key, signed_message(&req.audience, &req.nonce).as_bytes(), &req.signature) {
        return denied("bad signature");
    }

    let (token, expires_at) = state.auth.issue(&fingerprint)?;
    Ok(web::Json(TokenResponse {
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

impl FromRequest for Authed {
    type Error = HttpError;
    type Future = Ready<std::result::Result<Self, HttpError>>;

    fn from_request(req: &HttpRequest, _: &mut Payload) -> Self::Future {
        let state = req.app_data::<web::Data<AppState>>().expect("AppState is registered");
        let claims = req
            .headers()
            .get(AUTHORIZATION)
            .and_then(|h| h.to_str().ok())
            .and_then(|h| h.strip_prefix("Bearer "))
            .and_then(|token| state.auth.verify(token.trim()));
        ready(match claims {
            Some(claims) => Ok(Authed {
                is_admin: state.config.is_admin(&claims.sub),
                fingerprint: claims.sub,
            }),
            None => Err(Error::Unauthorized("log in first".into()).into()),
        })
    }
}
