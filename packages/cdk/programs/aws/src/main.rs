//! A srv host on AWS. One program with three jobs, chosen by `SRV_AWS_ROLE`:
//!
//! - `api` answers HTTP requests in Lambda, through API Gateway.
//! - `server` answers them in a container, through a load balancer.
//! - `results` hears from the state machine that runs conversions, and from a schedule that keeps
//!   things tidy, as nothing's running in between to do it.
//!
//! Settings are in the environment, with secrets in Parameter Store: see `@srv-video/cdk`, which sets all of this up.
use anyhow::{Context as _, Result};
use aws_config::SdkConfig;
use aws_sdk_dsql::auth_token::{AuthTokenGenerator, Config as TokenConfig};
use axum::{
    Router,
    body::Body as AxumBody,
    extract::{Request as AxumRequest, State},
    http::StatusCode,
    middleware::{self, Next},
    response::{IntoResponse as _, Response as AxumResponse},
    routing::get,
};
use http_body_util::BodyExt as _;
use lambda_http::{Body as LambdaBody, Error as LambdaError, Request as LambdaRequest, Response as LambdaResponse};
use serde::{Deserialize, Serialize};
use srv_core::{
    host::{
        HostConfig,
        config::{CdnConfig, S3Config, TranscodeConfig},
        conversion_result::{ConversionResult, result_key},
        sql::{PasswordSource, PoolOptions},
        upload, video,
    },
    unix_now,
};
use srv_server::{Engine, EngineOptions};
use std::sync::Arc;
use tower::ServiceExt as _;
use tracing::{error, info};

/// The header CloudFront adds, so nothing can reach this by going straight to API Gateway.
const ORIGIN_HEADER: &str = "x-srv-origin";

