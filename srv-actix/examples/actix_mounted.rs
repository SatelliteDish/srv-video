//! An Actix Web app with srv mounted at `/video`, beside its own routes. Takes its settings from
//! the environment, so the conformance suite can test it: see `srv-conformance --program`.
use actix_web::{App, HttpServer, web};
use srv_core::host::HostConfig;
use srv_server::Engine;

#[actix_web::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} isn't set"));
    let mut config = HostConfig::new(var("SRV_PUBLIC_URL"), var("SRV_DATA_DIR"));
    config.admins = serde_json::from_str(&var("SRV_ADMINS"))?;
    config.transcode.enabled = var("SRV_TRANSCODE__ENABLED") == "true";

    let engine = Engine::new(config)?;
    engine.spawn_worker();
    let port: u16 = var("SRV_SERVER__PORT").parse()?;
    HttpServer::new(move || {
        App::new().route("/", web::get().to(|| async { "My own site" })).service(srv_actix::scope("/video", &engine))
    })
    .bind(("127.0.0.1", port))?
    .run()
    .await?;
    Ok(())
}
