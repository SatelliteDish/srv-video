//! Running `srv-daemon` as a background process on this machine.
//!
//! The daemon writes a [`ControlFile`] once it's listening and removes it on a clean exit.
//! Clients use it to find a local daemon, including one started from a terminal. Stopping
//! goes through the authenticated API (`ApiClient::shutdown`), the same as for a remote host.
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

use super::HostConfig;
use crate::{Result, dirs};

const CONTROL_FILE: &str = "daemon.json";
const LOG_FILE: &str = "daemon.log";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ControlFile {
    pub pid: u32,
    pub version: String,
    /// The server's [`BUILD_ID`](crate::BUILD_ID).
    #[serde(default)]
    pub build: String,
    pub started_at: u64,
    pub bind: String,
    pub port: u16,
}

impl ControlFile {
    fn path(config: &HostConfig) -> Result<PathBuf> {
        Ok(config.data_dir()?.join(CONTROL_FILE))
    }

    pub fn read(config: &HostConfig) -> Result<Option<Self>> {
        let path = Self::path(config)?;
        if !path.try_exists()? {
            return Ok(None);
        }
        // A file we can't parse is as good as stale.
        Ok(serde_json::from_slice(&fs::read(path)?).ok())
    }

    pub fn write(&self, config: &HostConfig) -> Result<()> {
        dirs::write_atomic(&Self::path(config)?, &serde_json::to_vec_pretty(self)?, false)
    }

    /// Removes the file, if this process wrote it. A stopping server can outlive the viewers it's
    /// finishing with, by which time another may have started and written its own.
    pub fn remove_own(config: &HostConfig) -> Result<()> {
        match Self::read(config) {
            Ok(Some(control)) if control.pid != std::process::id() => Ok(()),
            _ => Self::remove(config),
        }
    }

    pub fn remove(config: &HostConfig) -> Result<()> {
        match fs::remove_file(Self::path(config)?) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}

pub fn log_path(config: &HostConfig) -> Result<PathBuf> {
    Ok(config.data_dir()?.join(LOG_FILE))
}

/// The last `lines` lines of the daemon's log.
pub fn log_tail(config: &HostConfig, lines: usize) -> Result<Vec<String>> {
    let path = log_path(config)?;
    if !path.try_exists()? {
        return Ok(Vec::new());
    }
    let text = String::from_utf8_lossy(&fs::read(path)?).into_owned();
    let all: Vec<&str> = text.lines().collect();
    Ok(all[all.len().saturating_sub(lines)..].iter().map(|l| l.to_string()).collect())
}

/// The URL a client on this machine reaches a local daemon at.
pub fn local_url(config: &HostConfig) -> String {
    // With HTTPS, there's a port of its own for this, which only ever listens here.
    if config.server.tls.is_some() {
        return format!("http://127.0.0.1:{}", config.server.local_port);
    }
    let host = match config.server.bind.as_str() {
        "" | "0.0.0.0" => "127.0.0.1",
        "::" | "[::]" => "[::1]",
        other => other,
    };
    format!("http://{host}:{}", config.server.port)
}

/// Adds `fingerprint` to the saved config's admins, returning whether it was missing. Local
/// access to the host's files is trust enough, so clients call this before a local start.
/// The daemon reads its config at startup, so a running one needs a restart to notice.
pub fn ensure_admin(fingerprint: &str) -> Result<bool> {
    let mut saved = HostConfig::load_saved()?;
    if saved.is_admin(fingerprint) {
        return Ok(false);
    }
    saved.admins.push(fingerprint.to_string());
    saved.save()?;
    Ok(true)
}

#[cfg(feature = "client")]
pub use client::{LocalStatus, find_binary, local_status, start, wait_stopped};

#[cfg(feature = "client")]
mod client {
    use std::{
        env, fs,
        path::PathBuf,
        process::{Command, Stdio},
        time::Duration,
    };

    use super::{ControlFile, HostConfig, local_url, log_path, log_tail};
    use crate::{Error, Result, api::server};

    const BINARY: &str = "srv-daemon";
    const START_TIMEOUT: Duration = Duration::from_secs(5);
    const POLL_INTERVAL: Duration = Duration::from_millis(100);

    #[derive(Debug, Clone, PartialEq)]
    pub enum LocalStatus {
        Stopped,
        /// Without a control file if it has another data dir.
        Running(Option<ControlFile>),
        /// A control file is left over, but nothing answers: the daemon crashed or was killed.
        Stale(ControlFile),
    }

    impl LocalStatus {
        pub fn is_running(&self) -> bool {
            matches!(self, Self::Running(_))
        }
    }

    /// Needs no account, as there may not be one: Docker's health check comes through here.
    async fn is_answering(config: &HostConfig) -> bool {
        let Ok(client) = reqwest::Client::builder().timeout(Duration::from_secs(1)).build() else { return false };
        match client.get(format!("{}{}", local_url(config), server::HEALTH)).send().await {
            Ok(response) => server::is_answering(response).await,
            Err(_) => false,
        }
    }

