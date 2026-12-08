use iced::{
    Element,
    Length,
    widget::{
        button,
        button::{text as text_button},
        column,
        container,
        container::{bordered_box},
        text,
    },
};
use srv_core::watch::feed::FeedState;

// Url and Feed
type FeedListEntry<'e> = (&'e String, &'e FeedState);

#[derive(Debug, Clone)]
pub enum FeedListMessage {
    Select((String, FeedState)),
}

#[derive(Debug)]
pub struct FeedList {
    pub selected: Option<String>,
}

impl FeedList {
    pub fn new() -> Self {
        Self {
            selected: None,
        }
    }

    pub fn view<'e>(&'e self, feed_list: Vec<FeedListEntry<'e>>) -> Element<'e, FeedListMessage> {
        container(
            column![
                column(
                    feed_list
                        .iter()
                        .map(|(url, feed)| {
                            let selected = if let Some(sel) = &self.selected {
                                sel.as_str() == url.as_str()
                            } else { false };
                            feed_list_item((url, feed), selected).into()
                        })
                )
            ]
        )
            .style(bordered_box)
            .width(Length::Fixed(250.0))
            .height(Length::Fill)
            .into()
    }

    pub fn update(&mut self, msg: FeedListMessage) {
        match msg {
            FeedListMessage::Select((url, _)) => self.selected = Some(url.to_string()),
        }
    }
}

pub fn feed_list_item(feed_list: FeedListEntry<'_>, active: bool) -> Element<'_, FeedListMessage> {
    let (url, feed) = feed_list;
    let title = feed.title();
    let description = feed.description();

    button(column![
        text(title),
        text(description),
    ])
        .on_press(FeedListMessage::Select((url.clone(), feed.clone())))
        .style(move|style, status| {
            text_button(style, if active { button::Status::Pressed } else { status })
        })
        .into()
}
