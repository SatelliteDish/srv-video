//! A real host to test, on its own port with its own temporary data: `srv-daemon`, or any program
//! that's set up from the same environment variables, which can have it under a path.
use anyhow::{Context as _, Result, bail, ensure};
use reqwest::{Client, Url};
use srv_core::account::Account;
use std::{
    net::TcpListener,
    path::Path,
    process::Stdio,
    time::{Duration, Instant},
};
use tokio::process::{Child, Command};

use crate::harness::{Ctx, Host};
use std::sync::Arc;

const START_TIMEOUT: Duration = Duration::from_secs(30);

pub struct Daemon {
    pub base: Url,
    process: Child,
    dir: tempfile::TempDir,
}

impl Daemon {
    /// Starts the daemon at `path`, or without one, the one built next to this program.
    pub async fn start(path: Option<&Path>, under: &str, https: bool, admin: &Account, transcoding: bool, http: &Client) -> Result<Self> {
        let path = match path {
            Some(path) => path.to_path_buf(),
            None => {
                let name = format!("srv-daemon{}", std::env::consts::EXE_SUFFIX);
                std::env::current_exe()?.parent().context("this program has no folder")?.join(name)
            }
        };
        let dir = tempfile::tempdir()?;
        let port = TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port();
        let scheme = if https { "https" } else { "http" };
        let base = Url::parse(&format!("{scheme}://127.0.0.1:{port}{under}"))?;
        let local_port = TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port();
        let log = std::fs::File::create(dir.path().join("daemon.log"))?;

        // HOME and friends too, so nothing here reads or writes this machine's real srv setup.
        let process = Command::new(&path)
            .env("HOME", dir.path())
            .env("XDG_CONFIG_HOME", dir.path().join("config"))
            .env("XDG_DATA_HOME", dir.path().join("data"))
            .env("SRV_DATA_DIR", dir.path().join("host"))
            .env("SRV_PUBLIC_URL", base.as_str().trim_end_matches('/'))
            .env("SRV_SERVER__BIND", "127.0.0.1")
            .env("SRV_SERVER__PORT", port.to_string())
            .env("SRV_SERVER__LOCAL_PORT", local_port.to_string())
            .env("SRV_ADMINS", format!("[\"{}\"]", admin.fingerprint()))
            .env("SRV_TRANSCODE__ENABLED", transcoding.to_string())
            .stdout(log.try_clone()?)
            .stderr(log)
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .with_context(|| format!("couldn't start {} (build it first: cargo build -p srv-daemon)", path.display()))?;
        let mut daemon = Self { base, process, dir };
        daemon.wait_until_up(http).await?;
        Ok(daemon)
    }

    async fn wait_until_up(&mut self, http: &Client) -> Result<()> {
        let health = format!("{}/api/v1/health", self.base.as_str().trim_end_matches('/'));
        let start = Instant::now();
        while start.elapsed() < START_TIMEOUT {
            if let Some(status) = self.process.try_wait()? {
                bail!("the daemon stopped with {status} before starting:\n{}", self.log());
            }
            if let Ok(response) = http.get(&health).send().await
                && response.status() == reqwest::StatusCode::UNAUTHORIZED
            {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        bail!("the daemon didn't start within {START_TIMEOUT:?}:\n{}", self.log())
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("daemon.log")).unwrap_or_default()
    }

    /// Cargo doesn't rebuild the daemon just because this did.
    pub async fn check_build(&self, host: &Arc<Host>) -> Result<()> {
        let ctx = Ctx::new(host.clone());
        let health = ctx.get("/api/v1/health").token(&ctx.admin_token().await?).send().await?.ok()?.json()?;
        ensure!(
            health["build"] == srv_core::BUILD_ID,
            "the daemon is from a different build than this suite. Run: cargo build -p srv-daemon -p srv-conformance",
        );
        Ok(())
    }

    /// Asks the daemon to stop, if it says it can. Only done to one this started, for obvious reasons.
    pub async fn check_shuts_down(&mut self, host: &Arc<Host>) -> Result<()> {
        let ctx = Ctx::new(host.clone());
        let token = ctx.admin_token().await?;
        let health = ctx.get("/api/v1/health").token(&token).send().await?.ok()?.json()?;
        if health["features"]["server_control"] != true {
            ctx.post("/api/v1/server/shutdown").token(&token).send().await?.expect(reqwest::StatusCode::NOT_FOUND)?;
            println!("ok    a host inside another program can't be stopped over the API");
            return Ok(());
        }
        ctx.post("/api/v1/server/shutdown").token(&token).send().await?;
        let start = Instant::now();
        while start.elapsed() < START_TIMEOUT {
            if let Some(status) = self.process.try_wait()? {
                ensure!(status.success(), "the daemon stopped with {status}:\n{}", self.log());
                println!("ok    the daemon shuts down when asked");
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        bail!("the daemon was asked to stop, and didn't")
    }
}
