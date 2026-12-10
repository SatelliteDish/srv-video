//! Converts uploads in the background, one at a time.
//!
//! Jobs live in the database rather than in memory: `srv-host` adds videos directly, without
//! the daemon knowing, and unfinished work should survive a restart. So this polls for them.
use futures::{StreamExt as _, stream};
use tracing::{error, info, warn};
use srv_core::host::{
    transcode::{self, MasterPlan},
    upload,
    video::{self, ConversionJob},
};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::Stdio,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tokio::{
    process::Command,
    task::spawn_blocking,
    time::{interval, sleep},
};

use crate::{Engine, with_host};

const POLL_INTERVAL: Duration = Duration::from_secs(5);
const EVICT_INTERVAL: Duration = Duration::from_secs(60);
/// How much of ffmpeg's output to keep when reporting why it failed.
const MAX_ERROR_LEN: usize = 500;
/// Whether the missing ffmpeg has been reported, so a waiting video doesn't repeat it every poll.
static REPORTED_MISSING: AtomicBool = AtomicBool::new(false);

/// Deletes a file when dropped, for output that may be left unfinished.
pub struct RemoveOnDrop(pub PathBuf);

impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Runs ffmpeg to completion, stopping it if this future is dropped.
pub async fn run_ffmpeg(ffmpeg: &Path, args: Vec<OsString>) -> Result<(), String> {
    let output = Command::new(ffmpeg)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|e| format!("could not run {}: {e}", ffmpeg.display()))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stderr = stderr.trim();
    // The end is the useful part.
    let start = stderr.char_indices().rev().nth(MAX_ERROR_LEN).map_or(0, |(i, _)| i);
    Err(format!("ffmpeg failed ({}): {}", output.status, &stderr[start..]))
}

/// Runs for as long as the daemon does.
pub async fn run(state: Engine) {
    // Separate from conversions, which can take hours, and needed even with them turned off:
    // scaled video that was already cached still has to be trimmed. Started only now because
    // opening a host can migrate its database, which two connections can't do at once.
    tokio::spawn(evict_periodically(state.clone()));

    if !state.config.transcode.enabled {
        return;
    }
    if !ffmpeg_available(&state).await {
        warn!("ffmpeg or ffprobe not found: videos will be published as uploaded, and only at their own resolution");
    }

    loop {
        match run_next_job(&state).await {
            Ok(true) => {}
            Ok(false) => sleep(POLL_INTERVAL).await,
            Err(e) => {
                error!("Could not check for videos to convert: {e}");
                sleep(POLL_INTERVAL).await;
            }
        }
    }
}

async fn ffmpeg_available(state: &Engine) -> bool {
    let config = state.config.transcode.clone();
    spawn_blocking(move || transcode::available(&config)).await.unwrap_or(false)
}

async fn evict_periodically(state: Engine) {
    let mut ticks = interval(EVICT_INTERVAL);
    loop {
        ticks.tick().await;
        evict(&state).await;
    }
}

async fn evict(state: &Engine) {
    let max_bytes = state.config.transcode.cache_max_bytes;
    let result = with_host(state, move |host| Ok(transcode::evict_cache(host.data_dir(), max_bytes))).await;
    match result {
        Ok(0) => {}
        Ok(freed) => info!("Freed {freed} bytes of cached video segments"),
        Err(e) => warn!("Could not trim the video segment cache: {e}"),
    }
    match with_host(state, upload::sweep).await {
        Ok(0) => {}
        Ok(removed) => info!("Removed {removed} abandoned uploads"),
        Err(e) => warn!("Could not clean up abandoned uploads: {e}"),
    }
}

