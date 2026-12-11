//! Converts uploads in the background, one at a time.
//!
//! Jobs live in the database rather than in memory: `srv-host` adds videos directly, without
//! the daemon knowing, and unfinished work should survive a restart. So this polls for them.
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

use crate::{Engine, conversion, with_host};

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

/// What one run of ffmpeg is allowed.
#[derive(Debug, Clone, Copy)]
pub struct FfmpegLimits {
    pub time: Duration,
    pub memory_mib: u64,
}

/// Runs ffmpeg to completion, stopping it if this future is dropped or it goes past `limits`.
pub async fn run_ffmpeg(ffmpeg: &Path, args: Vec<OsString>, limits: FfmpegLimits) -> Result<(), String> {
    let mut command = Command::new(ffmpeg);
    command.env_clear().envs(std::env::vars_os().filter(|(name, _)| !srv_core::host::transcode::is_secret_name(name)));
    command.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).kill_on_drop(true);
    #[cfg(unix)]
    {
        let bytes = limits.memory_mib.saturating_mul(1024 * 1024);
        // SAFETY: only makes a system call, which is all that's safe between fork and exec. Not every
        // system can enforce this, which isn't a reason not to convert a video.
        unsafe {
            command.pre_exec(move || {
                let limit = libc::rlimit { rlim_cur: bytes as libc::rlim_t, rlim_max: bytes as libc::rlim_t };
                libc::setrlimit(libc::RLIMIT_AS, &limit);
                Ok(())
            });
        }
    }
    let output = tokio::time::timeout(limits.time, command.output())
        .await
        .map_err(|_| format!("ffmpeg was stopped after {}s, the most it's allowed", limits.time.as_secs()))?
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
    let _output = RemoveOnDrop(job.output.clone());
    let remote = state.config.s3.is_some();
    // A copy for ffmpeg, if the upload's kept elsewhere.
    let _input = remote.then(|| RemoveOnDrop(job.input.clone()));
    let fetching = job.clone();
    with_host(state, move |host| video::fetch_job_input(host, &fetching)).await.map_err(|e| e.to_string())?;

    let (plan, result) = conversion::convert_master(&config, &job.input, &job.output).await?;
    if remote {
        let engine = state.clone();
        let scratch = job.output.parent().expect("output is in a folder").to_path_buf();
        conversion::make_all_segments(&config, &job.id, &job.output, &result, &scratch, |key, path| {
            let engine = engine.clone();
            Box::pin(async move {
                with_host(&engine, move |host| host.blobs.put_file(&key, &path, transcode::SEGMENT_MIME)).await.map_err(|e| e.to_string())
            })
        })
        .await?;
    }
    let done = job.clone();
    with_host(state, move |host| video::finish_job(host, &done, &result)).await.map_err(|e| e.to_string())?;
    Ok(plan)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn limits(secs: u64) -> FfmpegLimits {
        FfmpegLimits { time: Duration::from_secs(secs), memory_mib: 1024 }
    }

    fn shell(script: &str) -> Vec<OsString> {
        vec!["-c".into(), script.into()]
    }

    #[tokio::test]
    async fn runaway_runs_get_stopped() {
        let started = std::time::Instant::now();
        let result = run_ffmpeg(Path::new("/bin/sh"), shell("sleep 30"), limits(1)).await;
        assert!(result.unwrap_err().contains("stopped after 1s"));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    // macOS accepts the limit without applying it, as ARCHITECTURE.md's known gaps say.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn memory_is_limited() {
        let result = run_ffmpeg(Path::new("/bin/sh"), shell("ulimit -v"), limits(5)).await;
        assert!(result.is_ok(), "{result:?}");
        let script = "[ \"$(ulimit -v)\" = 1048576 ] || { echo the limit is $(ulimit -v) >&2; exit 1; }";
        let result = run_ffmpeg(Path::new("/bin/sh"), shell(script), limits(5)).await;
        assert!(result.is_ok(), "{result:?}");
    }

    #[tokio::test]
    async fn failures_say_why() {
        let result = run_ffmpeg(Path::new("/bin/sh"), shell("echo nope >&2; exit 3"), limits(5)).await;
        assert!(result.unwrap_err().contains("nope"));
    }
}
