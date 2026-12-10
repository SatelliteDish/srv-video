use anyhow::Result;
use clap::Args;
use srv_core::{
    feed::reference::feed_url_of,
    watch::{self, follow},
};

use crate::remote;

#[derive(Debug, Args)]
pub struct FollowArgs {
    /// The feed's URL, or a link to one of its videos
    pub url: String,
}

pub async fn run(FollowArgs { url }: FollowArgs) -> Result<()> {
    let url = feed_url_of(&url);
    let (feed, _) = remote::load(&url).await?;
    let followed = follow::follow(&watch::open_db()?, url, feed)?;
    println!("You are now following: {}", followed.state.title());
    Ok(())
}
