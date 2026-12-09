//! Suggestions, worked out on this computer from what the feeds you follow recommend.
use anyhow::Result;
use clap::Args;
use srv_core::watch::{
    self, follow,
    recommend::{Explorer, Recommendation, Recommender},
};
use std::{sync::Arc, time::{SystemTime, UNIX_EPOCH}};

use crate::{output, remote};

#[derive(Debug, Args)]
pub struct LimitArgs {
    /// How many to show at most
    #[arg(long, default_value_t = 12)]
    limit: usize,
}

#[derive(Debug, Args)]
pub struct NextArgs {
    /// The video's srv link: its feed URL, #, then the video's id
    link: String,
    #[command(flatten)]
    limit: LimitArgs,
}

fn followed() -> Result<Vec<String>> {
    Ok(follow::list(&watch::open_db()?)?.into_iter().map(|feed| feed.url).collect())
}

/// A different order every time.
fn seed() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64)
}

async fn print_videos(mut recommender: Recommender, limit: usize) {
    let mut found: Vec<Recommendation> = Vec::new();
    while found.len() < limit {
        let page = recommender.next_page().await;
        if page.is_empty() {
            break;
        }
        found.extend(page);
    }
    found.truncate(limit);
    if found.is_empty() {
        println!("Nothing to suggest yet. Follow feeds, or ask creators to link related feeds and videos.");
    }
    let rows: Vec<Vec<String>> = found
        .iter()
        .map(|r| {
            let link = r.post.link(&r.feed_url).map_or(String::new(), |link| link.to_string());
            vec![r.post.meta.title.clone(), r.feed.title.clone(), link]
        })
        .collect();
    print!("{}", output::table(&rows));
}

pub async fn home(LimitArgs { limit }: LimitArgs) -> Result<()> {
    print_videos(Recommender::home(followed()?, seed()), limit).await;
    Ok(())
}

pub async fn next(NextArgs { link, limit: LimitArgs { limit } }: NextArgs) -> Result<()> {
    let linked = remote::resolve(&link).await?;
    let recommender = Recommender::new(&linked.feed_url, Arc::new(linked.feed), &linked.post, followed()?, seed());
    print_videos(recommender, limit).await;
    Ok(())
}

pub async fn explore(LimitArgs { limit }: LimitArgs) -> Result<()> {
    let feeds = Explorer::new(followed()?).next_page(limit).await;
    if feeds.is_empty() {
        println!("Feeds that the ones you follow recommend show up here.");
    }
    let rows: Vec<Vec<String>> = feeds
        .iter()
        .map(|found| {
            let by = match found.recommended_by {
                1 => "recommended by 1 feed".to_string(),
                n => format!("recommended by {n} feeds"),
            };
            vec![found.feed.title.clone(), by, found.url.clone()]
        })
        .collect();
    print!("{}", output::table(&rows));
    Ok(())
}
