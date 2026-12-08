//! The sidebar in watch mode: the feeds you follow (and, from `explore`, feeds to try).
use iced::{
    Alignment::Center,
    Element,
    Length::Fill,
    widget::{button, column, row, text},
};
use srv_core::watch::FollowedFeed;

use super::Message;
use crate::{icon, ui};

/// A collapsible section header.
pub fn section<'a>(title: &'a str, open: bool, toggle: Message) -> Element<'a, Message> {
    let glyph = if open { icon::chevron_down() } else { icon::chevron_right() };
    button(row![ui::glyph(glyph).size(13).color(ui::GRAY), ui::subtle(title)].spacing(6).align_y(Center))
        .style(button::text)
        .padding([2, 0])
        .on_press(toggle)
        .into()
}

pub fn view<'a>(following: &'a [FollowedFeed], selected: Option<&str>) -> Element<'a, Message> {
    let mut list = column![].spacing(6);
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
