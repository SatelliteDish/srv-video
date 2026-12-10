//! The standalone server: `srv-server` listening on a port, with its background work running.
use srv_core::{
    host::{HostConfig, daemon::ControlFile},
    unix_now,
};
use srv_server::Engine;
use std::{
    io::{self, IsTerminal as _},
    time::Duration,
};
use tokio::{net::TcpListener, signal};
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

/// How long to let viewers finish once asked to stop, as one that's paused could take forever.
const STOP_TIMEOUT: Duration = Duration::from_secs(30);

/// Resolves on Ctrl-C, or on being told to stop by the system.
async fn stop_signal() {
    #[cfg(unix)]
    {
        let mut terminate = signal::unix::signal(signal::unix::SignalKind::terminate()).expect("can listen for signals");
        tokio::select! {
            _ = signal::ctrl_c() => {}
            _ = terminate.recv() => {}
        }
    }
    #[cfg(not(unix))]
    let _ = signal::ctrl_c().await;
}

#[tokio::main]
async fn main() -> io::Result<()> {
    // Colours only for people: this usually goes to a log file, which the GUI shows.
    tracing_subscriber::fmt().with_target(false).with_ansi(io::stdout().is_terminal()).init();
    let config = HostConfig::load(None).map_err(io::Error::other)?;
    let (bind, port) = (config.server.bind.clone(), config.server.port);

    let stop = CancellationToken::new();
    let engine = Engine::with_shutdown(config.clone(), stop.clone()).map_err(io::Error::other)?;
    let listener = TcpListener::bind((bind.as_str(), port)).await?;
    engine.spawn_worker();

    let control = ControlFile {
        pid: std::process::id(),
        version: srv_server::VERSION.into(),
        started_at: unix_now(),
        bind: bind.clone(),
        port,
    };
    if let Err(e) = control.write(&config) {
        warn!("Could not write control file, local clients won't see this server: {e}");
    }
    info!("Listening on {bind}:{port}, public URL {}", config.public_url);
    if config.admins.is_empty() {
        warn!("No admins configured: run `srv-host admin add` to manage this host");
    }

    tokio::spawn({
        let stop = stop.clone();
        async move {
            stop_signal().await;
            stop.cancel();
        }
    });
    let server = axum::serve(listener, engine.router()).with_graceful_shutdown({
        let stop = stop.clone();
        async move { stop.cancelled().await }
    });
    let finished = tokio::select! {
        result = server.into_future() => result,
        // In-flight streams get a while to finish, then the program ends anyway.
        () = async { stop.cancelled().await; tokio::time::sleep(STOP_TIMEOUT).await } => {
            warn!("Stopping with requests still running");
            Ok(())
        }
    };
    let _ = ControlFile::remove_own(&config);
    info!("Stopped");
    finished
}
