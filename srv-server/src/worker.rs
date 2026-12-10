//! Converts uploads in the background, one at a time.
//!
//! Jobs live in the database rather than in memory: `srv-host` adds videos directly, without
//! the daemon knowing, and unfinished work should survive a restart. So this polls for them.
use actix_web::web;
use slog::{error, info, warn};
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
    time::{interval, sleep},
};

use crate::{AppState, with_host};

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
pub async fn run(state: web::Data<AppState>) {
    if let Err(e) = with_host(&state, video::reset_interrupted_jobs).await {
        error!(state.log, "Could not resume interrupted conversions: {e}");
    }
    // Separate from conversions, which can take hours, and needed even with them turned off:
    // scaled video that was already cached still has to be trimmed. Started only now because
    // opening a host can migrate its database, which two connections can't do at once.
    actix_web::rt::spawn(evict_periodically(state.clone()));

    if !state.config.transcode.enabled {
        return;
    }
    if !ffmpeg_available(&state).await {
        warn!(state.log, "ffmpeg or ffprobe not found: videos will be published as uploaded, and only at their own resolution");
    }

    loop {
        match run_next_job(&state).await {
            Ok(true) => {}
            Ok(false) => sleep(POLL_INTERVAL).await,
            Err(e) => {
                error!(state.log, "Could not check for videos to convert: {e}");
                sleep(POLL_INTERVAL).await;
            }
        }
    }
}

async fn ffmpeg_available(state: &web::Data<AppState>) -> bool {
    let config = state.config.transcode.clone();
    web::block(move || transcode::available(&config)).await.unwrap_or(false)
}

async fn evict_periodically(state: web::Data<AppState>) {
    let mut ticks = interval(EVICT_INTERVAL);
    loop {
        ticks.tick().await;
        evict(&state).await;
    }
}

async fn evict(state: &web::Data<AppState>) {
    let max_bytes = state.config.transcode.cache_max_bytes;
    let result = with_host(state, move |host| Ok(transcode::evict_cache(host.data_dir(), max_bytes))).await;
    match result {
        Ok(0) => {}
        Ok(freed) => info!(state.log, "Freed {freed} bytes of cached video segments"),
        Err(e) => warn!(state.log, "Could not trim the video segment cache: {e}"),
    }
    match with_host(state, upload::sweep).await {
        Ok(0) => {}
        Ok(removed) => info!(state.log, "Removed {removed} abandoned uploads"),
        Err(e) => warn!(state.log, "Could not clean up abandoned uploads: {e}"),
    }
}

/// Converts the next waiting video. Returns whether there was one it could convert: with
/// transcoding off or ffmpeg missing, videos keep waiting, since neither says anything is
/// wrong with them.
pub async fn run_next_job(state: &web::Data<AppState>) -> Result<bool, crate::error::HttpError> {
    if !state.config.transcode.enabled || !with_host(state, video::has_pending_jobs).await? {
        return Ok(false);
    }
    if !ffmpeg_available(state).await {
        if !REPORTED_MISSING.swap(true, Ordering::Relaxed) {
            warn!(state.log, "ffmpeg or ffprobe not found: videos waiting to be converted will stay hidden until they're available");
        }
        return Ok(false);
    }
    REPORTED_MISSING.store(false, Ordering::Relaxed);

    let Some(job) = with_host(state, video::claim_next_job).await? else {
        return Ok(false);
    };
    info!(state.log, "Converting video {}", job.id);
    match convert(state, &job).await {
        Ok(plan) => info!(state.log, "Converted video {} ({plan:?})", job.id),
        Err(reason) => {
            error!(state.log, "Could not convert video {}: {reason}", job.id);
            let failed = job.clone();
            with_host(state, move |host| video::fail_job(host, &failed, &reason)).await?;
        }
    }
    Ok(true)
}

async fn convert(state: &web::Data<AppState>, job: &ConversionJob) -> Result<MasterPlan, String> {
    let config = state.config.transcode.clone();
    let output = RemoveOnDrop(job.output.clone());

    let (probe_config, input) = (config.clone(), job.input.clone());
    let source = web::block(move || transcode::probe(&probe_config, &input)).await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
    let plan = transcode::plan_master(&source);
    run_ffmpeg(&config.ffmpeg(), transcode::master_args(plan, &job.input, &job.output)).await?;

    // Inspected again, as the result is what's served.
    let (probe_config, converted) = (config, output.0.clone());
    let result = web::block(move || transcode::probe(&probe_config, &converted)).await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
    let done = job.clone();
    with_host(state, move |host| video::finish_job(host, &done, &result)).await.map_err(|e| e.to_string())?;
    Ok(plan)
}
