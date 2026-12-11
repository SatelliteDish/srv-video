use anyhow::{Context as _, Result, bail};
use clap::{Args, Subcommand};
use srv_core::{
    feed::{VideoMetadata, VideoRef},
    host::{Host, video::{self, VideoStatus}},
    protocol,
};
use std::{collections::HashMap, io::Write as _, path::PathBuf};

#[derive(Debug, Subcommand)]
pub enum VideoCommand {
    /// Publish a video to a feed
    Add(AddArgs),
    /// List a feed's videos
    List { feed: String },
    /// Change a video's details. Only what you give changes
    Edit(EditArgs),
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

#[derive(Debug, Args)]
pub struct EditArgs {
    id: String,
    /// Title for the video
    #[arg(short, long)]
    title: Option<String>,
    /// The description for the video. Empty text removes it
    #[arg(short, long)]
    description: Option<String>,
    /// A tag, like a hashtag. Repeatable, and replaces the whole list
    #[arg(long = "tag", conflicts_with = "no_tags")]
    tags: Vec<String>,
    /// Remove all tags
    #[arg(long)]
    no_tags: bool,
    /// A link mentioned in the video, as TITLE=URL. Repeatable, and replaces the whole list
    #[arg(long = "reference", value_parser = parse_reference, conflicts_with = "no_references")]
    references: Vec<(String, String)>,
    /// Remove all references
    #[arg(long)]
    no_references: bool,
    /// An srv link to a related video (feed URL#video id). Repeatable, and replaces the whole list
    #[arg(long, conflicts_with = "no_related")]
    related: Vec<String>,
    /// Remove all related videos
    #[arg(long)]
    no_related: bool,
}

fn group_references(references: Vec<(String, String)>) -> HashMap<String, Vec<String>> {
    let mut grouped: HashMap<String, Vec<String>> = HashMap::new();
    for (title, url) in references {
        grouped.entry(title).or_default().push(url);
    }
    grouped
}

impl EditArgs {
    fn changes_nothing(&self) -> bool {
        self.title.is_none()
            && self.description.is_none()
            && self.tags.is_empty()
            && !self.no_tags
            && self.references.is_empty()
            && !self.no_references
            && self.related.is_empty()
            && !self.no_related
    }

    /// `meta` with these changes made.
    fn apply(self, mut meta: VideoMetadata) -> VideoMetadata {
        meta.title = self.title.unwrap_or(meta.title);
        if let Some(description) = self.description {
            meta.description = Some(description).filter(|d| !d.is_empty());
        }
        if self.no_tags {
            meta.tags.clear();
        } else if !self.tags.is_empty() {
            meta.tags = self.tags;
        }
        if self.no_references {
            meta.references.clear();
        } else if !self.references.is_empty() {
            meta.references = group_references(self.references);
        }
        if self.no_related {
            meta.related.clear();
        } else if !self.related.is_empty() {
            meta.related = self.related;
        }
        meta
    }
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
                let status = match v.status {
                    VideoStatus::Pending => "  [waiting to be converted]".to_string(),
                    VideoStatus::Processing => "  [converting]".to_string(),
                    VideoStatus::Ready => String::new(),
                    VideoStatus::Failed => format!("  [conversion failed: {}]", v.status_error.as_deref().unwrap_or("unknown error")),
                };
                let link = VideoRef::new(protocol::feed_url(&host.config.public_url, &feed), &v.id);
                println!("{:<14} {:>8.1} MiB  {}{status}  {link}", v.id, v.size as f64 / 1_048_576.0, v.meta.title);
            }
            Ok(())
        }
        VideoCommand::Edit(args) => {
            if args.changes_nothing() {
                bail!("nothing to change: see `srv-host video edit --help`");
            }
            let id = args.id.clone();
            let video = video::update_metadata(host, &id, args.apply(video::require(host, &id)?.meta))?;
            println!("Updated \"{}\"", video.meta.title);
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
    let references = group_references(args.references);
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
    let link = VideoRef::new(protocol::feed_url(&host.config.public_url, &video.feed), &video.id);
    if video.status == VideoStatus::Ready {
        println!("Published \"{}\" at {link}", video.meta.title);
    } else {
        println!("Stored \"{}\". It will be published at {link} once srv-daemon has converted it (the daemon needs to be running)", video.meta.title);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta() -> VideoMetadata {
        VideoMetadata {
            title: "Title".into(),
            thumbnail: Some("https://t".into()),
            description: Some("About".into()),
            tags: vec!["a".into(), "b".into()],
            references: HashMap::from([("Sources".to_string(), vec!["https://s".to_string()])]),
            related: vec!["https://x/f.xml#1".into()],
        }
    }

    fn args() -> EditArgs {
        EditArgs {
            id: "v".into(),
            title: None,
            description: None,
            tags: Vec::new(),
            no_tags: false,
            references: Vec::new(),
            no_references: false,
            related: Vec::new(),
            no_related: false,
        }
    }

    #[test]
    fn only_what_you_give_changes() {
        assert!(args().changes_nothing());
        let edit = EditArgs { title: Some("New".into()), ..args() };
        assert!(!edit.changes_nothing());
        assert_eq!(edit.apply(meta()), VideoMetadata { title: "New".into(), ..meta() });
    }

    #[test]
    fn lists_are_replaced_or_cleared() {
        let edited = EditArgs {
            description: Some(String::new()),
            tags: vec!["c".into()],
            references: vec![("Credits".into(), "https://1".into()), ("Credits".into(), "https://2".into())],
            ..args()
        }
        .apply(meta());
        assert_eq!(edited.description, None);
        assert_eq!(edited.tags, ["c"]);
        assert_eq!(edited.references, HashMap::from([("Credits".to_string(), vec!["https://1".to_string(), "https://2".to_string()])]));
        assert_eq!(edited.related, meta().related);

        let cleared = EditArgs { no_tags: true, no_references: true, no_related: true, ..args() }.apply(meta());
        assert!(cleared.tags.is_empty() && cleared.references.is_empty() && cleared.related.is_empty());
        assert_eq!(cleared.title, "Title");
    }
}