/// Converts the next waiting video. Returns whether there was one it could convert: with
/// transcoding off or ffmpeg missing, videos keep waiting, since neither says anything is
/// wrong with them.
pub async fn run_next_job(state: &Engine) -> Result<bool, crate::error::HttpError> {
    if !state.config.transcode.enabled || !with_host(state, video::has_pending_jobs).await? {
        return Ok(false);
    }
    if !ffmpeg_available(state).await {
        if !REPORTED_MISSING.swap(true, Ordering::Relaxed) {
            warn!("ffmpeg or ffprobe not found: videos waiting to be converted will stay hidden until they're available");
        }
        return Ok(false);
    }
    REPORTED_MISSING.store(false, Ordering::Relaxed);

    let Some(job) = with_host(state, video::claim_next_job).await? else {
        return Ok(false);
    };
    info!("Converting video {}", job.id);
    // Keeping the claim as long as this takes, in case other processes are looking for work.
    let renewing = async {
        loop {
            sleep(Duration::from_secs(video::LEASE_RENEW_SECS)).await;
            let job = job.clone();
            if let Err(e) = with_host(state, move |host| video::renew_job(host, &job)).await {
                warn!("Could not keep the claim on a conversion: {e}");
            }
        }
    };
    let outcome = tokio::select! {
        outcome = convert(state, &job) => outcome,
        never = renewing => never,
    };
    match outcome {
        Ok(plan) => info!("Converted video {} ({plan:?})", job.id),
        Err(reason) => {
            error!("Could not convert video {}: {reason}", job.id);
            let failed = job.clone();
            with_host(state, move |host| video::fail_job(host, &failed, &reason)).await?;
        }
    }
    Ok(true)
}

async fn convert(state: &Engine, job: &ConversionJob) -> Result<MasterPlan, String> {
    let config = state.config.transcode.clone();
    let output = RemoveOnDrop(job.output.clone());
    let remote = state.config.s3.is_some();
    // A copy for ffmpeg, if the upload's kept elsewhere.
    let _input = remote.then(|| RemoveOnDrop(job.input.clone()));
    let fetching = job.clone();
    with_host(state, move |host| video::fetch_job_input(host, &fetching)).await.map_err(|e| e.to_string())?;

    let (probe_config, input) = (config.clone(), job.input.clone());
    let source = spawn_blocking(move || transcode::probe(&probe_config, &input)).await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
    let plan = transcode::plan_master(&source);
    run_ffmpeg(&config.ffmpeg(), transcode::master_args(plan, &job.input, &job.output)).await?;

    // Inspected again, as the result is what's served.
    let (probe_config, converted) = (config, output.0.clone());
    let result = spawn_blocking(move || transcode::probe(&probe_config, &converted)).await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
    if remote {
        make_all_segments(state, job, &result).await?;
    }
    let done = job.clone();
    with_host(state, move |host| video::finish_job(host, &done, &result)).await.map_err(|e| e.to_string())?;
    Ok(plan)
}

/// Makes every resolution of a video and sends them to object storage, for a host that doesn't make
/// them as they're asked for, as nothing's running when they are.
async fn make_all_segments(state: &Engine, job: &ConversionJob, master: &transcode::MediaInfo) -> Result<(), String> {
    let dimensions = (master.width, master.height);
    let count = transcode::segment_count(master.duration_ms);
    let segments: Vec<(u64, u64)> = transcode::ladder(dimensions).into_iter().flat_map(|rung| (0..count).map(move |n| (rung, n))).collect();
    let at_once = state.config.transcode.max_concurrent_segments.max(1);
    let ffmpeg = state.config.transcode.ffmpeg();
    let results: Vec<Result<(), String>> = stream::iter(segments)
        .map(|(rung, n)| {
            let (job, ffmpeg) = (job.clone(), ffmpeg.clone());
            async move {
                let partial = RemoveOnDrop(job.output.with_extension(format!("{rung}.{n}.ts")));
                let args = transcode::segment_args(&job.output, dimensions, rung, n, count, &partial.0);
                run_ffmpeg(&ffmpeg, args).await?;
                let key = transcode::segment_key(&job.id, rung, n);
                let path = partial.0.clone();
                with_host(state, move |host| host.blobs.put_file(&key, &path, transcode::SEGMENT_MIME)).await.map_err(|e| e.to_string())
            }
        })
        .buffer_unordered(at_once)
        .collect()
        .await;
    results.into_iter().collect()
}
