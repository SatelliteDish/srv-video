//! Videos saved on this computer. Shared with the desktop app, so this mustn't clear unfinished
//! downloads the way the app does at startup: one of them could be the app's, still running.
use anyhow::{Context as _, Result, bail};
use clap::Subcommand;
use srv_core::{
    feed::VideoRef,
    watch::{self, downloads::{self, Download, Request}},
};
use std::io::Write as _;

use crate::{output, remote};

#[derive(Debug, Subcommand)]
pub enum DownloadsCommand {
    /// Download a video, always in its original quality
    Add {
        /// The video's srv link: its feed URL, #, then the video's id
        link: String,
        /// Download it again, even if it's already here
        #[arg(long)]
        force: bool,
    },
    /// List what's downloaded
    List,
    /// Open a download in the default player
    Play {
        /// Index from `srv-watch downloads list`
        index: usize,
    },
    /// Delete a download from this computer
    Remove {
        /// Index from `srv-watch downloads list`
        index: usize,
    },
    /// Show the folder downloads are saved in
    Folder,
}

fn pick(index: usize) -> Result<Download> {
    let saved = downloads::list(&watch::open_db()?)?;
    let count = saved.len();
    saved.into_iter().nth(index).with_context(|| format!("no download {index}; there are {count}"))
}

async fn add(link: String, force: bool) -> Result<()> {
    let linked = remote::resolve(&link).await?;
    linked.ensure_watchable()?;
    let id = downloads::id_for(&linked.feed_url, &linked.post);
    if !force && downloads::list(&watch::open_db()?)?.iter().any(|saved| saved.id == id) {
        println!("Already downloaded \"{}\" (use --force to download it again)", linked.post.meta.title);
        return Ok(());
    }

    let request = Request { feed_url: linked.feed_url, feed_title: linked.feed.title, post: linked.post };
    let mut shown = None;
    let progress = move |received: u64, total: Option<u64>| {
        let Some(percent) = total.filter(|total| *total > 0).map(|total| received * 100 / total) else { return };
        if shown != Some(percent) {
            shown = Some(percent);
            eprint!("\rDownloading {percent:>3}%");
            let _ = std::io::stderr().flush();
        }
    };
    // Finishing early drops the download, which removes what it wrote.
    let saved = tokio::select! {
        saved = downloads::download(request, progress) => saved,
        _ = tokio::signal::ctrl_c() => {
            eprintln!();
            bail!("cancelled");
        }
    };
    eprintln!();
    let saved = saved?;
    println!("Saved \"{}\" ({})", saved.meta.title, output::megabytes(saved.size));
    Ok(())
}

pub async fn run(cmd: DownloadsCommand) -> Result<()> {
    match cmd {
        DownloadsCommand::Add { link, force } => add(link, force).await?,
        DownloadsCommand::List => {
            let rows: Vec<Vec<String>> = downloads::list(&watch::open_db()?)?
                .into_iter()
                .enumerate()
                .map(|(i, saved)| {
                    let link = saved.guid.as_ref().map_or(String::new(), |guid| VideoRef::new(&saved.feed_url, guid).to_string());
                    vec![i.to_string(), saved.meta.title, saved.feed_title, output::megabytes(saved.size), link]
                })
                .collect();
            if rows.is_empty() {
                println!("Nothing downloaded yet");
            }
            print!("{}", output::table(&rows));
        }
        DownloadsCommand::Play { index } => {
            let saved = pick(index)?;
            if !saved.path.try_exists()? {
                bail!("{} is gone from this computer", saved.path.display());
            }
            open::that_detached(&saved.path)?;
        }
        DownloadsCommand::Remove { index } => {
            let saved = pick(index)?;
            downloads::remove(&watch::open_db()?, &saved.id)?;
            println!("Deleted \"{}\"", saved.meta.title);
        }
        DownloadsCommand::Folder => println!("{}", downloads::folder()?.display()),
    }
    Ok(())
}
