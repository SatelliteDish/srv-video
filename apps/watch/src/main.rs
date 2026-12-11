//! The viewer's command line. Only `transfer` asks anything, and not with `--yes`, so it can all be scripted. Lists are plain,
//! aligned text with links in the last column.
use anyhow::Result;
use clap::{Parser, Subcommand};

mod discover;
mod downloads;
mod follow;
mod following;
mod output;
mod play;
mod remote;
mod transfer;
mod video;

#[derive(Debug, Parser)]
#[command(version, about, long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: CliCommand,
}

#[derive(Debug, Subcommand)]
enum CliCommand {
    /// Show your account, or manage your accounts. Only needed for commenting, rating and members-only feeds
    Account(srv_cli::AccountArgs),
    /// Follow the feed at a URL
    Follow(follow::FollowArgs),
    /// List followed feeds, or act on one
    Following(following::FollowingArgs),
    /// Play the video at an srv link (feed URL#video id)
    Play(play::PlayArgs),
    /// List the qualities a video is offered in
    Qualities(video::LinkArgs),
    /// Show a video's details, views and rating
    Info(video::LinkArgs),
    /// Like or dislike a video, or clear your rating
    Rate(video::RateArgs),
    /// Read, post, rate and delete a video's comments
    #[command(subcommand)]
    Comments(video::CommentsCommand),
    /// Save videos to this computer and watch them offline
    #[command(subcommand)]
    Downloads(downloads::DownloadsCommand),
    /// Suggested videos, from the feeds you follow
    Home(discover::LimitArgs),
    /// What to watch after a video
    Next(discover::NextArgs),
    /// Suggested feeds, from the ones you follow
    Explore(discover::LimitArgs),
    /// Send the feeds you follow, and more if you like, to your phone or another computer
    #[command(subcommand)]
    Transfer(transfer::TransferCommand),
}

#[tokio::main]
async fn main() -> Result<()> {
    srv_cli::init();
    match Cli::parse().command {
        CliCommand::Account(args) => srv_cli::run_account(args),
        CliCommand::Follow(args) => follow::run(args).await,
        CliCommand::Following(args) => following::run(args).await,
        CliCommand::Play(args) => play::run(args).await,
        CliCommand::Qualities(args) => video::qualities(args).await,
        CliCommand::Info(args) => video::info(args).await,
        CliCommand::Rate(args) => video::rate(args).await,
        CliCommand::Comments(cmd) => video::comments(cmd).await,
        CliCommand::Downloads(cmd) => downloads::run(cmd).await,
        CliCommand::Home(args) => discover::home(args).await,
        CliCommand::Next(args) => discover::next(args).await,
        CliCommand::Explore(args) => discover::explore(args).await,
        CliCommand::Transfer(cmd) => transfer::run(cmd).await,
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory as _;

    #[test]
    fn the_command_line_is_well_formed() {
        super::Cli::command().debug_assert();
    }
}
