//! Converts one video and exits, for running as a task of its own. ffmpeg is reading something
//! anyone with an upload could have made, so this has no way into the host's database: everything
//! it does is in object storage, and it leaves a note there saying how it went.
use anyhow::{Context as _, Result};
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
use tokio::task::spawn_blocking;
use tracing::info;

/// Object storage. Asked for anew each time, as a conversion can outlast its credentials.
struct Storage(S3Config);

impl Storage {
    /// Runs something that uses object storage, which blocks.
    async fn with_store<T: Send + 'static>(&self, f: impl FnOnce(&S3Store) -> srv_core::Result<T> + Send + 'static) -> Result<T> {
        let config = self.0.clone();
        Ok(spawn_blocking(move || f(&S3Store::new(&config)?)).await??)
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
    let storage = Arc::new(Storage(S3Config {
        bucket: required("SRV_BUCKET")?,
        region: std::env::var("AWS_REGION").unwrap_or_else(|_| "us-east-1".into()),
        endpoint: std::env::var("SRV_S3_ENDPOINT").ok(),
        access_key: None,
        secret_key: None,
        session_token: None,
        cdn: None,
        path_style: None,
    }));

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
