//! Watch mode: the feeds you follow in the sidebar, and the feed/video you're viewing.
use iced::{
    Element, Length::Fill, Task,
    widget::{column, container},
};
use srv_core::{
    feed::Feed,
    watch::{self, FollowedFeed, fetch_feed, follow},
};

mod feed_list;
mod main_pane;

use feed_list::{FeedList, FeedListMessage};
use main_pane::{MainPane, MainPaneMessage};

use crate::ui;

#[derive(Debug)]
pub struct WatchMode {
    feed_list: FeedList,
    following: Vec<FollowedFeed>,
    main_pane: MainPane,
    error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Message {
    FeedList(FeedListMessage),
    MainPane(MainPaneMessage),
    Failed(String),
    DismissError,
}

impl WatchMode {
    pub fn new() -> Self {
        let (following, error) = match watch::open_db().and_then(|db| follow::list(&db)) {
            Ok(following) => (following, None),
            Err(e) => (Vec::new(), Some(format!("Could not load followed feeds: {e}"))),
        };
        Self { feed_list: FeedList::default(), following, main_pane: MainPane::new(), error }
    }

    pub fn update(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::FeedList(msg) => {
                let FeedListMessage::Select(feed) = &msg;
                let task = Task::perform(open_feed(feed.clone()), show_feed);
                self.feed_list.update(msg);
                task
            }
            Message::MainPane(MainPaneMessage::Search(url)) => Task::perform(search(url), show_feed),
            Message::MainPane(msg) => {
                self.main_pane.update(msg);
                Task::none()
            }
            Message::Failed(e) => {
                self.error = Some(e);
                Task::none()
            }
            Message::DismissError => {
                self.error = None;
                Task::none()
            }
        }
    }

    pub fn sidebar(&self) -> Element<'_, Message> {
        self.feed_list.view(&self.following).map(Message::FeedList)
    }

    pub fn content(&self) -> Element<'_, Message> {
        let pane = self.main_pane.view().map(Message::MainPane);
        match &self.error {
            Some(e) => column![ui::error_banner(e, Message::DismissError), pane].spacing(ui::SPACING).into(),
            None => container(pane).width(Fill).into(),
        }
    }
}

/// Fetches a feed and whether it's followed, for the feed pane.
async fn open_feed(mut feed: FollowedFeed) -> Result<(Feed, bool), String> {
    feed.refresh().await.cloned().map(|f| (f, true)).map_err(|e| e.to_string())
}

async fn search(url: String) -> Result<(Feed, bool), String> {
    let feed = fetch_feed(&url).await.map_err(|e| e.to_string())?;
    let followed = watch::open_db().and_then(|db| follow::is_followed(&db, &url)).unwrap_or(false);
    Ok((feed, followed))
}

fn show_feed(result: Result<(Feed, bool), String>) -> Message {
    match result {
        Ok((feed, followed)) => Message::MainPane(MainPaneMessage::ShowFeed(feed, followed)),
        Err(e) => Message::Failed(e),
    }
}
