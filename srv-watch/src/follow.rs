use anyhow::Result;
use clap::Args;
use srv_core::watch::{self, fetch_feed, follow};

#[derive(Debug, Args)]
pub struct FollowArgs {
    pub url: String,
}

pub async fn run(FollowArgs { url }: FollowArgs) -> Result<()> {
    let feed = fetch_feed(&url).await?;
    let followed = follow::follow(&watch::open_db()?, url, feed)?;
    println!("You are now following: {}", followed.state.title());
    Ok(())
}
