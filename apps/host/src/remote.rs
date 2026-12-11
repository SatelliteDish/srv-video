//! Managing a host somewhere else, over its API, as your account. A host with nowhere to log in to,
//! such as a serverless one, can only be managed this way or from the apps.
use anyhow::{Context as _, Result};
use clap::Subcommand;
use srv_core::{
    account::Account,
    api::ApiClient,
    feed::VideoMetadata,
    host::feed_store::FeedFields,
};
use std::{io::Write as _, path::PathBuf};

#[derive(Debug, Subcommand)]
pub enum RemoteCommand {
    /// Show whether the host is answering, and what your account can do there
    Status,
    /// List the feeds you can manage there
    Feeds,
    /// Create a feed owned by your account, which needs you to be an admin there
    CreateFeed {
        /// URL name for the feed: lowercase letters, digits and dashes
        slug: String,
        /// Title for the feed
        title: String,
    },
    /// List a feed's videos
    Videos { feed: String },
    /// Upload a video, carrying on by itself if the connection fails along the way
    Upload {
        /// Slug of the feed to post to
        feed: String,
        /// The video file (MP4, MOV, WebM or MKV)
        path: PathBuf,
        /// Title for the video
        title: String,
        /// The description for the video
        #[arg(short, long)]
        description: Option<String>,
    },
}

pub fn run(host: &str, command: RemoteCommand) -> Result<()> {
    let client = ApiClient::new(host, Account::load_or_create()?)?;
    tokio::runtime::Runtime::new()?.block_on(run_command(&client, command))
}

async fn run_command(client: &ApiClient, command: RemoteCommand) -> Result<()> {
    match command {
        RemoteCommand::Status => {
            let session = client.session().await.context("couldn't log in to the host")?;
            println!("{} is running", client.base_url());
            println!("Logged in as {}{}", session.fingerprint, if session.is_admin { ", an admin" } else { "" });
            // Only admins are told.
            if session.is_admin {
                println!("Version {}", client.health().await?.version);
            }
        }
        RemoteCommand::Feeds => {
            for feed in client.list_feeds().await? {
                println!("{}  {}  ({})", feed.slug, feed.fields.title, srv_core::protocol::feed_url(client.base_url(), &feed.slug));
            }
        }
        RemoteCommand::CreateFeed { slug, title } => {
            let fields = FeedFields { title, link: String::new(), description: String::new(), image: None, related: Vec::new() };
            let feed = client.create_feed(&slug, fields).await?;
            println!("Created {}", srv_core::protocol::feed_url(client.base_url(), &feed.slug));
        }
        RemoteCommand::Videos { feed } => {
            for video in client.list_videos(&feed).await? {
                let problem = video.status_error.map(|e| format!(": {e}")).unwrap_or_default();
                println!("{}  {:?}{problem}  {}", video.id, video.status, video.meta.title);
            }
        }
        RemoteCommand::Upload { feed, path, title, description } => {
            let meta = VideoMetadata { title, description, ..Default::default() };
            let video = client
                .upload(&feed, &path, &meta, None, |done, total| {
                    print!("\r{}% ", done * 100 / total.max(1));
                    let _ = std::io::stdout().flush();
                })
                .await?;
            println!("\nUploaded as {}. It'll be published once it's been converted, which `videos` shows.", video.id);
        }
    }
    Ok(())
}
