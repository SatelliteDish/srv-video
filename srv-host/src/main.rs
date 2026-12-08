//! Admin tool for the machine a host runs on. It works on the host's data directly, so it
//! doesn't need the server running (use it over ssh for an off-site host).
use anyhow::Result;
use clap::{Parser, Subcommand};
use srv_core::host::{Host, HostConfig};

mod account;
mod admin;
mod feed;
mod server;
mod video;

#[derive(Debug, Parser)]
#[command(version, about, long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: CliCommand,
}

#[derive(Debug, Subcommand)]
enum CliCommand {
    /// Show your account (its fingerprint is what `admin add` takes)
    Account,
    /// Manage who administers this host
    #[command(subcommand)]
    Admin(admin::AdminCommand),
    /// Manage feeds
    #[command(subcommand)]
    Feed(feed::FeedCommand),
    /// Run this host's server in the background
    #[command(subcommand)]
    Server(server::ServerCommand),
    /// Manage videos
    #[command(subcommand)]
    Video(video::VideoCommand),
}

fn main() -> Result<()> {
    let config = HostConfig::load(None)?;
    match Cli::parse().command {
        CliCommand::Account => account::show(),
        CliCommand::Admin(cmd) => admin::run(cmd),
        CliCommand::Feed(cmd) => feed::run(&Host::open(config)?, cmd),
        CliCommand::Server(cmd) => server::run(&config, cmd),
        CliCommand::Video(cmd) => video::run(&Host::open(config)?, cmd),
    }
}
