//! Host configuration, shared by `srv-host`, `srv-daemon`, and the GUI's settings page.
//!
//! Sources, lowest to highest precedence:
//! 1. built-in defaults
//! 2. `host.json` in the host config dir
//! 3. `SRV_*` environment variables, with `__` for nesting (`SRV_SERVER__PORT=9000`)
//! 4. a JSON string passed to [`HostConfig::load`]
//!
//! Editors should use [`HostConfig::load_saved`] + [`HostConfig::save`], which only touch
//! layers 1–2, so env overrides never get written into the file.
use figment::{
    Figment,
    providers::{Env, Format as _, Json, Serialized},
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::{
    Result,
    dirs::{self, Role},
};

const CONFIG_FILE: &str = "host.json";
const ENV_PREFIX: &str = "SRV_";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HostConfig {
    /// Overrides the platform data dir.
    pub data_dir: Option<PathBuf>,
    /// Base URL viewers reach this host at. Every URL in served feeds is built from it.
    pub public_url: String,
    pub server: ServerConfig,
    /// Fingerprints of accounts that administer this host: they can see its status, shut it
    /// down, and create feeds. Feed owners manage their own feeds without being admins.
    pub admins: Vec<String>,
    /// Path to the `srv-daemon` binary, if it isn't next to the running program or on `PATH`.
    pub daemon_bin: Option<PathBuf>,
    /// Largest video file accepted, in bytes.
    pub max_upload_bytes: u64,
    /// Where to keep the database, as a `postgres://` URL, for a host using Postgres or something
    /// that speaks like it. Without one, it's a SQLite file in the data dir.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database_url: Option<String>,
    /// Where to keep videos and pictures, for a host using S3 or something that speaks like it.
    /// Without this, they're kept in the data dir.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub s3: Option<S3Config>,
    /// What logins are signed with, for hosts with no data dir of their own to keep it in, or
    /// several processes that need to share one. Without one, it's made once and kept in the data dir.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<String>,
    pub transcode: TranscodeConfig,
}

/// Converting uploads and scaling video with ffmpeg. See [`super::transcode`].
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TranscodeConfig {
    /// When off, or if ffmpeg can't be found, uploads are published as they are.
    pub enabled: bool,
    /// Path to `ffmpeg`, if it isn't on `PATH`.
    pub ffmpeg_bin: Option<PathBuf>,
    /// Path to `ffprobe`, if it isn't on `PATH`.
    pub ffprobe_bin: Option<PathBuf>,
    /// How many scaled video segments may be encoded at once.
    pub max_concurrent_segments: usize,
    /// How much disk scaled video segments may use, in bytes.
    pub cache_max_bytes: u64,
    /// Conversions happen somewhere else, so new videos wait for that even without ffmpeg here.
    #[serde(default)]
    pub elsewhere: bool,
    /// How long converting one video can take before it's given up on, in seconds.
    #[serde(default = "default_conversion_secs")]
    pub max_conversion_secs: u64,
    /// How long encoding one segment can take before it's given up on, in seconds.
    #[serde(default = "default_segment_secs")]
    pub max_segment_secs: u64,
    /// How much memory one run of ffmpeg can use, in MiB, on systems that can enforce it. ffmpeg
    /// reads files anyone with an upload could have made, so this limits what one of those can do.
    #[serde(default = "default_ffmpeg_memory_mib")]
    pub max_ffmpeg_memory_mib: u64,
}

/// Object storage for a host. Videos go straight to and from it, rather than through the host.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct S3Config {
    pub bucket: String,
    pub region: String,
    /// For services other than AWS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    /// Without these, they come from `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` and
    /// `AWS_SESSION_TOKEN`, or else the role of the AWS container this is running in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_key: Option<String>,
    /// Goes with `access_key` and `secret_key`, if those are temporary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_token: Option<String>,
    /// Send viewers through a CDN, rather than to object storage directly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cdn: Option<CdnConfig>,
    /// Whether the bucket goes in the URL's path rather than its host name. By default, it does
    /// with an endpoint, as other services mostly want it that way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_style: Option<bool>,
}

/// A CloudFront distribution in front of object storage, needing links signed with a key it trusts.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CdnConfig {
    /// Such as `https://d111111abcdef8.cloudfront.net`.
    pub url: String,
    /// CloudFront's name for the public key that goes with `private_key`.
    pub key_id: String,
    /// PEM.
    pub private_key: String,
}

/// Where `srv-daemon` listens.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ServerConfig {
    pub bind: String,
    pub port: u16,
    /// Speak HTTPS on `port`. Without this, it's plain HTTP, for behind something that does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls: Option<TlsConfig>,
    /// With `tls`, a port for tools on this machine, on plain HTTP and only reachable from here.
    #[serde(default = "default_local_port")]
    pub local_port: u16,
}

fn default_local_port() -> u16 {
    8081
}

/// Where a host gets its HTTPS certificate: files you keep up to date, or Let's Encrypt, which needs
/// the server reachable on port 443 at `acme_domains`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TlsConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cert_file: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_file: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub acme_domains: Vec<String>,
    /// Where Let's Encrypt can say if something's wrong with your certificates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acme_email: Option<String>,
    /// For a certificate authority other than Let's Encrypt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acme_directory: Option<String>,
    /// The certificate authority that `acme_directory` itself uses, if it isn't a public one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acme_directory_ca_file: Option<PathBuf>,
}

