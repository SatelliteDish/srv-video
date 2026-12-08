use clap::{
    Parser,
    Subcommand,
    Args,
};
use srv_core::{account::Account, feed::Feed};
use srv_core::host::feed::{
    self,
    AddVideoRequestBuilder,
};
use std::{
    io,
    path::PathBuf,
    str::FromStr,
};

#[derive(Debug, Parser)]
#[command(version, about, long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: CliCommand,
}

#[derive(Debug, Subcommand)]
enum CliCommand {
    #[command(subcommand)]
    Video(VideoCommand),
    #[command(subcommand)]
    Feed(FeedCommand),
}

#[derive(Debug, Subcommand)]
enum FeedCommand {
    Create(CreateFeedArgs)
}

#[derive(Debug, Args)]
struct CreateFeedArgs {
    /// Title for the feed
    #[arg(short, long)]
    title: String,
    /// The URL to the website corresponding to the feed
    #[arg(short, long)]
    link: String,
    /// Description of the feed
    #[arg(short, long)]
    description: String,
    /// Picture used to represent the feed (Optional)
    #[arg(short, long)]
    image: Option<String>,
}


#[derive(Debug, Subcommand)]
enum VideoCommand {
    Add(VideoAddCommand)
}

#[derive(Debug, Args)]
struct VideoAddCommand {
    /// Title for the video
    #[arg(short, long)]
    title: String,
    /// The path to the video file
    #[arg(short, long)]
    path: String,
    /// The description for the video (Optional)
    #[arg(short, long)]
    description: Option<String>,
}

#[tokio::main]
async fn main() -> io::Result<()> {
    let cli = Cli::parse();

    match cli.command {
        CliCommand::Video(cmd) => handle_video_cmd(cmd).await,
        CliCommand::Feed(cmd) => handle_feed_cmd(cmd).await,
    };

    Ok(())
}

async fn handle_feed_cmd(cmd: FeedCommand) {
    match cmd {
        FeedCommand::Create(args) => {
            let temp_acc = Account::new();
            let mut feed = Feed::new(
                    args.title,
                    temp_acc.public_key(),
                );
            feed.with_link(args.link)
                .with_desctiption(args.description);
            feed::save_feed(feed).await.unwrap();
        },
    }
}


async fn handle_video_cmd(cmd: VideoCommand) {
    match cmd {
        VideoCommand::Add(add) => {
            let path = PathBuf::from_str(&add.path).unwrap();
            let mut builder = AddVideoRequestBuilder::new(&path, add.title);
            builder.description_opt(add.description);

            feed::post_to_feed(builder.build()).await.unwrap();
        }
    }
}
