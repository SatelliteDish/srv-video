//! Converting a video, without needing anything but ffmpeg: not the database, and not even where
//! the files end up. [`worker`](crate::worker) does this in-process, and other programs can do it
//! somewhere else entirely.
use futures::{StreamExt as _, future::BoxFuture, stream};
use srv_core::host::{
    config::TranscodeConfig,
    transcode::{self, MasterPlan, MediaInfo},
};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::task::spawn_blocking;

use crate::worker::{FfmpegLimits, RemoveOnDrop, run_ffmpeg};

async fn probed(config: &TranscodeConfig, path: &Path) -> Result<MediaInfo, String> {
    let (config, path) = (config.clone(), path.to_path_buf());
    spawn_blocking(move || transcode::probe(&config, &path)).await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())
}

/// Converts the upload at `input` to the master copy at `output`, returning how and what that is.
/// Refuses anything that can't be read.
pub async fn convert_master(config: &TranscodeConfig, input: &Path, output: &Path) -> Result<(MasterPlan, MediaInfo), String> {
    let source = probed(config, input).await?;
    let plan = transcode::plan_master(&source);
    let limits = FfmpegLimits { time: Duration::from_secs(config.max_conversion_secs), memory_mib: config.max_ffmpeg_memory_mib };
    run_ffmpeg(&config.ffmpeg(), transcode::master_args(plan, input, output), limits).await?;
    // Inspected again, as the result is what's served.
    Ok((plan, probed(config, output).await?))
}

/// Makes every resolution of a master, in advance, handing over each finished segment with its key
/// to keep it under. `scratch` is a folder for files on their way.
pub async fn make_all_segments(
    config: &TranscodeConfig,
    id: &str,
    master: &Path,
    info: &MediaInfo,
    scratch: &Path,
    keep: impl Fn(String, PathBuf) -> BoxFuture<'static, Result<(), String>>,
) -> Result<(), String> {
    let dimensions = (info.width, info.height);
    let count = transcode::segment_count(info.duration_ms);
    let segments: Vec<(u64, u64)> = transcode::ladder(dimensions).into_iter().flat_map(|rung| (0..count).map(move |n| (rung, n))).collect();
    let limits = FfmpegLimits { time: Duration::from_secs(config.max_segment_secs), memory_mib: config.max_ffmpeg_memory_mib };
    let ffmpeg = config.ffmpeg();
    let keep = &keep;
    let ffmpeg = &ffmpeg;
    let results: Vec<Result<(), String>> = stream::iter(segments)
        .map(|(rung, n)| async move {
            let partial = RemoveOnDrop(scratch.join(format!("{id}.{rung}.{n}.ts")));
            run_ffmpeg(ffmpeg, transcode::segment_args(master, dimensions, rung, n, count, &partial.0), limits).await?;
            keep(transcode::segment_key(id, rung, n), partial.0.clone()).await
        })
        .buffer_unordered(config.max_concurrent_segments.max(1))
        .collect()
        .await;
    results.into_iter().collect()
}
