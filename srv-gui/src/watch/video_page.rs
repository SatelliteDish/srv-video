//! A video: the player on top, its details (description, tags, links) underneath.
use iced::{
    Alignment::Center,
    Element,
    Length::{Fill, FillPortion},
    widget::{button, column, container, row, scrollable, text},
};
use srv_core::feed::VideoPost;

use super::{Message, player::Player};
use crate::{icon, ui};

#[derive(Debug)]
pub struct State {
    post: VideoPost,
    feed_title: String,
    /// The error, if the video couldn't be opened.
    pub player: Result<Player, String>,
    /// Set once Share has copied the link, so the button can say so.
    pub shared: bool,
}

impl State {
    pub fn new(post: VideoPost, feed_title: String) -> Self {
        let player = match post.src_set.first() {
            Some(source) => Player::new(&source.url),
            None => Err("This post doesn't include a video".into()),
        };
        Self { post, feed_title, player, shared: false }
    }

    pub fn view(&self) -> Element<'_, Message> {
        let share = || {
            let (glyph, label) = if self.shared { (icon::check(), "Link copied") } else { (icon::copy(), "Share") };
            ui::icon_button(glyph, label, self.post.src_set.first().map(|s| Message::Share(s.url.clone())))
                .style(button::secondary)
        };

        let player: Element<'_, Message> = match &self.player {
            Ok(player) => player.view().map(Message::Player),
            Err(e) => container(column![ui::notice(icon::alert(), e.as_str()), share()].spacing(12).align_x(Center))
                .center(Fill)
                .style(container::dark)
                .into(),
        };

        let meta = &self.post.meta;
        let mut details = column![
            row![
                column![ui::heading(&meta.title), ui::subtle(format!("from {}", self.feed_title))].spacing(4).width(Fill),
                share(),
            ]
            .align_y(Center),
        ]
        .spacing(ui::SPACING);
        if !meta.tags.is_empty() {
            details = details.push(ui::subtle(meta.tags.iter().map(|t| format!("#{t}")).collect::<Vec<_>>().join("  ")));
        }
        if let Some(description) = &meta.description {
            details = details.push(text(description));
        }

        let mut references: Vec<_> = meta.references.iter().collect();
        references.sort_by_key(|(title, _)| *title);
        for (title, urls) in references {
            details = details.push(link_list(title, urls));
        }
        if !meta.related.is_empty() {
            details = details.push(link_list("Related videos", &meta.related));
        }

        column![
            container(player).height(FillPortion(3)).width(Fill),
            scrollable(details.padding(iced::padding::right(12))).height(FillPortion(2)),
        ]
        .spacing(ui::SPACING)
        .into()
    }
}

fn link_list<'a>(title: &'a str, urls: &'a [String]) -> Element<'a, Message> {
    let links = urls.iter().map(|url| {
        button(row![ui::glyph(icon::external_link()).size(13), text(ui::truncate(url, 90)).size(14)].spacing(6).align_y(Center))
            .style(button::text)
            .padding(2)
            .on_press(Message::OpenLink(url.clone()))
            .into()
    });
    column![text(title).size(16)].extend(links).spacing(4).into()
}
