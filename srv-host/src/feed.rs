use anyhow::{Context as _, Result};
use clap::{Args, Subcommand};
use srv_core::{
    account::{self, Account},
    host::{Host, feed_store::{self, FeedFields}},
    protocol,
};

#[derive(Debug, Subcommand)]
pub enum FeedCommand {
    /// Create a feed owned by your account
    Create(CreateArgs),
    /// List this host's feeds
    List,
    /// Upload a PNG, JPEG or WebP file as a feed's picture (used instead of its image URL)
    Image {
        slug: String,
        /// The image file
        #[arg(required_unless_present = "remove")]
        file: Option<std::path::PathBuf>,
        /// Remove the uploaded picture instead, going back to the image URL (if any)
        #[arg(long, conflicts_with = "file")]
        remove: bool,
    },
    /// Delete a feed and all of its videos
    Remove { slug: String },
}

#[derive(Debug, Args)]
pub struct CreateArgs {
    /// URL name for the feed: lowercase letters, digits and dashes
    #[arg(short, long)]
    slug: String,
    /// Title for the feed
    #[arg(short, long)]
    title: String,
    /// The URL to the website corresponding to the feed
    #[arg(short, long, default_value = "")]
    link: String,
    /// Description of the feed
    #[arg(short, long, default_value = "")]
    description: String,
    /// Picture used to represent the feed (Optional)
    #[arg(short, long)]
    image: Option<String>,
}

pub fn run(host: &Host, cmd: FeedCommand) -> Result<()> {
    match cmd {
        FeedCommand::Create(args) => {
            let owner = Account::load_or_create()?;
            let fields = FeedFields {
                title: args.title,
                link: args.link,
                description: args.description,
                image: args.image,
            };
            let feed = feed_store::create(host, &args.slug, &owner.public_key(), fields)?;
            println!("Created feed \"{}\" at {}", feed.fields.title, protocol::feed_url(&host.config.public_url, &feed.slug));
        }
        FeedCommand::List => {
            for feed in feed_store::list(host)? {
                println!(
                    "{:<20} {:<30} owner {}  {}",
                    feed.slug,
                    feed.fields.title,
                    account::short_fingerprint(&feed.owner),
                    protocol::feed_url(&host.config.public_url, &feed.slug)
                );
            }
        }
        FeedCommand::Image { slug, file, remove } => {
            if remove {
                feed_store::remove_image(host, &slug)?;
                println!("Removed the uploaded picture for \"{slug}\"");
            } else if let Some(file) = file {
                let bytes = std::fs::read(&file).with_context(|| format!("could not read {}", file.display()))?;
                feed_store::set_image(host, &slug, &bytes)?;
                println!("Set the picture for \"{slug}\" ({})", protocol::feed_image_url(&host.config.public_url, &slug));
            }
        }
        FeedCommand::Remove { slug } => {
            feed_store::remove(host, &slug)?;
            println!("Removed feed \"{slug}\"");
        }
    }
    Ok(())
}
