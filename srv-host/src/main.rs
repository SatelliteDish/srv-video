//! Admin tool for the machine a host runs on. It works on the host's data directly, so it
//! doesn't need the server running. `remote` manages a host somewhere else, over its API.
use anyhow::Result;
use clap::{Parser, Subcommand};
use srv_core::host::{Host, HostConfig};

mod admin;
mod config;
mod feed;
mod remote;
mod server;
mod service;
mod video;

#[derive(Debug, Parser)]
#[command(version, about, long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: CliCommand,
}

#[derive(Debug, Subcommand)]
enum CliCommand {
    /// Show your account (its fingerprint is what `admin add` takes), or manage your accounts
    Account(srv_cli::AccountArgs),
    /// Manage who administers this host
    #[command(subcommand)]
    Admin(admin::AdminCommand),
    /// See or change this host's settings
    #[command(subcommand)]
    Config(config::ConfigCommand),
    /// Manage feeds
    #[command(subcommand)]
    Feed(feed::FeedCommand),
    /// Manage a host somewhere else, such as one on AWS
    Remote {
        /// The host's address
        #[arg(long)]
        host: String,
        #[command(subcommand)]
        command: remote::RemoteCommand,
    },
    /// Run this host's server in the background
    #[command(subcommand)]
    Server(server::ServerCommand),
    /// Manage videos
    #[command(subcommand)]
    Video(video::VideoCommand),
}

fn main() -> Result<()> {
    srv_cli::init();
    let config = || HostConfig::load(None);
    match Cli::parse().command {
        CliCommand::Account(args) => srv_cli::run_account(args),
        CliCommand::Admin(cmd) => admin::run(cmd),
        // Not through `config()`: it's how a broken setting gets fixed.
        CliCommand::Config(cmd) => config::run(cmd),
        CliCommand::Feed(cmd) => feed::run(&Host::open(config()?)?, cmd),
        CliCommand::Remote { host, command } => remote::run(&host, command),
        CliCommand::Server(cmd) => server::run(&config()?, cmd),
        CliCommand::Video(cmd) => video::run(&Host::open(config()?)?, cmd),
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
