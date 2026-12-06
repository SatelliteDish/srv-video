use std::collections::HashMap;

use iced::{
    Element,
    Task,
    Theme,
    widget::{
        column,
        row,
    },
};
use srv_core::feed::Feed;
use srv_watch_core::feed::{
    get_following,
    FollowedFeed,
    FeedState,
    get_feed,
};

mod icon;

mod main_pane;
use main_pane::{
    MainPane,
    MainPaneMessage,
};

mod feed;
use feed::{
    FeedListMessage,
    FeedList,
};

mod top_bar;
use top_bar::{
    TopBarAction,
    TopBar,
};

#[derive(Debug, Clone)]
enum AppMode {
    Watch,
    Host,
}

#[derive(Debug)]
struct SrvState {
    top_bar: TopBar,
    pub app_state: AppMode,
    feed_list: FeedList,
    feed: HashMap<String, FeedState>,
    main_pane: MainPane,
}

impl SrvState {
    pub fn new() -> Self {
        let following: HashMap<String, FeedState> = get_following()
            .into_iter().map(|f| (f.url, f.feed))
            .collect();

        Self {
            top_bar: TopBar::new(),
            app_state: AppMode::Watch,
            feed: following,
            feed_list: FeedList::new(),
            main_pane: MainPane::new(),
        }
    }

    pub fn set_app_state(&mut self, state: AppMode) {
        self.app_state = state;
    }
}


#[derive(Debug,Clone)]
enum Message {
    TopBar(TopBarAction),
    FeedList(FeedListMessage),
    MainPane(MainPaneMessage),
}



fn main() -> iced::Result {
    iced::application(SrvState::new, update, view)
        .theme(Theme::Dracula)
        .title("SrvGui")
        .font(icon::FONT)
        .run()

}

fn view<'app>(state: &'app SrvState) -> Element<'app, Message> {
        column![
            state.top_bar.view(&state.app_state).map(Message::TopBar),
            row![
                state.feed_list.view(state.feed.iter().collect()).map(Message::FeedList),
                state.main_pane.view().map(Message::MainPane),
            ],
        ].into()
}

async fn get_fresh_feed(mut feed: FeedState) -> Feed {
    feed.get_fresh_feed().await.unwrap().clone()
}

async fn search(query: String) -> Feed {
    get_feed(&query).await.unwrap()
}

fn update<'app>(state: &'app mut SrvState, msg: Message) -> Task<Message> {
    match msg {
        Message::TopBar(msg) => handle_top_bar(state, msg),
        Message::FeedList(FeedListMessage::Select((_, feed))) => {
            Task::perform(
                get_fresh_feed(feed),
                |f| Message::MainPane(MainPaneMessage::ShowFeed(f, true))
            )
        },
        Message::FeedList(msg) => {
            state.feed_list.update(msg).into()
        },
        Message::MainPane(MainPaneMessage::Search(query)) => {
            Task::perform(
                search(query),
                |f| Message::MainPane(MainPaneMessage::ShowFeed(f, false))
            )
        },
        Message::MainPane(msg) => state.main_pane.update(msg).into(),
    }
}

fn handle_top_bar(state: &mut SrvState, action: TopBarAction) -> Task<Message> {
    match action {
        TopBarAction::Close => iced::window::latest().and_then(iced::window::close),
        TopBarAction::ChangeAppMode(msg) => {
            state.set_app_state(msg);
            Task::none()
        },
    }
}
