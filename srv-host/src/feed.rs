use anyhow::{Context as _, Result, bail};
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
    /// Change a feed's details. Only what you give changes
    Edit(EditArgs),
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

#[derive(Debug, Args)]
pub struct EditArgs {
    slug: String,
    /// Title for the feed
    #[arg(short, long)]
    title: Option<String>,
    /// Description of the feed. Empty text removes it
    #[arg(short, long)]
    description: Option<String>,
    /// The URL to the website corresponding to the feed. Empty text removes it
    #[arg(short, long)]
    link: Option<String>,
    /// URL of a picture hosted elsewhere. Empty text removes it. To upload one, see `feed image`
    #[arg(long)]
    image_url: Option<String>,
    /// URL of another srv feed to recommend. Repeatable, and replaces the whole list
    #[arg(long, conflicts_with = "no_related")]
    related: Vec<String>,
    /// Recommend no other feeds
    #[arg(long)]
    no_related: bool,
}

impl EditArgs {
    fn changes_nothing(&self) -> bool {
        self.title.is_none() && self.description.is_none() && self.link.is_none() && self.image_url.is_none() && self.related.is_empty() && !self.no_related
    }

    /// `fields` with these changes made.
    fn apply(self, mut fields: FeedFields) -> FeedFields {
        fields.title = self.title.unwrap_or(fields.title);
        fields.description = self.description.unwrap_or(fields.description);
        fields.link = self.link.unwrap_or(fields.link);
        if let Some(image) = self.image_url {
            fields.image = Some(image).filter(|url| !url.is_empty());
        }
        if self.no_related {
            fields.related.clear();
        } else if !self.related.is_empty() {
            fields.related = self.related;
        }
        fields
    }
}

pub fn run(host: &Host, cmd: FeedCommand) -> Result<()> {
    match cmd {
        FeedCommand::Edit(args) => {
            if args.changes_nothing() {
                bail!("nothing to change: see `srv-host feed edit --help`");
            }
            let slug = args.slug.clone();
            let feed = feed_store::update(host, &slug, args.apply(feed_store::require(host, &slug)?.fields))?;
            println!("Updated feed \"{}\" at {}", feed.fields.title, protocol::feed_url(&host.config.public_url, &slug));
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn fields() -> FeedFields {
        FeedFields {
            title: "Title".into(),
            link: "https://site".into(),
            description: "About".into(),
            image: Some("https://site/i.png".into()),
            related: vec!["https://a/f.xml".into(), "https://b/f.xml".into()],
        }
    }

    fn args() -> EditArgs {
        EditArgs { slug: "cats".into(), title: None, description: None, link: None, image_url: None, related: Vec::new(), no_related: false }
    }

    #[test]
    fn only_what_you_give_changes() {
        assert!(args().changes_nothing());
        let edit = EditArgs { title: Some("New".into()), ..args() };
        assert!(!edit.changes_nothing());
        assert_eq!(edit.apply(fields()), FeedFields { title: "New".into(), ..fields() });
    }

    #[test]
    fn empty_text_clears_and_lists_are_replaced() {
        let edited = EditArgs { description: Some(String::new()), image_url: Some(String::new()), related: vec!["https://c/f.xml".into()], ..args() }.apply(fields());
        assert_eq!(edited.description, "");
        assert_eq!(edited.image, None);
        assert_eq!(edited.related, ["https://c/f.xml"]);
        assert!(EditArgs { no_related: true, ..args() }.apply(fields()).related.is_empty());
    }
}
