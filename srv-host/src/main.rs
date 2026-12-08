use anyhow::{Result, bail};
use clap::{Args, Parser, Subcommand};
use srv_core::{
    account::Account,
    feed::{Feed, VideoMetadata},
    host::{HostConfig, feed_store, video},
};
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(version, about, long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: CliCommand,
}

#[derive(Debug, Subcommand)]
enum CliCommand {
    #[command(subcommand)]
    Video(VideoCommand),
    #[command(subcommand)]
    Feed(FeedCommand),
}

#[derive(Debug, Subcommand)]
enum FeedCommand {
    Create(CreateFeedArgs),
}

#[derive(Debug, Args)]
struct CreateFeedArgs {
    /// Title for the feed
    #[arg(short, long)]
    title: String,
    /// The URL to the website corresponding to the feed
    #[arg(short, long)]
    link: String,
    /// Description of the feed
    #[arg(short, long)]
    description: String,
    /// Picture used to represent the feed (Optional)
    #[arg(short, long)]
    image: Option<String>,
    /// Replace an existing feed, dropping all of its videos
    #[arg(long)]
    force: bool,
}

#[derive(Debug, Subcommand)]
enum VideoCommand {
    Add(VideoAddArgs),
}

#[derive(Debug, Args)]
struct VideoAddArgs {
    /// Title for the video
    #[arg(short, long)]
    title: String,
    /// The path to the video file
    #[arg(short, long)]
    path: PathBuf,
    /// The description for the video (Optional)
    #[arg(short, long)]
    description: Option<String>,
}

fn main() -> Result<()> {
    let config = HostConfig::load(None)?;
    match Cli::parse().command {
        CliCommand::Feed(FeedCommand::Create(args)) => create_feed(&config, args),
        CliCommand::Video(VideoCommand::Add(args)) => add_video(&config, args),
    }
}

fn create_feed(config: &HostConfig, args: CreateFeedArgs) -> Result<()> {
    if feed_store::exists(config)? && !args.force {
        bail!(
            "a feed already exists at {}; pass --force to replace it",
            feed_store::path(config)?.display()
        );
    }
    // TODO: persist the account so the feed keeps the same owner key.
    let owner = Account::new()?.public_key();
    let feed = Feed {
        link: args.link,
        description: args.description,
        image: args.image,
        ..Feed::new(args.title, owner)
    };
    feed_store::save(config, feed)?;
    println!("Created feed at {}", feed_store::path(config)?.display());
    Ok(())
}

fn add_video(config: &HostConfig, args: VideoAddArgs) -> Result<()> {
    let meta = VideoMetadata {
        title: args.title,
        description: args.description,
        ..Default::default()
    };
    let post = video::add_video(config, &args.path, meta)?;
    println!("Published \"{}\" at {}", post.meta.title, post.src_set[0].url);
    Ok(())
}