    /// Whether a daemon is serving `config`'s port on this machine. A daemon without a control
    /// file (e.g. started with a different data dir) still counts as running, so nothing
    /// tries to start a second one on the same port.
    pub async fn local_status(config: &HostConfig) -> Result<LocalStatus> {
        let control = ControlFile::read(config)?;
        Ok(match (is_answering(config).await, control) {
            (true, control) => LocalStatus::Running(control),
            (false, Some(control)) => LocalStatus::Stale(control),
            (false, None) => LocalStatus::Stopped,
        })
    }

    /// `daemon_bin` from the config, else next to this program, else on `PATH`.
    pub fn find_binary(config: &HostConfig) -> Result<PathBuf> {
        let name = format!("{BINARY}{}", env::consts::EXE_SUFFIX);
        let candidates = config
            .daemon_bin
            .iter()
            .cloned()
            .chain(env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join(&name))))
            .chain(env::var_os("PATH").into_iter().flat_map(|p| env::split_paths(&p).collect::<Vec<_>>()).map(|dir| dir.join(&name)));
        for candidate in candidates {
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
        Err(Error::NotFound(format!(
            "couldn't find {name}, which is the server: install it next to this program, put it on PATH, or set daemon_bin in the host config. If you use cargo: cargo install srv-daemon"
        )))
    }

    /// Starts a detached daemon and waits until it answers, so it outlives this program.
    pub async fn start(config: &HostConfig) -> Result<()> {
        match local_status(config).await? {
            LocalStatus::Running(_) => {
                return Err(Error::Conflict(format!("a server is already running at {}", local_url(config))));
            }
            LocalStatus::Stale(_) => ControlFile::remove(config)?,
            LocalStatus::Stopped => {}
        }

        let binary = find_binary(config)?;
        let log = fs::OpenOptions::new().create(true).append(true).open(log_path(config)?)?;
        let mut command = Command::new(&binary);
        command.stdin(Stdio::null()).stdout(log.try_clone()?).stderr(log);
        detach(&mut command);
        let mut child = command.spawn()?;

        let deadline = tokio::time::Instant::now() + START_TIMEOUT;
        loop {
            if let Some(status) = child.try_wait()? {
                let tail = log_tail(config, 10)?.join("\n");
                return Err(Error::Invalid(format!("srv-daemon exited ({status}). Last log lines:\n{tail}")));
            }
            if local_status(config).await?.is_running() {
                // Reap it when it eventually exits, so it doesn't linger as a zombie.
                std::thread::spawn(move || child.wait());
                return Ok(());
            }
            if tokio::time::Instant::now() > deadline {
                return Err(Error::Invalid(format!(
                    "srv-daemon started but didn't answer within {}s; see {}",
                    START_TIMEOUT.as_secs(),
                    log_path(config)?.display()
                )));
            }
            tokio::time::sleep(POLL_INTERVAL).await;
        }
    }

    /// Waits for a daemon that was asked to shut down to finish: it stops answering a moment
    /// before it removes its control file. If it never removes it, it's cleaned up here.
    pub async fn wait_stopped(config: &HostConfig) -> Result<()> {
        let deadline = tokio::time::Instant::now() + START_TIMEOUT;
        loop {
            match local_status(config).await? {
                LocalStatus::Stopped => return Ok(()),
                LocalStatus::Stale(_) if tokio::time::Instant::now() > deadline => {
                    return ControlFile::remove(config);
                }
                LocalStatus::Running(_) if tokio::time::Instant::now() > deadline => {
                    return Err(Error::Invalid("the server acknowledged the shutdown but is still running".into()));
                }
                _ => tokio::time::sleep(POLL_INTERVAL).await,
            }
        }
    }

    /// Keeps the daemon alive when this program, or the terminal it ran in, exits.
    fn detach(command: &mut Command) {
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt as _;
            command.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            const DETACHED_PROCESS: u32 = 0x0000_0008;
            const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
            command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(dir: &std::path::Path) -> HostConfig {
        HostConfig { data_dir: Some(dir.to_path_buf()), ..Default::default() }
    }

    #[test]
    fn control_file_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let config = config(dir.path());
        assert_eq!(ControlFile::read(&config).unwrap(), None);
        let control = ControlFile { pid: 42, version: "0.1.0".into(), build: "b".into(), started_at: 1, bind: "127.0.0.1".into(), port: 8080 };
        control.write(&config).unwrap();
        assert_eq!(ControlFile::read(&config).unwrap(), Some(control));
        ControlFile::remove(&config).unwrap();
        ControlFile::remove(&config).unwrap(); // removing twice is fine
        assert_eq!(ControlFile::read(&config).unwrap(), None);
    }

    #[test]
    fn log_tail_takes_the_last_lines() {
        let dir = tempfile::tempdir().unwrap();
        let config = config(dir.path());
        assert!(log_tail(&config, 3).unwrap().is_empty());
        fs::write(log_path(&config).unwrap(), "a\nb\nc\nd\n").unwrap();
        assert_eq!(log_tail(&config, 2).unwrap(), ["c", "d"]);
    }

    #[test]
    fn local_url_maps_wildcard_binds_to_loopback() {
        let mut config = HostConfig::default();
        config.server.bind = "0.0.0.0".into();
        assert_eq!(local_url(&config), "http://127.0.0.1:8080");
        config.server.bind = "::".into();
        assert_eq!(local_url(&config), "http://[::1]:8080");
        config.server.tls = Some(Default::default());
        assert_eq!(local_url(&config), "http://127.0.0.1:8081");
    }
}
