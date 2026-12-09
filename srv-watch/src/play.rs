use anyhow::{Context as _, Result, bail};
use clap::Args;
use srv_core::{
    feed::{VideoPost, VideoRef},
    watch::fetch_feed,
};

#[derive(Debug, Args)]
pub struct PlayArgs {
    /// The video's srv link: its feed URL, #, then the video's id
    link: String,
    /// Print the address to stream it from, to hand to another program, instead of playing it
    #[arg(long)]
    print_url: bool,
}

pub async fn run(PlayArgs { link, print_url }: PlayArgs) -> Result<()> {
    let Ok(link) = VideoRef::parse(&link) else {
        bail!("\"{link}\" isn't an srv video link: it should be a feed URL, #, then the video's id");
    };
    let feed = fetch_feed(&link.feed_url).await?;
    let video = feed.video(&link.guid).with_context(|| format!("{} has no video \"{}\"", link.feed_url, link.guid))?;
    if print_url {
        println!("{}", stream_address(video)?);
        Ok(())
    } else {
        open_in_player(video)
    }
}

fn stream_address(video: &VideoPost) -> Result<&str> {
    Ok(video.src_set.first().context("video has no sources")?.url.as_str())
}

/// Opens a video in the default player.
pub fn open_in_player(video: &VideoPost) -> Result<()> {
    open::that_detached(stream_address(video)?)?;
    Ok(())
}
