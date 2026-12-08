use anyhow::{Context as _, Result};
use clap::{Args, Subcommand};
use srv_core::{
    feed::VideoMetadata,
    host::{Host, video},
    protocol,
};
use std::{collections::HashMap, io::Write as _, path::PathBuf};

#[derive(Debug, Subcommand)]
pub enum VideoCommand {
    /// Publish a video to a feed
    Add(AddArgs),
    /// List a feed's videos
    List { feed: String },
    /// Delete a video
    Remove { id: String },
}

#[derive(Debug, Args)]
pub struct AddArgs {
    /// Slug of the feed to post to
    #[arg(short, long)]
    feed: String,
    /// The path to the video file (MP4, MOV, WebM or MKV)
    #[arg(short, long)]
    path: PathBuf,
    /// Title for the video
    #[arg(short, long)]
    title: String,
    /// The description for the video
    #[arg(short, long)]
    description: Option<String>,
    /// A tag, like a hashtag. Repeatable
    #[arg(long = "tag")]
    tags: Vec<String>,
    /// A PNG, JPEG or WebP image to use as the thumbnail
    #[arg(long)]
    thumbnail: Option<PathBuf>,
    /// A link mentioned in the video, as TITLE=URL. Repeatable
    #[arg(long = "reference", value_parser = parse_reference)]
    references: Vec<(String, String)>,
    /// An srv link to a related video (feed URL#video id). Repeatable
    #[arg(long)]
    related: Vec<String>,
}

fn parse_reference(s: &str) -> Result<(String, String), String> {
    s.split_once('=')
        .map(|(t, u)| (t.trim().to_string(), u.trim().to_string()))
        .ok_or_else(|| "expected TITLE=URL".into())
}

pub fn run(host: &Host, cmd: VideoCommand) -> Result<()> {
    match cmd {
        VideoCommand::Add(args) => add(host, args),
        VideoCommand::List { feed } => {
            for v in video::list(host, &feed)? {
                println!("{:<14} {:>8.1} MiB  {}", v.id, v.size as f64 / 1_048_576.0, v.meta.title);
            }
            Ok(())
        }
        VideoCommand::Remove { id } => {
            video::remove(host, &id)?;
            println!("Removed video {id}");
            Ok(())
        }
    }
}

fn add(host: &Host, args: AddArgs) -> Result<()> {
    let mut references: HashMap<String, Vec<String>> = HashMap::new();
    for (title, url) in args.references {
        references.entry(title).or_default().push(url);
    }
    let meta = VideoMetadata {
        title: args.title,
        description: args.description,
        tags: args.tags,
        references,
        related: args.related,
        thumbnail: None,
    };

    let video = video::publish_file(host, &args.feed, &args.path, meta, args.thumbnail.as_deref(), |done, total| {
        let percent = (done * 100).checked_div(total).unwrap_or(100);
        eprint!("\rUploading {percent:>3}%");
        let _ = std::io::stderr().flush();
    })
    .with_context(|| format!("could not publish {}", args.path.display()))?;
    eprintln!();
    println!("Published \"{}\" at {}", video.meta.title, protocol::stream_url(&host.config.public_url, &video.id));
    Ok(())
}
