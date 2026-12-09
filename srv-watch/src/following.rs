use anyhow::{Context as _, Result};
use clap::{Args, Subcommand};
use srv_core::{
    feed::VideoPost,
    watch::{self, FollowedFeed, follow},
};

use crate::{output, play, remote};

#[derive(Debug, Args)]
pub struct FollowingArgs {
    #[command(subcommand)]
    command: Option<FollowingCommand>,
}

#[derive(Debug, Subcommand)]
enum FollowingCommand {
    /// List a feed's videos, or play one
    Videos(VideosArgs),
    /// Unfollow a feed
    Remove(RemoveArgs),
}

#[derive(Debug, Args)]
struct VideosArgs {
    /// Index from `srv-watch following`
    feed_id: usize,
    #[command(subcommand)]
    command: Option<VideosCommand>,
}

#[derive(Debug, Subcommand)]
enum VideosCommand {
    /// Open a video in the default player
    Play(PlayArgs),
}

#[derive(Debug, Args)]
struct PlayArgs {
    /// Index from `srv-watch following videos <FEED_ID>`
    video_id: usize,
    /// Which quality to play, like 720p (see `srv-watch qualities`). The original by default
    #[arg(long)]
    quality: Option<String>,
}

#[derive(Debug, Args)]
struct RemoveArgs {
    /// Index from `srv-watch following`
    feed_id: usize,
}

pub async fn run(args: FollowingArgs) -> Result<()> {
    let db = watch::open_db()?;
    let following = follow::list(&db)?;

    match args.command {
        None => print_following(&following),
        Some(FollowingCommand::Videos(args)) => {
            let picked = pick(following, args.feed_id, "feed")?;
            let (feed, member) = remote::load(&picked.url).await?;
            print_videos(&picked.url, &feed.videos);
            if let Some(VideosCommand::Play(play)) = args.command {
                remote::ensure_watchable(&feed, member)?;
                let video = feed.videos.get(play.video_id).with_context(|| format!("no video {}", play.video_id))?;
                play::open_in_player(video, play.quality.as_deref()).await?;
            }
        }
        Some(FollowingCommand::Remove(args)) => {
            let picked = pick(following, args.feed_id, "feed")?;
            follow::unfollow(&db, &picked.url)?;
            println!("Unfollowed {}", picked.state.title());
        }
    }
    Ok(())
}

fn pick<T>(items: Vec<T>, index: usize, what: &str) -> Result<T> {
    let count = items.len();
    items
        .into_iter()
        .nth(index)
        .with_context(|| format!("no {what} {index}; there are {count}"))
}

fn print_following(following: &[FollowedFeed]) {
    if following.is_empty() {
        println!("You aren't following anything yet");
    }
    let rows: Vec<Vec<String>> = following
        .iter()
        .enumerate()
        .map(|(i, f)| vec![i.to_string(), f.state.title().to_string(), f.state.description().to_string(), f.url.clone()])
        .collect();
    print!("{}", output::table(&rows));
}

fn print_videos(feed_url: &str, videos: &[VideoPost]) {
    let rows: Vec<Vec<String>> = videos
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let link = v.link(feed_url).map_or(String::new(), |link| link.to_string());
            vec![i.to_string(), v.meta.title.clone(), v.meta.description.clone().unwrap_or_default(), link]
        })
        .collect();
    print!("{}", output::table(&rows));
}
