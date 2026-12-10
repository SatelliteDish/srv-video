use anyhow::{Context as _, Result, bail};
use clap::Args;
use srv_core::{
    api::social,
    feed::{Quality, VideoPost, find_quality, qualities},
    watch::fetch::fetch_resolutions,
};

use crate::remote;

#[derive(Debug, Args)]
pub struct PlayArgs {
    /// The video's srv link: its feed URL, #, then the video's id
    link: String,
    /// Which quality to play, like 720p (see `srv-watch qualities`). The original by default
    #[arg(long)]
    quality: Option<String>,
    /// Print the address to stream it from, to hand to another program, instead of playing it.
    /// This doesn't count as a view
    #[arg(long)]
    print_url: bool,
}

pub async fn run(PlayArgs { link, quality, print_url }: PlayArgs) -> Result<()> {
    let linked = remote::resolve(&link).await?;
    linked.ensure_watchable()?;
    if print_url {
        println!("{}", stream_address(&linked.post, quality.as_deref()).await?);
        Ok(())
    } else {
        open_in_player(&linked.post, quality.as_deref()).await
    }
}

/// Everything a post is offered in, asking its host what sizes it has.
pub async fn offered(post: &VideoPost) -> Vec<Quality> {
    let resolutions = match post.src_set.iter().find(|s| s.is_dynamic()) {
        // Without this the original is still there to watch.
        Some(dynamic) => fetch_resolutions(&dynamic.url).await.unwrap_or_default(),
        None => Vec::new(),
    };
    qualities(&post.src_set, &resolutions)
}

/// Where to stream a post from, in the quality asked for or else the original.
async fn stream_address(post: &VideoPost, quality: Option<&str>) -> Result<String> {
    let first = || post.src_set.first().context("video has no sources");
    let Some(wanted) = quality else { return Ok(first()?.url.clone()) };
    let offered = offered(post).await;
    match find_quality(&offered, wanted) {
        Some(quality) => Ok(quality.url.clone()),
        None => {
            let names: Vec<String> = offered.iter().map(ToString::to_string).collect();
            bail!("this video isn't offered in \"{wanted}\". It's offered in: {}", names.join(", "))
        }
    }
}

/// Opens a video in the default player, and counts the view.
pub async fn open_in_player(video: &VideoPost, quality: Option<&str>) -> Result<()> {
    let address = stream_address(video, quality).await?;
    // Feeds are untrusted, and this hands it to whatever's registered for that kind of address.
    anyhow::ensure!(srv_core::feed::reference::is_web_url(&address), "this video's address isn't a web address: {address}");
    open::that_detached(address)?;
    if let Some(url) = &video.views_url {
        // A view that doesn't get counted is no reason to stop anyone watching.
        let _ = social::record_view(url).await;
    }
    Ok(())
}
