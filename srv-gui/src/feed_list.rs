use iced::{
    Element, Length,
    widget::{
        button,
        button::text as text_button,
        column, container,
        container::bordered_box,
        text,
    },
};
use srv_core::watch::FollowedFeed;

#[derive(Debug, Clone)]
pub enum FeedListMessage {
    Select(FollowedFeed),
}

#[derive(Debug, Default)]
pub struct FeedList {
    /// URL of the selected feed.
    pub selected: Option<String>,
}

impl FeedList {
    pub fn view<'e>(&'e self, feeds: &'e [FollowedFeed]) -> Element<'e, FeedListMessage> {
        let items = feeds.iter().map(|feed| {
            let active = self.selected.as_deref() == Some(feed.url.as_str());
            feed_list_item(feed, active)
        });

        container(column(items))
            .style(bordered_box)
            .width(Length::Fixed(250.0))
            .height(Length::Fill)
            .into()
    }

    pub fn update(&mut self, msg: FeedListMessage) {
        match msg {
            FeedListMessage::Select(feed) => self.selected = Some(feed.url),
        }
    }
}

fn feed_list_item(feed: &FollowedFeed, active: bool) -> Element<'_, FeedListMessage> {
    button(column![text(feed.state.title()), text(feed.state.description())])
        .on_press(FeedListMessage::Select(feed.clone()))
        .style(move |theme, status| {
            text_button(theme, if active { button::Status::Pressed } else { status })
        })
        .into()
}
