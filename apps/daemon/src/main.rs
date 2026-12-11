//! The standalone server: `srv-server` listening on a port, with its background work running.
use srv_core::{
    host::{HostConfig, daemon::ControlFile},
    unix_now,
};
use srv_server::Engine;
use std::{
    io::{self, IsTerminal as _},
    process::ExitCode,
    time::Duration,
};
use tokio::{net::TcpListener, signal};
use tokio_util::sync::CancellationToken;
use tracing::{error, info, warn};

mod tls;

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

async fn serve_plain(address: (&str, u16), router: axum::Router, stop: CancellationToken) -> io::Result<()> {
    let listener = TcpListener::bind(address).await?;
    axum::serve(listener, router).with_graceful_shutdown(async move { stop.cancelled().await }).await
}

#[tokio::main]
async fn main() -> ExitCode {
    // Colours only for people: this usually goes to a log file, which the GUI shows.
    tracing_subscriber::fmt().with_target(false).with_ansi(io::stdout().is_terminal()).init();
    // Both of what rustls could use end up built into this program, so it has to be told which.
    let _ = rustls::crypto::ring::default_provider().install_default();
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            error!("{e}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> io::Result<()> {
    let config = HostConfig::load(None).map_err(io::Error::other)?;
    let (bind, port) = (config.server.bind.clone(), config.server.port);

    let stop = CancellationToken::new();
    let engine = Engine::standalone(config.clone(), stop.clone()).map_err(io::Error::other)?;
    engine.spawn_worker();

    let control = ControlFile {
        pid: std::process::id(),
        version: srv_server::VERSION.into(),
        build: srv_core::BUILD_ID.into(),
        started_at: unix_now(),
        bind: bind.clone(),
        port,
    };
    if let Err(e) = control.write(&config) {
        warn!("Could not write control file, local clients won't see this server: {e}");
    }
    info!("Listening on {bind}:{port}, public URL {}", config.public_url);
    if config.server.tls.is_some() && !config.public_url.starts_with("https://") {
        warn!("This host speaks HTTPS, but public_url says {}, so its links won't work", config.public_url);
    }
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
    let router = engine.router();
    let serving = async {
        match &config.server.tls {
            None => serve_plain((bind.as_str(), port), router, stop.clone()).await,
            Some(tls) => {
                // Tools on this machine can't check a certificate for 127.0.0.1, so they get a port
                // of their own, which nothing else can reach.
                let address = tokio::net::lookup_host((bind.as_str(), port))
                    .await?
                    .next()
                    .ok_or_else(|| io::Error::other(format!("nothing found at {bind}")))?;
                let handle = axum_server::Handle::new();
                let draining = handle.clone();
                let waiting = stop.clone();
                tokio::spawn(async move {
                    waiting.cancelled().await;
                    draining.graceful_shutdown(Some(STOP_TIMEOUT));
                });
                info!("Tools on this machine can use http://127.0.0.1:{}", config.server.local_port);
                let data_dir = config.data_dir().map_err(io::Error::other)?;
                tokio::try_join!(
                    serve_plain(("127.0.0.1", config.server.local_port), router.clone(), stop.clone()),
                    tls::serve(router.clone(), address, tls, &data_dir, handle),
                )
                .map(|_| ())
            }
        }
    };
    let finished = tokio::select! {
        result = serving => result,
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
