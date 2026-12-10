//! An Axum app with srv mounted at `/video`, beside its own routes. Takes its settings from the
//! environment, so the conformance suite can test it: see `srv-conformance --program`.
use axum::{Router, routing::get};
use srv_core::host::HostConfig;
use srv_server::Engine;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} isn't set"));
    let mut config = HostConfig::new(var("SRV_PUBLIC_URL"), var("SRV_DATA_DIR"));
    config.admins = serde_json::from_str(&var("SRV_ADMINS"))?;
    config.transcode.enabled = var("SRV_TRANSCODE__ENABLED") == "true";

    let engine = Engine::new(config)?;
    engine.spawn_worker();
    let app = Router::new().route("/", get(|| async { "My own site" })).nest("/video", engine.router());

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", var("SRV_SERVER__PORT").parse::<u16>()?)).await?;
    axum::serve(listener, app).await?;
    Ok(())
}
