use iced::{
    Element, Task, Theme,
    widget::{column, row},
};
use srv_core::{
    feed::Feed,
    watch::{self, FollowedFeed, fetch_feed, follow},
};

mod feed_list;
mod icon;
mod main_pane;
mod top_bar;

use feed_list::{FeedList, FeedListMessage};
use main_pane::{MainPane, MainPaneMessage};
use top_bar::{TopBar, TopBarAction};

#[derive(Debug, Clone)]
enum AppMode {
    Watch,
    Host,
}

#[derive(Debug)]
struct SrvState {
    top_bar: TopBar,
    app_mode: AppMode,
    feed_list: FeedList,
    following: Vec<FollowedFeed>,
    main_pane: MainPane,
}

impl SrvState {
    fn new() -> Self {
        let following = watch::open_db()
            .and_then(|db| follow::list(&db))
            .unwrap_or_else(|e| {
                eprintln!("Could not load followed feeds: {e}");
                Vec::new()
            });

        Self {
            top_bar: TopBar::new(),
            app_mode: AppMode::Watch,
            feed_list: FeedList::default(),
            following,
            main_pane: MainPane::new(),
        }
    }
}

#[derive(Debug, Clone)]
enum Message {
    TopBar(TopBarAction),
    FeedList(FeedListMessage),
    MainPane(MainPaneMessage),
    // TODO: show errors in the UI instead of only logging them.
    Failed(String),
}

fn main() -> iced::Result {
    iced::application(SrvState::new, update, view)
        .theme(Theme::Dracula)
        .title("SrvGui")
        .font(icon::FONT)
        .run()
}

fn view(state: &SrvState) -> Element<'_, Message> {
    column![
        state.top_bar.view(&state.app_mode).map(Message::TopBar),
        row![
            state.feed_list.view(&state.following).map(Message::FeedList),
            state.main_pane.view().map(Message::MainPane),
        ],
    ]
    .into()
}

/// Fetches a feed and whether it's followed, for the feed pane.
async fn open_feed(mut feed: FollowedFeed) -> Result<(Feed, bool), String> {
    feed.refresh().await.cloned().map(|f| (f, true)).map_err(|e| e.to_string())
}

async fn search(url: String) -> Result<(Feed, bool), String> {
    let feed = fetch_feed(&url).await.map_err(|e| e.to_string())?;
    let followed = watch::open_db()
        .and_then(|db| follow::is_followed(&db, &url))
        .unwrap_or(false);
    Ok((feed, followed))
}

fn show_feed(result: Result<(Feed, bool), String>) -> Message {
    match result {
        Ok((feed, followed)) => Message::MainPane(MainPaneMessage::ShowFeed(feed, followed)),
        Err(e) => Message::Failed(e),
    }
}

fn update(state: &mut SrvState, msg: Message) -> Task<Message> {
    match msg {
        Message::TopBar(msg) => handle_top_bar(state, msg),
        Message::FeedList(msg) => {
            let FeedListMessage::Select(feed) = &msg;
            let task = Task::perform(open_feed(feed.clone()), show_feed);
            state.feed_list.update(msg);
            task
        }
        Message::MainPane(MainPaneMessage::Search(url)) => Task::perform(search(url), show_feed),
        Message::MainPane(msg) => {
            state.main_pane.update(msg);
            Task::none()
        }
        Message::Failed(e) => {
            eprintln!("{e}");
            Task::none()
        }
    }
}

fn handle_top_bar(state: &mut SrvState, action: TopBarAction) -> Task<Message> {
    match action {
        TopBarAction::Close => iced::window::latest().and_then(iced::window::close),
        TopBarAction::ChangeAppMode(mode) => {
            state.app_mode = mode;
            Task::none()
        }
    }
}
