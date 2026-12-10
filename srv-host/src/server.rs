use anyhow::{Result, bail};
use crate::service;
use clap::Subcommand;
use srv_core::{
    account::Account,
    api::ApiClient,
    host::{
        HostConfig,
        daemon::{self, LocalStatus},
    },
};



#[derive(Debug, Subcommand)]
pub enum ServerCommand {
    /// Start the server in the background. Makes your account an admin if it isn't
    Start,
    /// Stop the server
    Stop,
    /// Stop the server if it's running, then start it. Applies changed settings
    Restart,
    /// Show whether the server is running. Exits with 3 if it isn't
    Status {
        /// Show nothing, for scripts and health checks
        #[arg(short, long)]
        quiet: bool,
    },
    /// Have this system keep the server running, including after restarts (systemd, launchd)
    Install,
    /// Stop having this system run the server. Nothing on this host is deleted
    Uninstall,
    /// Show the end of the server's log
    Log {
        #[arg(short = 'n', long, default_value_t = 20)]
        lines: usize,
    },
}

pub fn run(config: &HostConfig, cmd: ServerCommand) -> Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    runtime.block_on(async {
        match cmd {
            ServerCommand::Start => start(config).await,
            ServerCommand::Stop => stop(config).await,
            ServerCommand::Restart => {
                if !matches!(daemon::local_status(config).await?, LocalStatus::Stopped) {
                    stop(config).await?;
                }
                start(config).await
            }
            ServerCommand::Status { quiet } => status(config, quiet).await,
            ServerCommand::Install => {
                // It would be in the way of the one that's about to start.
                if !service::installed() && daemon::local_status(config).await?.is_running() {
                    stop(config).await?;
                }
                make_admin()?;
                service::install(config).await
            }
            ServerCommand::Uninstall => service::uninstall(),
            ServerCommand::Log { lines } => {
                for line in daemon::log_tail(config, lines)? {
                    println!("{line}");
                }
                Ok(())
            }
        }
    })
}

fn make_admin() -> Result<()> {
    let account = Account::load_or_create()?;
    if daemon::ensure_admin(&account.fingerprint())? {
        println!("Made your account an admin of this host");
    }
    Ok(())
}

async fn start(config: &HostConfig) -> Result<()> {
    make_admin()?;
    if service::installed() {
        service::start(config).await?;
    } else {
        daemon::start(config).await?;
    }
    println!("Server running at {} (public URL {})", daemon::local_url(config), config.public_url);
    Ok(())
}

async fn stop(config: &HostConfig) -> Result<()> {
    match daemon::local_status(config).await? {
        LocalStatus::Stopped => bail!("the server isn't running"),
        LocalStatus::Stale(_) => {
            daemon::ControlFile::remove(config)?;
            println!("The server had already stopped (cleaned up after it)");
            return Ok(());
        }
        LocalStatus::Running { .. } => {}
    }
    let client = ApiClient::new(&daemon::local_url(config), Account::load_or_create()?)?;
    client.shutdown().await?;
    daemon::wait_stopped(config).await?;
    println!("Server stopped");
    Ok(())
}

/// The exit code for not running, which is what systemctl and LSB scripts use.
const NOT_RUNNING: i32 = 3;

async fn status(config: &HostConfig, quiet: bool) -> Result<()> {
    let status = daemon::local_status(config).await?;
    if quiet {
        std::process::exit(if status.is_running() { 0 } else { NOT_RUNNING });
    }
    match status {
        LocalStatus::Stopped => {
            println!("Stopped");
            std::process::exit(NOT_RUNNING);
        }
        LocalStatus::Stale(control) => {
            println!("Stopped unexpectedly (pid {} left its control file behind; `server start` will clean up)", control.pid);
            std::process::exit(NOT_RUNNING);
        }
        LocalStatus::Running { control, health } => {
            let pid = control.map_or("?".into(), |c| c.pid.to_string());
            println!("Running at {} (pid {pid}, version {}, up {}s)", daemon::local_url(config), health.version, health.uptime_secs);
            // Details need an admin login; show them when we can.
            if let Ok(client) = ApiClient::new(&daemon::local_url(config), Account::load_or_create()?)
                && let Ok(status) = client.status().await
            {
                println!("Public URL {}, {} feeds, {} videos", status.public_url, status.feeds, status.videos);
            }
        }
    }
    Ok(())
}
