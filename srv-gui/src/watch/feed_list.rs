//! The sidebar in watch mode: the feeds you follow.
use iced::{
    Element,
    Length::Fill,
    widget::{button, column, text},
};
use srv_core::watch::FollowedFeed;

use super::Message;
use crate::ui;

pub fn view<'a>(following: &'a [FollowedFeed], selected: Option<&str>) -> Element<'a, Message> {
    let mut list = column![ui::subtle("FOLLOWING")].spacing(6);
    if following.is_empty() {
        return list.push(ui::subtle("Feeds you follow show up here.")).into();
    }
    for feed in following {
        let active = selected == Some(feed.url.as_str());
        let mut label = column![text(feed.state.title())].spacing(2);
        let description = feed.state.description();
        if !description.is_empty() {
            label = label.push(ui::subtle(ui::truncate(description, 40)));
        }
        list = list.push(
            button(label)
                .width(Fill)
                .style(if active { button::primary } else { button::text })
                .on_press(Message::Select(feed.clone())),
        );
    }
    list.into()
}
