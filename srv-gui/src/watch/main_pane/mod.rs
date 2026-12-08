use iced::{
    Alignment,
    Element,
    Length,
    padding,
    widget::{
        button,
        column,
        row,
        text_input,
    },
};
use srv_core::feed::{
    Feed,
};

mod start;
use start::{
    StartPane,
    StartPaneMessage,
};

mod feed_pane;
use feed_pane::{
    FeedPane,
    FeedPaneMessage,
};


mod video_pane;
use video_pane::{
    VideoPane,
    VideoPaneMessage,
};

use crate::icon;

#[derive(Debug, Clone)]
pub enum MainPaneMessage {
    ShowStart,
    ShowFeed(Feed, bool),
    Search(String),
    SearchQueryChanged(String),
    StartPane(StartPaneMessage),
    FeedPane(FeedPaneMessage),
    VideoPane(VideoPaneMessage),
}

#[derive(Debug)]
pub enum PaneState {
    Start(StartPane),
    Feed(FeedPane),
    Video(VideoPane),
}

#[derive(Debug)]
pub struct MainPane {
    pane: PaneState,
    search_query: String,
}

impl MainPane {
    pub fn new() -> Self {
        Self {
            pane: PaneState::Start(StartPane::new()),
            search_query: String::new(),
        }
    }

    pub fn view(&self) -> Element<'_, MainPaneMessage> {
        let pane = match &self.pane {
            PaneState::Start(pane) => pane.view().map(MainPaneMessage::StartPane),
            PaneState::Feed(pane) => pane.view().map(MainPaneMessage::FeedPane),
            PaneState::Video(pane) => pane.view().map(MainPaneMessage::VideoPane),
        };

        column![
            self.search_bar(),
            pane,
        ].into()
    }

    pub fn update(&mut self, msg: MainPaneMessage) {
        match msg {
            MainPaneMessage::ShowStart => self.pane = PaneState::Start(StartPane::new()),
            MainPaneMessage::ShowFeed(feed, followed) => {
                let mut pane = FeedPane::new();
                pane.show_feed(feed, followed);
                self.pane = PaneState::Feed(pane);
            },
            MainPaneMessage::StartPane(msg) => {
                if let PaneState::Start(pane) = &self.pane {
                    pane.update(msg);
                }
            },
            MainPaneMessage::FeedPane(msg) => {
                match msg {
                    FeedPaneMessage::VideoSelected(data) => {
                        self.pane = PaneState::Video(VideoPane::new(data));
                    },
                }
            },
            MainPaneMessage::VideoPane(msg) => {
                if let PaneState::Video(pane) = &mut self.pane {
                    pane.update(msg);
                }
            },
            MainPaneMessage::SearchQueryChanged(query) => self.search_query = query,
            _ => {},
        }
    }

    fn search_bar(&self) -> Element<'_, MainPaneMessage> {
        let button_size = 50.0;
        let x_pad = 50.0;
        let bottom_pad = 25.0;

        row![
            text_input("Feed URL", &self.search_query)
                .on_input(MainPaneMessage::SearchQueryChanged)
                .width(Length::Fill)
                .align_x(Alignment::Center),
            button(
                icon::search()
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center)
            ).width(Length::Fixed(button_size))
                .on_press(MainPaneMessage::Search(self.search_query.clone())),
        ].align_y(Alignment::Center)
            .padding(padding::horizontal(x_pad))
            .padding(padding::bottom(bottom_pad))
            .into()
    }
}
