//! Host configuration, shared by `srv-host` and `srv-daemon`.
//!
//! Sources, lowest to highest precedence:
//! 1. built-in defaults
//! 2. `host.json` in the host config dir
//! 3. `SRV_*` environment variables, with `__` for nesting (`SRV_SERVER__PORT=9000`)
//! 4. a JSON string passed to [`HostConfig::load`]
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
    /// File name of the hosted feed, inside the data dir.
    pub feed_file: String,
    /// Base URL viewers reach this host at. Video URLs in the feed are built from it.
    pub public_url: String,
    pub server: ServerConfig,
}

/// Where `srv-daemon` listens.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ServerConfig {
    pub bind: String,
    pub port: u16,
}

impl Default for HostConfig {
    fn default() -> Self {
        let server = ServerConfig::default();
        Self {
            data_dir: None,
            feed_file: "feed.xml".into(),
            public_url: format!("http://{}:{}", server.bind, server.port),
            server,
        }
    }
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self { bind: "127.0.0.1".into(), port: 8080 }
    }
}

impl HostConfig {
    /// Loads the config from every source. `overrides` is a JSON string, e.g. from a CLI flag.
    pub fn load(overrides: Option<&str>) -> Result<Self> {
        let file = dirs::config_dir(Role::Host)?.join(CONFIG_FILE);
        Self::figment(Figment::new().merge(Json::file(file)), overrides)
    }

    fn figment(base: Figment, overrides: Option<&str>) -> Result<Self> {
        let mut figment = Figment::from(Serialized::defaults(Self::default()))
            .merge(base)
            .merge(Env::prefixed(ENV_PREFIX).split("__"));
        if let Some(json) = overrides {
            figment = figment.merge(Json::string(json));
        }
        Ok(figment.extract()?)
    }

    /// The data dir, created if missing.
    pub fn data_dir(&self) -> Result<PathBuf> {
        match &self.data_dir {
            Some(dir) => dirs::ensure_dir(dir.clone()),
            None => dirs::data_dir(Role::Host),
        }
    }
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
    fn layers_override_in_order() {
        figment::Jail::expect_with(|jail| {
            jail.create_file("host.json", r#"{ "feed_file": "file.xml", "server": { "port": 1 } }"#)?;
            jail.set_env("SRV_SERVER__PORT", "2");

            let base = Figment::new().merge(Json::file("host.json"));
            let config = HostConfig::figment(base.clone(), None).unwrap();
            assert_eq!(config.feed_file, "file.xml"); // file beats default
            assert_eq!(config.server.port, 2); // env beats file
            assert_eq!(config.server.bind, "127.0.0.1"); // nested defaults survive

            let config = HostConfig::figment(base, Some(r#"{ "server": { "port": 3 } }"#)).unwrap();
            assert_eq!(config.server.port, 3); // explicit string beats env
            Ok(())
        });
    }
}
