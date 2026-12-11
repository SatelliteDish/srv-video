//! Checks that a host really speaks the srv API, from outside, over HTTP. Any host can be tested,
//! whatever it's built on, as this is what "the same API" means.
use anyhow::{Context as _, Result, bail, ensure};
use clap::Parser;
use reqwest::Url;
use srv_core::account::Account;
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{sync::Semaphore, task::JoinSet};

mod clips;
mod daemon;
mod harness;
mod scenarios;

use harness::{Ctx, Host, account, fake_mp4};
use scenarios::Needs;

/// How long one scenario may take, as a hung host shouldn't hang the suite.
const SCENARIO_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Parser)]
struct Args {
    /// The host to test, including any path it's mounted under. Needs --admin-key.
    #[arg(long, requires = "admin_key", conflicts_with = "daemon")]
    host: Option<Url>,
    /// File holding the private key (PEM) of an admin on --host.
    #[arg(long)]
    admin_key: Option<PathBuf>,
    /// Test a new srv-daemon with temporary data.
    #[arg(long)]
    daemon: bool,
    /// Which program --daemon starts. Defaults to the srv-daemon built next to this one.
    #[arg(long, requires = "daemon")]
    daemon_bin: Option<PathBuf>,
    /// Have --daemon speak HTTPS, using the certificate and key in SRV_SERVER__TLS__*.
    #[arg(long, requires = "daemon")]
    https: bool,
    /// The path --daemon's program has the host under, such as /video.
    #[arg(long, requires = "daemon", default_value = "")]
    under: String,
    /// The host has transcoding turned off.
    #[arg(long)]
    no_transcoding: bool,
    /// The video to upload: H.264 and AAC, 8 seconds, 720p. Made with ffmpeg by default.
    #[arg(long)]
    clip: Option<PathBuf>,
    /// Also upload and download a video this size, to check it isn't held in memory. Hosts have
    /// to accept it, and need --no-transcoding, as the video isn't a real one.
    #[arg(long, requires = "no_transcoding")]
    large_upload_mib: Option<u64>,
    /// The host sends clients straight to where its video is kept, with signed links. Those last
    /// a while, so removing someone from a list can't stop what they've already been given.
    #[arg(long)]
    signed_media: bool,
    /// Only run scenarios with this in their name.
    #[arg(long)]
    filter: Option<String>,
    /// How many scenarios to run at once.
    #[arg(long, default_value_t = 4)]
    jobs: usize,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    let transcoding = !args.no_transcoding;
    let http = reqwest::Client::new();

    let (base, admin, mut spawned) = match (&args.host, &args.admin_key) {
        (Some(base), Some(key)) => {
            let pem = std::fs::read_to_string(key).with_context(|| format!("couldn't read {}", key.display()))?;
            (base.clone(), Account::import_private_key(&pem)?, None)
        }
        (None, _) if args.daemon => {
            let admin = account("Conformance").await?;
            let daemon = daemon::Daemon::start(args.daemon_bin.as_deref(), &args.under, args.https, &admin, transcoding, &http).await?;
            (daemon.base.clone(), admin, Some(daemon))
        }
        _ => bail!("say what to test, with --daemon or --host and --admin-key"),
    };

    let clip = match &args.clip {
        Some(path) => std::fs::read(path).with_context(|| format!("couldn't read {}", path.display()))?,
        None if transcoding => clips::h264()?,
        None => fake_mp4(),
    };
    let host = Arc::new(Host { base, admin, transcoding, clip, http, large_upload_mib: args.large_upload_mib, signed_media: args.signed_media });
    if let Some(daemon) = &spawned {
        daemon.check_build(&host).await?;
    }
    let failed = run_all(&host, &args).await?;

    if let Some(daemon) = &mut spawned {
        daemon.check_shuts_down(&host).await?;
    }
    ensure!(failed == 0, "{failed} failed");
    Ok(())
}

/// Runs every scenario that applies, returning how many failed.
async fn run_all(host: &Arc<Host>, args: &Args) -> Result<usize> {
    let applies = |needs: Needs| match needs {
        Needs::Anything => true,
        Needs::Transcoding => host.transcoding,
        Needs::NoTranscoding => !host.transcoding,
        Needs::LargeUpload => host.large_upload_mib.is_some(),
    };
    let chosen: Vec<_> = scenarios::all()
        .into_iter()
        .filter(|s| applies(s.needs) && args.filter.as_ref().is_none_or(|f| s.name.contains(f.as_str())))
        .collect();
    ensure!(!chosen.is_empty(), "no scenarios to run");
    let total = chosen.len();

    let slots = Arc::new(Semaphore::new(args.jobs.max(1)));
    let mut running = JoinSet::new();
    let started = Instant::now();
    for scenario in chosen {
        let (host, slots) = (host.clone(), slots.clone());
        running.spawn(async move {
            let _slot = slots.acquire().await;
            let ctx = Arc::new(Ctx::new(host));
            let started = Instant::now();
            // Its own task, so a panic only fails this one, and tidying up still happens.
            let attempt = tokio::spawn(tokio::time::timeout(SCENARIO_TIMEOUT, (scenario.run)(ctx.clone()))).await;
            ctx.clean_up().await;
            let outcome = match attempt {
                Ok(Ok(outcome)) => outcome,
                Ok(Err(_)) => Err(anyhow::anyhow!("timed out after {SCENARIO_TIMEOUT:?}")),
                Err(e) => Err(anyhow::anyhow!("panicked: {e}")),
            };
            (scenario.name, started.elapsed(), outcome)
        });
    }

    let mut failed = 0;
    while let Some(result) = running.join_next().await {
        let (name, took, outcome) = result?;
        match outcome {
            Ok(()) => println!("ok    {name} ({:.1}s)", took.as_secs_f32()),
            Err(e) => {
                failed += 1;
                println!("FAIL  {name} ({:.1}s)\n      {e:#}", took.as_secs_f32());
            }
        }
    }
    println!("\n{} of {total} passed in {:.1}s", total - failed, started.elapsed().as_secs_f32());
    Ok(failed)
}