fn optional(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

fn required(name: &str) -> Result<String> {
    optional(name).with_context(|| format!("{name} isn't set"))
}

/// A setting that's either in the environment, as `NAME`, or Parameter Store, named by `NAME_PARAM`.
async fn setting(aws: &SdkConfig, name: &str) -> Result<Option<String>> {
    if let Some(value) = optional(name) {
        return Ok(Some(value));
    }
    let Some(parameter) = optional(&format!("{name}_PARAM")) else { return Ok(None) };
    let found = aws_sdk_ssm::Client::new(aws)
        .get_parameter()
        .name(&parameter)
        .with_decryption(true)
        .send()
        .await
        .with_context(|| format!("couldn't read the parameter {parameter}"))?;
    Ok(found.parameter.and_then(|p| p.value))
}

async fn needed(aws: &SdkConfig, name: &str) -> Result<String> {
    setting(aws, name).await?.with_context(|| format!("neither {name} nor {name}_PARAM is set"))
}

/// A password that lasts a while, for each connection to the database, as DSQL has no fixed one.
fn dsql_password(aws: &SdkConfig, endpoint: String) -> Result<PasswordSource> {
    let region = aws.region().context("no AWS region")?.clone();
    let generator = AuthTokenGenerator::new(TokenConfig::builder().hostname(endpoint).region(region).build().map_err(|e| anyhow::anyhow!("{e}"))?);
    let (aws, runtime) = (aws.clone(), tokio::runtime::Handle::current());
    Ok(Arc::new(move || {
        runtime.block_on(generator.db_connect_admin_auth_token(&aws)).map(|token| token.to_string()).map_err(|e| e.to_string())
    }))
}

async fn host_config(aws: &SdkConfig) -> Result<(HostConfig, PoolOptions)> {
    // Nothing's kept here for long: it's only somewhere to work.
    let mut config = HostConfig::new(needed(aws, "SRV_PUBLIC_URL").await?, std::env::temp_dir().join("srv"));
    config.secret = Some(needed(aws, "SRV_SECRET").await?);
    config.admins = serde_json::from_str(&required("SRV_ADMINS")?).context("SRV_ADMINS should be a JSON list")?;
    config.transcode = TranscodeConfig { elsewhere: true, ..Default::default() };

    let cdn = match setting(aws, "SRV_CDN_PRIVATE_KEY").await? {
        Some(private_key) => Some(CdnConfig { url: needed(aws, "SRV_CDN_URL").await?, key_id: required("SRV_CDN_KEY_ID")?, private_key }),
        None => None,
    };
    config.s3 = Some(S3Config {
        bucket: required("SRV_BUCKET")?,
        region: aws.region().context("no AWS region")?.to_string(),
        endpoint: optional("SRV_S3_ENDPOINT"),
        access_key: None,
        secret_key: None,
        session_token: None,
        cdn,
        path_style: None,
    });

    let mut database = PoolOptions::default();
    match (setting(aws, "SRV_DATABASE_URL").await?, optional("SRV_DSQL_ENDPOINT")) {
        (Some(url), _) => config.database_url = Some(url),
        (None, Some(endpoint)) => {
            config.database_url = Some(format!("postgres://admin@{endpoint}/postgres?sslmode=require"));
            database = PoolOptions { password: Some(dsql_password(aws, endpoint)?), dsql: true };
        }
        (None, None) => anyhow::bail!("neither SRV_DATABASE_URL nor SRV_DSQL_ENDPOINT is set"),
    }
    Ok((config, database))
}

/// Starts conversions, by way of the state machine.
#[derive(Clone)]
struct Conversions {
    client: aws_sdk_sfn::Client,
    state_machine: String,
}

#[derive(Serialize, Deserialize)]
struct ConversionInput {
    id: String,
    input_key: String,
}

impl Conversions {
    async fn new(aws: &SdkConfig) -> Result<Self> {
        Ok(Self { client: aws_sdk_sfn::Client::new(aws), state_machine: needed(aws, "SRV_STATE_MACHINE_ARN").await? })
    }

    /// Starts converting a video, if it's still waiting. If that can't be done, the schedule tries
    /// again, so this doesn't fail the upload.
    async fn start(&self, engine: &Engine, id: String) {
        let claiming = id.clone();
        let input_key = match engine.with_host(move |host| video::claim_for_elsewhere(host, &claiming)).await {
            Ok(Some(input_key)) => input_key,
            Ok(None) => return,
            Err(e) => return error!("Could not claim {id}: {e}"),
        };
        let input = serde_json::to_string(&ConversionInput { id: id.clone(), input_key }).expect("strings serialize");
        // The time as well, as a name can't be used twice, and a video can be tried again.
        let started = self.client.start_execution().state_machine_arn(&self.state_machine).name(format!("{id}-{}", unix_now())).input(input).send().await;
        if let Err(e) = started {
            error!("Could not start converting {id}: {e:?}");
            let releasing = id.clone();
            let _ = engine.with_host(move |host| video::release_claim(host, &releasing)).await;
        }
    }
}

/// Refuses anything that didn't come through CloudFront.
async fn require_origin(State(expected): State<Arc<String>>, request: AxumRequest, next: Next) -> AxumResponse {
    let given = request.headers().get(ORIGIN_HEADER).and_then(|value| value.to_str().ok());
    if given != Some(expected.as_str()) {
        return StatusCode::FORBIDDEN.into_response();
    }
    next.run(request).await
}

/// Answers a request from API Gateway, which only deals in whole bodies.
async fn answer(router: Router, request: LambdaRequest) -> Result<LambdaResponse<LambdaBody>, LambdaError> {
    let (parts, body) = request.into_parts();
    let body = match body {
        LambdaBody::Empty => AxumBody::empty(),
        LambdaBody::Text(text) => AxumBody::from(text),
        LambdaBody::Binary(bytes) => AxumBody::from(bytes),
        other => AxumBody::from(other.to_vec()),
    };
    let response = router.oneshot(axum::http::Request::from_parts(parts, body)).await.unwrap_or_else(|never| match never {});
    let (parts, body) = response.into_parts();
    let bytes = body.collect().await?.to_bytes();
    let text = parts.headers.get("content-type").and_then(|v| v.to_str().ok()).is_some_and(|t| t.starts_with("application/json") || t.starts_with("text/") || t.contains("xml") || t.contains("mpegurl"));
    let body = match (bytes.is_empty(), text) {
        (true, _) => LambdaBody::Empty,
        (false, true) => match String::from_utf8(bytes.to_vec()) {
            Ok(text) => LambdaBody::Text(text),
            Err(e) => LambdaBody::Binary(e.into_bytes()),
        },
        (false, false) => LambdaBody::Binary(bytes.to_vec()),
    };
    Ok(LambdaResponse::from_parts(parts, body))
}

/// Everything the host serves, only for requests that came through CloudFront.
async fn router(aws: &SdkConfig) -> Result<Router> {
    let (config, database) = host_config(aws).await?;
    let conversions = Conversions::new(aws).await?;
    let engine_slot: Arc<std::sync::OnceLock<Engine>> = Arc::default();
    let on_video_waiting = {
        let (conversions, engine_slot) = (conversions.clone(), engine_slot.clone());
        Arc::new(move |id: String| {
            let (conversions, engine) = (conversions.clone(), engine_slot.get().cloned());
            Box::pin(async move {
                if let Some(engine) = engine {
                    conversions.start(&engine, id).await;
                }
            }) as std::pin::Pin<Box<dyn Future<Output = ()> + Send>>
        }) as srv_server::OnVideoWaiting
    };
    let engine = Engine::with_options(config, EngineOptions { database, on_video_waiting: Some(on_video_waiting), ..Default::default() })?;
    let _ = engine_slot.set(engine.clone());

    let mut router = engine.router();
    if let Some(secret) = setting(aws, "SRV_ORIGIN_SECRET").await? {
        router = router.layer(middleware::from_fn_with_state(Arc::new(secret), require_origin));
    }
    Ok(router)
}

/// What a load balancer asks, to know this is running. Outside of what needs to come through
/// CloudFront, so it says nothing else.
const HEALTH_PATH: &str = "/healthy";

fn with_health(router: Router) -> Router {
    Router::new().route(HEALTH_PATH, get(|| async { "ok" })).merge(router)
}

async fn asked_to_stop() {
    #[cfg(unix)]
    {
        let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("signals can be listened for");
        tokio::select! { _ = tokio::signal::ctrl_c() => (), _ = terminate.recv() => () }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}

async fn run_server(aws: SdkConfig) -> Result<()> {
    let port: u16 = optional("SRV_PORT").map_or(Ok(8080), |port| port.parse()).context("SRV_PORT should be a number")?;
    let router = with_health(router(&aws).await?);
    let listener = tokio::net::TcpListener::bind((optional("SRV_BIND").as_deref().unwrap_or("0.0.0.0"), port)).await?;
    info!("Listening on {}", listener.local_addr()?);
    axum::serve(listener, router).with_graceful_shutdown(asked_to_stop()).await?;
    info!("Stopped");
    Ok(())
}

async fn run_api(aws: SdkConfig) -> Result<()> {
    let router = router(&aws).await?;
    lambda_http::run(lambda_http::service_fn(move |request| answer(router.clone(), request))).await.map_err(|e| anyhow::anyhow!("{e}"))
}

/// What the state machine and the schedule send to the `results` role.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum ResultEvent {
    /// A conversion ended. `crashed` if it didn't get as far as saying how it went.
    Conversion {
        id: String,
        input_key: String,
        #[serde(default)]
        crashed: bool,
    },
    /// Time to tidy up.
    Sweep { sweep: bool },
}

async fn record_conversion(engine: &Engine, id: String, input_key: String, crashed: bool) -> Result<()> {
    let result = if crashed {
        ConversionResult::Failed { error: "the conversion stopped unexpectedly, perhaps from running out of memory or disk".into() }
    } else {
        let key = result_key(&id);
        engine
            .with_host(move |host| {
                let place = tempfile::NamedTempFile::new()?;
                host.blobs.fetch_to(&key, place.path())?;
                let note = std::fs::read(place.path())?;
                host.blobs.delete(&key);
                Ok(serde_json::from_slice(&note)?)
            })
            .await?
    };
    info!("Conversion of {id} ended: {result:?}");
    Ok(engine.with_host(move |host| result.apply(host, &id, &input_key)).await?)
}

async fn run_results(aws: SdkConfig) -> Result<()> {
    let (config, database) = host_config(&aws).await?;
    let conversions = Conversions::new(&aws).await?;
    let engine = Engine::with_options(config, EngineOptions { database, ..Default::default() })?;
    lambda_runtime::run(lambda_runtime::service_fn(move |event: lambda_runtime::LambdaEvent<ResultEvent>| {
        let (engine, conversions) = (engine.clone(), conversions.clone());
        async move {
            match event.payload {
                ResultEvent::Conversion { id, input_key, crashed } => record_conversion(&engine, id, input_key, crashed).await.map_err(|e| format!("{e:#}"))?,
                ResultEvent::Sweep { .. } => {
                    let removed = engine.with_host(upload::sweep).await.map_err(|e| e.to_string())?;
                    let waiting = engine.with_host(video::claimable_ids).await.map_err(|e| e.to_string())?;
                    info!("Removed {removed} abandoned uploads, and found {} videos to try again", waiting.len());
                    for id in waiting {
                        conversions.start(&engine, id).await;
                    }
                }
            }
            Ok::<_, String>(serde_json::json!({ "ok": true }))
        }
    }))
    .await
    .map_err(|e| anyhow::anyhow!("{e}"))
}

#[tokio::main]
async fn main() -> Result<()> {
    // Without what Postgres has to say about things already existing, each time something starts.
    let filter = tracing_subscriber::EnvFilter::new("info,tokio_postgres=warn,postgres=warn");
    tracing_subscriber::fmt().with_env_filter(filter).with_target(false).with_ansi(false).without_time().init();
    let aws = aws_config::load_defaults(aws_config::BehaviorVersion::latest()).await;
    match required("SRV_AWS_ROLE")?.as_str() {
        "api" => run_api(aws).await,
        "server" => run_server(aws).await,
        "results" => run_results(aws).await,
        other => anyhow::bail!("unknown SRV_AWS_ROLE \"{other}\""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn status(router: &Router, header: Option<&str>) -> StatusCode {
        status_of(router, "/", header).await
    }

    async fn status_of(router: &Router, path: &str, header: Option<&str>) -> StatusCode {
        let mut request = axum::http::Request::builder().uri(path);
        if let Some(header) = header {
            request = request.header(ORIGIN_HEADER, header);
        }
        router.clone().oneshot(request.body(AxumBody::empty()).unwrap()).await.unwrap().status()
    }

    #[tokio::test]
    async fn only_cloudfront_gets_through() {
        let router = Router::new().route("/", get(|| async { "hello" })).layer(middleware::from_fn_with_state(Arc::new("secret".to_string()), require_origin));
        assert_eq!(status(&router, Some("secret")).await, StatusCode::OK);
        assert_eq!(status(&router, Some("wrong")).await, StatusCode::FORBIDDEN);
        assert_eq!(status(&router, None).await, StatusCode::FORBIDDEN);

        // A load balancer checks on it directly, which doesn't let anything else through.
        let router = with_health(router);
        assert_eq!(status_of(&router, HEALTH_PATH, None).await, StatusCode::OK);
        assert_eq!(status(&router, None).await, StatusCode::FORBIDDEN);
        assert_eq!(status(&router, Some("secret")).await, StatusCode::OK);
    }

    #[test]
    fn events_from_the_state_machine_and_the_schedule_are_understood() {
        let conversion: ResultEvent = serde_json::from_str(r#"{"id":"a","input_key":"videos/a.upload"}"#).unwrap();
        assert!(matches!(conversion, ResultEvent::Conversion { crashed: false, .. }));
        let crash: ResultEvent = serde_json::from_str(r#"{"id":"a","input_key":"videos/a.upload","crashed":true}"#).unwrap();
        assert!(matches!(crash, ResultEvent::Conversion { crashed: true, .. }));
        let sweep: ResultEvent = serde_json::from_str(r#"{"sweep":true}"#).unwrap();
        assert!(matches!(sweep, ResultEvent::Sweep { .. }));
    }
}
