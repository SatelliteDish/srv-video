use anyhow::Result;
use clap::{Parser, Subcommand};

mod follow;
mod following;
mod play;

#[derive(Debug, Parser)]
#[command(version, about, long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: CliCommand,
}

#[derive(Debug, Subcommand)]
enum CliCommand {
    /// Follow the feed at a URL
    Follow(follow::FollowArgs),
    /// List followed feeds, or act on one
    Following(following::FollowingArgs),
    /// Play the video at an srv link (feed URL#video id)
    Play(play::PlayArgs),
}

#[tokio::main]
async fn main() -> Result<()> {
    match Cli::parse().command {
        CliCommand::Follow(args) => follow::run(args).await,
        CliCommand::Following(args) => following::run(args).await,
        CliCommand::Play(args) => play::run(args).await,
    }
}
