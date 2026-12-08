use anyhow::Result;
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
        FeedCommand::Remove { slug } => {
            feed_store::remove(host, &slug)?;
            println!("Removed feed \"{slug}\"");
        }
    }
    Ok(())
}
