//! The standalone server: `srv-server` listening on a port, with its background work running.
use actix_web::{App, HttpServer, web};
use slog::{Drain as _, Logger, info, o, warn};
use srv_core::{
    host::{HostConfig, daemon::ControlFile},
    unix_now,
};
use srv_server::{AppState, api, routes, worker};
use std::io;

fn logger() -> Logger {
    let decorator = slog_term::TermDecorator::new().build();
    let drain = slog_term::FullFormat::new(decorator).build().fuse();
    let drain = slog_async::Async::new(drain).build().fuse();
    Logger::root(drain, o!())
}

#[actix_web::main]
async fn main() -> io::Result<()> {
    let config = HostConfig::load(None).map_err(io::Error::other)?;
    let log = logger();
    let (bind, port) = (config.server.bind.clone(), config.server.port);
    let state = web::Data::new(AppState::new(config.clone(), log.clone()).map_err(io::Error::other)?);

    let server = HttpServer::new({
        let state = state.clone();
        move || App::new().app_data(state.clone()).configure(routes)
    })
    .bind((bind.as_str(), port))?
    .run();
    let _ = state.server.set(server.handle());
    actix_web::rt::spawn(worker::run(state.clone()));

    let control = ControlFile {
        pid: std::process::id(),
        version: api::server::VERSION.into(),
        started_at: unix_now(),
        bind: bind.clone(),
        port,
    };
    if let Err(e) = control.write(&config) {
        warn!(log, "Could not write control file, local clients won't see this server: {e}");
    }
    info!(log, "Listening on {bind}:{port}, public URL {}", config.public_url);
    if config.admins.is_empty() {
        warn!(log, "No admins configured: run `srv-host admin add` to manage this host");
    }

    let result = server.await;
    let _ = ControlFile::remove(&config);
    info!(log, "Stopped");
    result
}
