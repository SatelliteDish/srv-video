//! Reading and changing `host.json`. Works on the saved file only, so settings that come from
//! environment variables are never written into it.
use anyhow::{Context as _, Result, bail};
use clap::Subcommand;
use srv_core::host::{HostConfig, config::TlsConfig};
use std::path::PathBuf;

#[derive(Debug, Subcommand)]
pub enum ConfigCommand {
    /// Show the saved settings
    Show,
    /// Change a setting: public_url, server.bind, server.port, server.local_port,
    /// server.tls.domains (comma separated), server.tls.email, server.tls.cert_file,
    /// server.tls.key_file, data_dir, daemon_bin, max_upload_bytes, transcode.enabled, transcode.ffmpeg_bin, transcode.ffprobe_bin,
    /// transcode.max_concurrent_segments or transcode.cache_max_bytes. For a path, empty text
    /// goes back to the default
    Set { key: String, value: String },
}

fn number<T: std::str::FromStr>(key: &str, value: &str) -> Result<T> {
    value.trim().parse().ok().with_context(|| format!("{key} must be a whole number"))
}

fn path(value: &str) -> Option<PathBuf> {
    Some(value.trim()).filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn set(config: &mut HostConfig, key: &str, value: &str) -> Result<()> {
    match key {
        "public_url" => {
            if !value.starts_with("http://") && !value.starts_with("https://") {
                bail!("public_url must start with http:// or https://");
            }
            config.public_url = value.trim_end_matches('/').to_string();
        }
        "server.bind" => {
            if value.trim().is_empty() {
                bail!("server.bind can't be empty");
            }
            config.server.bind = value.trim().to_string();
        }
        "server.port" => {
            config.server.port = value.trim().parse().ok().filter(|port| *port > 0).context("server.port must be a number from 1 to 65535")?;
        }
        "server.local_port" => {
            config.server.local_port = value.trim().parse().ok().filter(|port| *port > 0).context("server.local_port must be a number from 1 to 65535")?;
        }
        "server.tls.domains" | "server.tls.email" | "server.tls.cert_file" | "server.tls.key_file" => {
            let mut tls = config.server.tls.take().unwrap_or_default();
            match key {
                "server.tls.domains" => tls.acme_domains = value.split(',').map(str::trim).filter(|d| !d.is_empty()).map(String::from).collect(),
                "server.tls.email" => tls.acme_email = Some(value.trim()).filter(|v| !v.is_empty()).map(String::from),
                "server.tls.cert_file" => tls.cert_file = path(value),
                _ => tls.key_file = path(value),
            }
            // With nothing left in it, HTTPS is off again.
            config.server.tls = Some(tls).filter(|tls| *tls != TlsConfig::default());
        }
        "data_dir" => config.data_dir = path(value),
        "daemon_bin" => config.daemon_bin = path(value),
        "max_upload_bytes" => config.max_upload_bytes = number(key, value)?,
        "transcode.enabled" => {
            config.transcode.enabled = value.trim().parse().ok().context("transcode.enabled must be true or false")?;
        }
        "transcode.ffmpeg_bin" => config.transcode.ffmpeg_bin = path(value),
        "transcode.ffprobe_bin" => config.transcode.ffprobe_bin = path(value),
        "transcode.max_concurrent_segments" => {
            let segments: usize = number(key, value)?;
            if segments == 0 {
                bail!("{key} must be at least 1");
            }
            config.transcode.max_concurrent_segments = segments;
        }
        "transcode.cache_max_bytes" => config.transcode.cache_max_bytes = number(key, value)?,
        "admins" => bail!("admins are managed with `srv-host admin`"),
        other => bail!("there's no setting called \"{other}\": see `srv-host config set --help`"),
    }
    Ok(())
}

fn warn_about_overrides() {
    let overrides = HostConfig::env_overrides();
    if !overrides.is_empty() {
        eprintln!("note: these env vars override host.json: {}", overrides.join(", "));
    }
}

pub fn run(cmd: ConfigCommand) -> Result<()> {
    let mut config = HostConfig::load_saved()?;
    match cmd {
        ConfigCommand::Show => println!("{}", serde_json::to_string_pretty(&config)?),
        ConfigCommand::Set { key, value } => {
            set(&mut config, &key, &value)?;
            config.save()?;
            println!("Saved. If the server is running, restart it to apply this: srv-host server restart");
        }
    }
    warn_about_overrides();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(key: &str, value: &str) -> Result<HostConfig> {
        let mut config = HostConfig::default();
        set(&mut config, key, value)?;
        Ok(config)
    }

    #[test]
    fn sets_each_kind_of_value() {
        assert_eq!(apply("public_url", "https://v.example/").unwrap().public_url, "https://v.example");
        assert_eq!(apply("server.bind", "0.0.0.0").unwrap().server.bind, "0.0.0.0");
        assert_eq!(apply("server.port", "9000").unwrap().server.port, 9000);
        assert_eq!(apply("max_upload_bytes", "1024").unwrap().max_upload_bytes, 1024);
        assert!(!apply("transcode.enabled", "false").unwrap().transcode.enabled);
        assert_eq!(apply("transcode.max_concurrent_segments", "4").unwrap().transcode.max_concurrent_segments, 4);
        assert_eq!(apply("transcode.cache_max_bytes", "5").unwrap().transcode.cache_max_bytes, 5);
        assert_eq!(apply("data_dir", "/srv/data").unwrap().data_dir, Some(PathBuf::from("/srv/data")));
        assert_eq!(apply("transcode.ffmpeg_bin", "/opt/ffmpeg").unwrap().transcode.ffmpeg_bin, Some(PathBuf::from("/opt/ffmpeg")));
        assert_eq!(apply("daemon_bin", "").unwrap().daemon_bin, None);
    }

    #[test]
    fn https_goes_on_and_off_with_its_settings() {
        let mut config = HostConfig::default();
        set(&mut config, "server.tls.domains", "a.example, b.example").unwrap();
        set(&mut config, "server.tls.email", "me@a.example").unwrap();
        let tls = config.server.tls.clone().unwrap();
        assert_eq!(tls.acme_domains, ["a.example", "b.example"]);
        assert_eq!(tls.acme_email.as_deref(), Some("me@a.example"));
        set(&mut config, "server.tls.domains", "").unwrap();
        set(&mut config, "server.tls.email", "").unwrap();
        assert_eq!(config.server.tls, None);
    }

    #[test]
    fn refuses_bad_values_and_unknown_keys() {
        for (key, value) in [
            ("public_url", "videos.example"),
            ("server.bind", " "),
            ("server.port", "0"),
            ("server.port", "70000"),
            ("server.port", "abc"),
            ("server.local_port", "0"),
            ("max_upload_bytes", "lots"),
            ("transcode.enabled", "maybe"),
            ("transcode.max_concurrent_segments", "0"),
            ("admins", "x"),
            ("nonsense", "x"),
        ] {
            assert!(apply(key, value).is_err(), "{key}={value}");
        }
    }
}
