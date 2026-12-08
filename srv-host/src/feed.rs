use anyhow::{Context as _, Result};
use clap::{Args, Subcommand};
use srv_core::{
    account::{self, Account},
    host::{
        Host,
        access::{self, Access, AccessEntry, Format, ListKind},
        feed_store::{self, FeedFields},
    },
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
    /// Who can see a feed: its mode and its block/allow lists
    #[command(subcommand)]
    Access(AccessCommand),
}

/// Public feeds use the block list; private and teaser feeds use the allow list. Both are kept
/// whatever the mode. Lists are of account fingerprints (`srv-host account` shows yours).
#[derive(Debug, Subcommand)]
pub enum AccessCommand {
    /// Show a feed's mode and lists
    Show { slug: String },
    /// Set who can see the feed: public (block list), private (allow list), or teaser (allow
    /// list for videos, with titles, descriptions and thumbnails public)
    Mode { slug: String, mode: Access },
    /// Add an account to a list, or update its note
    Add {
        slug: String,
        /// block or allow
        list: ListKind,
        fingerprint: String,
        #[arg(short, long, default_value = "")]
        note: String,
    },
    /// Remove an account from a list
    Remove { slug: String, list: ListKind, fingerprint: String },
    /// Add accounts from a .csv (fingerprint,note) or .json file
    Import {
        slug: String,
        list: ListKind,
        file: std::path::PathBuf,
        /// Replace the list with the file instead of adding to it
        #[arg(long)]
        replace: bool,
    },
    /// Write a list to a .csv or .json file
    Export { slug: String, list: ListKind, file: std::path::PathBuf },
}

fn print_list(title: &str, entries: &[AccessEntry], active: bool) {
    let state = if active { "" } else { " (not used in this mode)" };
    println!("{title}: {}{state}", entries.len());
    for e in entries {
        println!("  {}  {}", e.fingerprint, e.note);
    }
}

fn run_access(host: &Host, cmd: AccessCommand) -> Result<()> {
    match cmd {
        AccessCommand::Show { slug } => {
            let lists = access::lists(host, &slug)?;
            println!("Mode: {}", lists.access);
            let active = ListKind::for_access(lists.access);
            print_list("Blocked", &lists.block, active == ListKind::Block);
            print_list("Allowed", &lists.allow, active == ListKind::Allow);
        }
        AccessCommand::Mode { slug, mode } => {
            access::set_access(host, &slug, mode)?;
            println!("\"{slug}\" is now {mode}; it uses its {} list", ListKind::for_access(mode));
        }
        AccessCommand::Add { slug, list, fingerprint, note } => {
            access::add(host, &slug, list, AccessEntry { fingerprint, note })?;
            println!("Added to the {list} list of \"{slug}\"");
        }
        AccessCommand::Remove { slug, list, fingerprint } => {
            if access::remove(host, &slug, list, &fingerprint)? {
                println!("Removed from the {list} list of \"{slug}\"");
            } else {
                println!("That account wasn't on the {list} list of \"{slug}\"");
            }
        }
        AccessCommand::Import { slug, list, file, replace } => {
            let bytes = std::fs::read(&file).with_context(|| format!("could not read {}", file.display()))?;
            let incoming = access::parse_entries(&bytes, Format::from_path(&file)?)?;
            let count = incoming.len();
            let existing = if replace { Vec::new() } else { access::list(host, &slug, list)? };
            let (merged, added) = access::merge(&existing, incoming);
            access::replace(host, &slug, list, merged)?;
            println!("Read {count} accounts; {added} new. The {list} list of \"{slug}\" now has {}.", access::list(host, &slug, list)?.len());
        }
        AccessCommand::Export { slug, list, file } => {
            let entries = access::list(host, &slug, list)?;
            std::fs::write(&file, access::export_entries(&entries, Format::from_path(&file)?)?)
                .with_context(|| format!("could not write {}", file.display()))?;
            println!("Wrote {} accounts to {}", entries.len(), file.display());
        }
    }
    Ok(())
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
    /// URL of another srv feed to recommend. Repeatable
    #[arg(long)]
    related: Vec<String>,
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
                related: args.related,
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
        FeedCommand::Access(cmd) => run_access(host, cmd)?,
    }
    Ok(())
}