impl ServerConfig {
    /// The port tools on this machine use, which isn't `port` if that's speaking HTTPS.
    pub fn loopback_port(&self) -> u16 {
        if self.tls.is_some() { self.local_port } else { self.port }
    }
}

impl Default for HostConfig {
    fn default() -> Self {
        let server = ServerConfig::default();
        Self {
            data_dir: None,
            public_url: format!("http://{}:{}", server.bind, server.port),
            server,
            admins: Vec::new(),
            daemon_bin: None,
            max_upload_bytes: 10 * 1024 * 1024 * 1024,
            database_url: None,
            s3: None,
            secret: None,
            transcode: TranscodeConfig::default(),
        }
    }
}

fn default_conversion_secs() -> u64 {
    24 * 60 * 60
}

fn default_segment_secs() -> u64 {
    5 * 60
}

fn default_ffmpeg_memory_mib() -> u64 {
    8 * 1024
}

impl Default for TranscodeConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            ffmpeg_bin: None,
            ffprobe_bin: None,
            max_concurrent_segments: 2,
            cache_max_bytes: 20 * 1024 * 1024 * 1024,
            elsewhere: false,
            max_conversion_secs: default_conversion_secs(),
            max_segment_secs: default_segment_secs(),
            max_ffmpeg_memory_mib: default_ffmpeg_memory_mib(),
        }
    }
}

impl TranscodeConfig {
    pub fn ffmpeg(&self) -> PathBuf {
        self.ffmpeg_bin.clone().unwrap_or_else(|| "ffmpeg".into())
    }

    pub fn ffprobe(&self) -> PathBuf {
        self.ffprobe_bin.clone().unwrap_or_else(|| "ffprobe".into())
    }
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self { bind: "127.0.0.1".into(), port: 8080, tls: None, local_port: default_local_port() }
    }
}

impl HostConfig {
    /// A config for a host running inside some other program: nothing is read from this machine's
    /// settings or the environment, and everything's stored in `data_dir`. The other fields are
    /// public, to change anything else.
    pub fn new(public_url: impl Into<String>, data_dir: impl Into<PathBuf>) -> Self {
        Self { public_url: public_url.into(), data_dir: Some(data_dir.into()), ..Self::default() }
    }

    /// Loads the config from every source. `overrides` is a JSON string, e.g. from a CLI flag.
    pub fn load(overrides: Option<&str>) -> Result<Self> {
        Self::layered(Self::file_layer(config_file()?), true, overrides)
    }

    /// Defaults + `host.json` only: what [`save`](Self::save) writes back.
    pub fn load_saved() -> Result<Self> {
        Self::layered(Self::file_layer(config_file()?), false, None)
    }

    pub fn save(&self) -> Result<()> {
        dirs::write_atomic(&config_file()?, &serde_json::to_vec_pretty(self)?, false)
    }

    /// `SRV_*` variables currently set. They override saved values, so editors should warn.
    pub fn env_overrides() -> Vec<String> {
        std::env::vars().map(|(k, _)| k).filter(|k| k.starts_with(ENV_PREFIX)).collect()
    }

    pub fn is_admin(&self, fingerprint: &str) -> bool {
        self.admins.iter().any(|a| a == fingerprint)
    }

    /// The data dir, created if missing.
    pub fn data_dir(&self) -> Result<PathBuf> {
        match &self.data_dir {
            Some(dir) => dirs::ensure_dir(dir.clone()),
            None => dirs::data_dir(Role::Host),
        }
    }

    fn file_layer(path: PathBuf) -> Figment {
        Figment::new().merge(Json::file(path))
    }

    fn layered(file: Figment, env: bool, overrides: Option<&str>) -> Result<Self> {
        let mut figment = Figment::from(Serialized::defaults(Self::default())).merge(file);
        if env {
            figment = figment.merge(Env::prefixed(ENV_PREFIX).split("__"));
        }
        if let Some(json) = overrides {
            figment = figment.merge(Json::string(json));
        }
        Ok(figment.extract()?)
    }
}

fn config_file() -> Result<PathBuf> {
    Ok(dirs::config_dir(Role::Host)?.join(CONFIG_FILE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_consistent() {
        let config = HostConfig::default();
        assert_eq!(config.public_url, "http://127.0.0.1:8080");
    }

    #[test]
    #[allow(clippy::result_large_err)] // figment's Jail API
    fn layers_override_in_order() {
        figment::Jail::expect_with(|jail| {
            jail.create_file("host.json", r#"{ "public_url": "https://file", "server": { "port": 1 } }"#)?;
            jail.set_env("SRV_SERVER__PORT", "2");
            let file = || HostConfig::file_layer("host.json".into());

            let config = HostConfig::layered(file(), true, None).unwrap();
            assert_eq!(config.public_url, "https://file"); // file beats default
            assert_eq!(config.server.port, 2); // env beats file
            assert_eq!(config.server.bind, "127.0.0.1"); // nested defaults survive

            let config = HostConfig::layered(file(), true, Some(r#"{ "server": { "port": 3 } }"#)).unwrap();
            assert_eq!(config.server.port, 3); // explicit string beats env

            let saved = HostConfig::layered(file(), false, None).unwrap();
            assert_eq!(saved.server.port, 1); // the editable view ignores env
            Ok(())
        });
    }
}
