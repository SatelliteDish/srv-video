use anyhow::{Context as _, Result};
use clap::{Args, Subcommand};
use cli_table::{Cell as _, Table as _, format::Align, print_stdout};
use srv_core::{
    feed::VideoPost,
    watch::{self, FollowedFeed, follow},
};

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
            let mut picked = pick(following, args.feed_id, "feed")?;
            let feed_url = picked.url.clone();
            let videos = &picked.refresh().await?.videos;
            print_videos(&feed_url, videos)?;
            if let Some(VideosCommand::Play(play)) = args.command {
                play_video(videos, play.video_id)?;
            }
            Ok(())
        }
        Some(FollowingCommand::Remove(args)) => {
            let picked = pick(following, args.feed_id, "feed")?;
            follow::unfollow(&db, &picked.url)?;
            println!("Unfollowed {}", picked.state.title());
            Ok(())
        }
    }
}

fn pick<T>(items: Vec<T>, index: usize, what: &str) -> Result<T> {
    let count = items.len();
    items
        .into_iter()
        .nth(index)
        .with_context(|| format!("no {what} {index}; there are {count}"))
}

fn print_following(following: &[FollowedFeed]) -> Result<()> {
    let table = following
        .iter()
        .enumerate()
        .map(|(i, f)| {
            vec![
                i.cell(),
                f.state.title().cell().align(Align::Center),
                f.state.description().cell(),
                f.url.as_str().cell(),
            ]
        })
        .table();
    Ok(print_stdout(table)?)
}

fn print_videos(feed_url: &str, videos: &[VideoPost]) -> Result<()> {
    let table = videos
        .iter()
        .enumerate()
        .map(|(i, v)| {
            vec![
                i.cell(),
                v.meta.title.as_str().cell(),
                v.meta.description.as_deref().unwrap_or("").cell(),
                v.link(feed_url).map_or(String::new(), |link| link.to_string()).cell(),
            ]
        })
        .table();
    Ok(print_stdout(table)?)
}

fn play_video(videos: &[VideoPost], index: usize) -> Result<()> {
    let video = videos.get(index).with_context(|| format!("no video {index}"))?;
    crate::play::open_in_player(video)
}
