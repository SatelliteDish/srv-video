//! A video's details, and what viewers do on its host: ratings and comments.
use anyhow::{Context as _, Result};
use clap::{Args, Subcommand, ValueEnum};
use srv_core::api::social::{self, Comment, RatingSummary, Vote};
use std::fmt::Write as _;

use crate::{
    play,
    remote::{self, Linked, client_for},
};

#[derive(Debug, Args)]
pub struct LinkArgs {
    /// The video's srv link: its feed URL, #, then the video's id
    link: String,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum Rating {
    Like,
    Dislike,
    Clear,
}

impl From<Rating> for Option<Vote> {
    fn from(rating: Rating) -> Self {
        match rating {
            Rating::Like => Some(Vote::Like),
            Rating::Dislike => Some(Vote::Dislike),
            Rating::Clear => None,
        }
    }
}

#[derive(Debug, Args)]
pub struct RateArgs {
    /// The video's srv link: its feed URL, #, then the video's id
    link: String,
    rating: Rating,
}

#[derive(Debug, Subcommand)]
pub enum CommentsCommand {
    /// Show a video's comments and their ids
    List(LinkArgs),
    /// Post a comment, or a reply
    Add {
        /// The video's srv link: its feed URL, #, then the video's id
        link: String,
        text: String,
        /// The id of the comment to reply to
        #[arg(long)]
        reply_to: Option<String>,
    },
    /// Like or dislike a comment, or clear your rating
    Rate {
        /// The video's srv link: its feed URL, #, then the video's id
        link: String,
        id: String,
        rating: Rating,
    },
    /// Delete your own comment. A feed's owner can delete any on its videos
    Delete {
        /// The video's srv link: its feed URL, #, then the video's id
        link: String,
        id: String,
    },
}

fn rating_line(rating: &RatingSummary) -> String {
    let yours = match rating.mine {
        Some(Vote::Like) => ", you liked this",
        Some(Vote::Dislike) => ", you disliked this",
        None => "",
    };
    format!("{} likes, {} dislikes{yours}", rating.likes, rating.dislikes)
}

/// A rating, with this account's if there is one.
async fn fetch_rating(url: &str) -> Result<RatingSummary> {
    match remote::active_account()? {
        Some(_) => Ok(client_for(url)?.my_rating(url).await?),
        None => Ok(social::fetch_rating(url).await?),
    }
}

/// A video's comments, with this account's ratings if there is one.
async fn fetch_comments(url: &str) -> Result<Vec<Comment>> {
    match remote::active_account()? {
        Some(_) => Ok(client_for(url)?.my_comments(url).await?),
        None => Ok(social::fetch_comments(url).await?),
    }
}

pub async fn qualities(LinkArgs { link }: LinkArgs) -> Result<()> {
    let linked = remote::resolve(&link).await?;
    linked.ensure_watchable()?;
    for quality in play::offered(&linked.post).await {
        println!("{quality}");
    }
    Ok(())
}

pub async fn info(LinkArgs { link }: LinkArgs) -> Result<()> {
    let linked = remote::resolve(&link).await?;
    let (post, mut out) = (&linked.post, String::new());
    writeln!(out, "{}", post.meta.title)?;
    writeln!(out, "from {}", linked.feed.title)?;
    if let Some(description) = &post.meta.description {
        writeln!(out, "\n{description}\n")?;
    }
    if !post.meta.tags.is_empty() {
        writeln!(out, "Tags: {}", post.meta.tags.join(", "))?;
    }
    // Members-only details are for members, so what can't be read is simply left out.
    if let Some(Ok(views)) = match &post.views_url {
        Some(url) => Some(social::fetch_views(url).await),
        None => None,
    } {
        writeln!(out, "Views: {}", views.views)?;
    }
    if let Some(Ok(rating)) = match &post.rating_url {
        Some(url) => Some(fetch_rating(url).await),
        None => None,
    } {
        writeln!(out, "Rating: {}", rating_line(&rating))?;
    }
    let mut references: Vec<_> = post.meta.references.iter().collect();
    references.sort_by_key(|(title, _)| *title);
    for (title, urls) in references {
        writeln!(out, "{title}: {}", urls.join(", "))?;
    }
    if !post.meta.related.is_empty() {
        writeln!(out, "Related: {}", post.meta.related.join(", "))?;
    }
    if let Some(link) = post.link(&linked.feed_url) {
        writeln!(out, "Link: {link}")?;
    }
    print!("{out}");
    Ok(())
}

pub async fn rate(RateArgs { link, rating }: RateArgs) -> Result<()> {
    let linked = remote::resolve(&link).await?;
    let url = linked.post.rating_url.as_deref().context("this video's host doesn't take ratings")?;
    let summary = client_for(url)?.rate(url, linked.guid(), rating.into()).await?;
    println!("{}", rating_line(&summary));
    Ok(())
}

fn comments_url(linked: &Linked) -> Result<&str> {
    linked.post.comment_url.as_deref().context("this video's host doesn't take comments")
}

/// Top-level comments, each followed by its replies, which is the order hosts send them in.
fn render_comments(comments: &[Comment]) -> String {
    let mut out = String::new();
    for comment in comments {
        let indent = if comment.parent.is_some() { "    " } else { "" };
        let _ = writeln!(out, "{indent}[{}] {} ({})", comment.id, comment.name, rating_line(&comment.rating));
        for line in comment.body.lines() {
            let _ = writeln!(out, "{indent}  {line}");
        }
    }
    out
}

pub async fn comments(cmd: CommentsCommand) -> Result<()> {
    match cmd {
        CommentsCommand::List(LinkArgs { link }) => {
            let linked = remote::resolve(&link).await?;
            let comments = fetch_comments(comments_url(&linked)?).await?;
            if comments.is_empty() {
                println!("No comments yet");
            }
            print!("{}", render_comments(&comments));
        }
        CommentsCommand::Add { link, text, reply_to } => {
            let linked = remote::resolve(&link).await?;
            let url = comments_url(&linked)?;
            let comment = client_for(url)?.post_comment(url, linked.guid(), reply_to.as_deref(), &text).await?;
            println!("Posted comment {} as {}", comment.id, comment.name);
        }
        CommentsCommand::Rate { link, id, rating } => {
            let linked = remote::resolve(&link).await?;
            let summary = client_for(comments_url(&linked)?)?.rate_comment(&id, rating.into()).await?;
            println!("{}", rating_line(&summary));
        }
        CommentsCommand::Delete { link, id } => {
            let linked = remote::resolve(&link).await?;
            client_for(comments_url(&linked)?)?.delete_comment(&id).await?;
            println!("Deleted comment {id}");
        }
    }
    Ok(())
}
