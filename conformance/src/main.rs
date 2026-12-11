//! Checks that a host really speaks the srv API, from outside, over HTTP. Any host can be tested,
//! whatever it's built on, as this is what "the same API" means.
use anyhow::{Context as _, Result, bail, ensure};
use clap::Parser;
use futures_util::FutureExt as _;
use reqwest::Url;
use srv_core::account::Account;
use std::{
    collections::HashMap,
    fmt,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{sync::Semaphore, task::JoinSet};

mod clips;
mod daemon;
mod harness;
mod scenarios;
mod subject;

use harness::{Ctx, Host, account, fake_mp4};
use scenarios::{Layer, Needs, Outcome, Run};
use subject::Subject;

/// How long one scenario may take, as a hung host shouldn't hang the suite.
const SCENARIO_TIMEOUT: Duration = Duration::from_secs(300);

/// Checks that a host follows the srv spec. Give it a feed's address to check what viewers see, or a
/// host you're an admin of to check everything.
#[derive(Parser)]
struct Args {
    /// The address of a public feed with a video in it. Checks the feed layer, and accounts too if
    /// given --members-feed, unless --layer says otherwise.
    #[arg(long, conflicts_with_all = ["host", "daemon"])]
    feed: Option<Url>,
    /// The address of a private or teaser feed on the same host as --feed.
    #[arg(long, requires = "feed", requires = "member_key")]
    members_feed: Option<Url>,
    /// File holding the private key (PEM) of an account on --members-feed's list.
    #[arg(long, requires = "members_feed")]
    member_key: Option<PathBuf>,
    /// Which layers to check. Can be repeated. With --feed, checking interaction leaves a comment and
    /// a rating on the newest video, then removes them, and counts a view.
    #[arg(long = "layer", value_enum)]
    layers: Vec<Layer>,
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

    if let Some(feed) = &args.feed {
        return check_feed(feed, &args, http).await;
    }

    let (base, admin, mut spawned) = match (&args.host, &args.admin_key) {
        (Some(base), Some(key)) => {
            (base.clone(), read_key(key)?, None)
        }
        (None, _) if args.daemon => {
            let admin = account("Conformance").await?;
            let daemon = daemon::Daemon::start(args.daemon_bin.as_deref(), &args.under, args.https, &admin, transcoding, &http).await?;
            (daemon.base.clone(), admin, Some(daemon))
        }
        _ => bail!("say what to test, with --feed, --daemon, or --host and --admin-key"),
    };

    let clip = match &args.clip {
        Some(path) => std::fs::read(path).with_context(|| format!("couldn't read {}", path.display()))?,
        None if transcoding => clips::h264()?,
        None => fake_mp4(),
    };
    let host = Arc::new(Host { base, admin: Some(admin), transcoding, clip, http, large_upload_mib: args.large_upload_mib, signed_media: args.signed_media });
    if let Some(daemon) = &spawned {
        daemon.check_build(&host).await?;
    }
    let layers = if args.layers.is_empty() { Layer::ALL.to_vec() } else { args.layers.clone() };
    let setup = Ctx::new(host.clone());
    let subject = match layers.iter().any(|layer| *layer != Layer::Management) {
        true => Subject::published(&setup).await.context("couldn't publish the videos to check"),
        false => Err(anyhow::anyhow!("nothing needs one")),
    };
    // Those that don't need it can still be checked, so this only counts as a failure of the rest.
    let failed = run_all(&host, subject.map(Arc::new), &layers, &args).await;
    setup.clean_up().await;
    let failed = failed?;

    if let Some(daemon) = &mut spawned {
        daemon.check_shuts_down(&host).await?;
    }
    ensure!(failed == 0, "{failed} failed");
    Ok(())
}

fn read_key(path: &Path) -> Result<Account> {
    let pem = std::fs::read_to_string(path).with_context(|| format!("couldn't read {}", path.display()))?;
    Ok(Account::import_private_key(&pem)?)
}

/// Checks a host from outside, knowing only what a viewer would.
async fn check_feed(feed: &Url, args: &Args, http: reqwest::Client) -> Result<()> {
    let base = subject::base_of(feed);
    let members = match (&args.members_feed, &args.member_key) {
        (Some(url), Some(key)) => {
            ensure!(subject::base_of(url) == base, "--members-feed has to be on the same host as --feed");
            Some((url.to_string(), read_key(key)?))
        }
        _ => None,
    };
    let layers = match args.layers.as_slice() {
        [] if members.is_some() => vec![Layer::Feed, Layer::Accounts],
        [] => vec![Layer::Feed],
        chosen => chosen.to_vec(),
    };
    ensure!(!layers.contains(&Layer::Management), "checking management needs --host and --admin-key");

    let host = Arc::new(Host { base, admin: None, transcoding: false, clip: Vec::new(), http, large_upload_mib: None, signed_media: false });
    let subject = Arc::new(Subject::new(host.clone(), feed.to_string(), members).await?);
    let failed = run_all(&host, Ok(subject), &layers, args).await?;
    ensure!(failed == 0, "{failed} failed");
    Ok(())
}

/// Runs every scenario that applies, returning how many failed. `subject` is for those that only view.
async fn run_all(host: &Arc<Host>, subject: Result<Arc<Subject>>, layers: &[Layer], args: &Args) -> Result<usize> {
    let applies = |needs: Needs| match needs {
        Needs::Anything => true,
        Needs::Transcoding => host.transcoding,
        Needs::NoTranscoding => !host.transcoding,
        Needs::LargeUpload => host.large_upload_mib.is_some(),
    };
    let chosen: Vec<_> = scenarios::all()
        .into_iter()
        .filter(|s| layers.contains(&s.layer) && applies(s.needs) && args.filter.as_ref().is_none_or(|f| s.name.contains(f.as_str())))
        .collect();
    ensure!(!chosen.is_empty(), "no scenarios to run");
    let total = chosen.len();
    let subject = subject.map_err(|e| format!("{e:#}"));

    let slots = Arc::new(Semaphore::new(args.jobs.max(1)));
    let mut running = JoinSet::new();
    let started = Instant::now();
    for scenario in chosen {
        let (host, slots, subject) = (host.clone(), slots.clone(), subject.clone());
        running.spawn(async move {
            let _slot = slots.acquire().await;
            let ctx = Arc::new(Ctx::new(host));
            let started = Instant::now();
            let work = match (scenario.run, subject) {
                (Run::Managing(run), _) => {
                    let run = run(ctx.clone());
                    async move { run.await.map(|()| Outcome::Checked) }.boxed()
                }
                (Run::Viewing(run), Ok(subject)) => run(subject),
                (Run::Viewing(_), Err(e)) => async move { Err(anyhow::anyhow!(e)) }.boxed(),
            };
            // Its own task, so a panic only fails this one, and tidying up still happens.
            let attempt = tokio::spawn(tokio::time::timeout(SCENARIO_TIMEOUT, work)).await;
            ctx.clean_up().await;
            let outcome = match attempt {
                Ok(Ok(outcome)) => outcome,
                Ok(Err(_)) => Err(anyhow::anyhow!("timed out after {SCENARIO_TIMEOUT:?}")),
                Err(e) => Err(anyhow::anyhow!("panicked: {e}")),
            };
            (scenario, started.elapsed(), outcome)
        });
    }

    let mut tallies: HashMap<Layer, Tally> = HashMap::new();
    while let Some(result) = running.join_next().await {
        let (scenario, took, outcome) = result?;
        let (name, secs) = (scenario.name, took.as_secs_f32());
        let tally = tallies.entry(scenario.layer).or_default();
        match outcome {
            Ok(Outcome::Checked) => {
                tally.passed += 1;
                println!("ok    {name} ({secs:.1}s)");
            }
            Ok(Outcome::NotOffered(missing)) => {
                tally.not_offered += 1;
                println!("--    {name}: {missing}");
            }
            Err(e) => {
                tally.failed += 1;
                println!("FAIL  {name} ({secs:.1}s)\n      {e:#}");
            }
        }
    }

    println!();
    for layer in Layer::ALL {
        if let Some(tally) = tallies.get(&layer) {
            println!("{:<12}{tally}", layer.name());
        }
    }
    let sum = |count: fn(&Tally) -> usize| tallies.values().map(count).sum::<usize>();
    let failed = sum(|t| t.failed);
    println!("\n{} of {} passed in {:.1}s", sum(|t| t.passed), total - sum(|t| t.not_offered), started.elapsed().as_secs_f32());
    Ok(failed)
}

/// How one layer did.
#[derive(Default)]
struct Tally {
    passed: usize,
    failed: usize,
    not_offered: usize,
}

impl fmt::Display for Tally {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self { failed: 0, passed: 0, .. } => return f.write_str("not offered"),
            Self { failed: 0, passed, .. } => write!(f, "passed ({passed} checks)")?,
            Self { failed, .. } => write!(f, "FAILED ({failed} of {} checks)", self.passed + failed)?,
        }
        match self.not_offered {
            0 => Ok(()),
            n => write!(f, ", {n} not offered"),
        }
    }
}
