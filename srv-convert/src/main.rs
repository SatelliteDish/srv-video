//! Converts one video and exits, for running as a task of its own. ffmpeg is reading something
//! anyone with an upload could have made, so this has no way into the host's database: everything
//! it does is in object storage, and it leaves a note there saying how it went.
use anyhow::{Context as _, Result};
use serde::Deserialize;
use srv_core::host::{
    config::{S3Config, TranscodeConfig},
    conversion_result::{ConversionResult, result_key},
    s3::S3Store,
    transcode,
    video,
};
use srv_server::conversion;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::{sync::Mutex, task::spawn_blocking};
use tracing::info;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct TaskCredentials {
    access_key_id: String,
    secret_access_key: String,
    token: String,
}

/// Object storage, with credentials kept fresh, as a conversion can outlast them.
struct Storage {
    config: S3Config,
    /// Where a container's task role's credentials are, if it has one. Otherwise the environment's.
    credentials_url: Option<String>,
    current: Mutex<Option<(std::time::Instant, TaskCredentials)>>,
}

/// How long to use credentials before getting new ones. They last for hours.
const CREDENTIALS_FOR: std::time::Duration = std::time::Duration::from_secs(30 * 60);

impl Storage {
    async fn store(&self) -> Result<S3Store> {
        let mut config = self.config.clone();
        if let Some(url) = &self.credentials_url {
            let mut current = self.current.lock().await;
            if current.as_ref().is_none_or(|(at, _)| at.elapsed() > CREDENTIALS_FOR) {
                let fresh = reqwest::get(url).await?.error_for_status()?.json().await.context("the task's credentials")?;
                *current = Some((std::time::Instant::now(), fresh));
            }
            let (_, credentials) = current.as_ref().expect("just set");
            config.access_key = Some(credentials.access_key_id.clone());
            config.secret_key = Some(credentials.secret_access_key.clone());
            config.session_token = Some(credentials.token.clone());
        }
        Ok(S3Store::new(&config)?)
    }

    /// Runs something that uses object storage, which blocks.
    async fn with_store<T: Send + 'static>(&self, f: impl FnOnce(&S3Store) -> srv_core::Result<T> + Send + 'static) -> Result<T> {
        let store = self.store().await?;
        Ok(spawn_blocking(move || f(&store)).await??)
    }
}

fn required(name: &str) -> Result<String> {
    std::env::var(name).with_context(|| format!("{name} isn't set"))
}

async fn convert(storage: &Arc<Storage>, id: &str, input_key: &str, scratch: &Path) -> Result<ConversionResult> {
    let input = scratch.join("input");
    let output = scratch.join("master.mp4");
    let config = TranscodeConfig { max_concurrent_segments: std::thread::available_parallelism().map_or(2, Into::into), ..Default::default() };

    info!("Fetching {input_key}");
    let (key, path) = (input_key.to_string(), input.clone());
    storage.with_store(move |store| store.fetch_to(&key, &path)).await?;

    info!("Converting");
    let (_, media) = conversion::convert_master(&config, &input, &output).await.map_err(anyhow::Error::msg)?;
    let size = std::fs::metadata(&output)?.len();

    info!("Making every resolution");
    let keeper = storage.clone();
    conversion::make_all_segments(&config, id, &output, &media, scratch, |key, path: PathBuf| {
        let storage = keeper.clone();
        Box::pin(async move {
            storage
                .with_store(move |store| {
                    let sent = store.put_file(&key, &path, transcode::SEGMENT_MIME);
                    let _ = std::fs::remove_file(&path);
                    sent
                })
                .await
                .map_err(|e| e.to_string())
        })
    })
    .await
    .map_err(anyhow::Error::msg)?;

    info!("Keeping the master");
    let key = video::master_key(id);
    let path = output.clone();
    storage.with_store(move |store| store.put_file(&key, &path, "video/mp4")).await?;
    Ok(ConversionResult::Converted { size, media })
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt().with_target(false).with_ansi(false).init();
    let id = required("SRV_VIDEO_ID")?;
    let input_key = required("SRV_INPUT_KEY")?;
    let storage = Arc::new(Storage {
        config: S3Config {
            bucket: required("SRV_BUCKET")?,
            region: std::env::var("AWS_REGION").unwrap_or_else(|_| "us-east-1".into()),
            endpoint: std::env::var("SRV_S3_ENDPOINT").ok(),
            access_key: None,
            secret_key: None,
            session_token: None,
            cdn: None,
            path_style: None,
        },
        credentials_url: std::env::var("AWS_CONTAINER_CREDENTIALS_RELATIVE_URI").ok().map(|path| format!("http://169.254.170.2{path}")),
        current: Mutex::default(),
    });

    let scratch = tempfile::tempdir()?;
    // Anything going wrong with the video is the result, for the owner to see. Only not being able
    // to say so is a failure of this program.
    let result = match convert(&storage, &id, &input_key, scratch.path()).await {
        Ok(result) => result,
        Err(e) => {
            tracing::error!("Could not convert {id}: {e:#}");
            ConversionResult::Failed { error: format!("{e:#}") }
        }
    };
    let (key, note) = (result_key(&id), serde_json::to_vec(&result)?);
    storage.with_store(move |store| store.put(&key, &note, "application/json")).await?;
    info!("Done");
    Ok(())
}
