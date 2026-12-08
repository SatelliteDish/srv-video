//! A video: the player on top; underneath, its details (views, rating, description, tags,
//! links), what to watch next, and comments.
use iced::{
    Alignment::Center,
    Element,
    Length::{Fill, FillPortion},
    widget::{button, column, container, row, scrollable, text},
};
use srv_core::{account::Account, feed::VideoPost};

use super::{Message, images::Images, player::Player, recommendations, social};
use crate::{icon, ui};

#[derive(Debug)]
pub struct State {
    pub post: VideoPost,
    feed_url: String,
    feed_title: String,
    /// The error, if the video couldn't be opened.
    pub player: Result<Player, String>,
    /// Set once Share has copied the link, so the button can say so.
    pub shared: bool,
    /// Views, rating and comments, if the post's host offers them.
    pub social: Option<social::State>,
    /// A members-only video the active account can't watch.
    locked: bool,
    /// What to watch next. Set once the video's feed is known.
    pub recommendations: Option<recommendations::State>,
}

impl State {
    /// `owner` is the feed owner's fingerprint. `locked` videos are members-only ones the
    /// active account can't watch: they show why instead of trying to play.
    pub fn new(post: VideoPost, feed_url: String, feed_title: String, owner: Option<String>, locked: bool) -> Self {
        let player = match post.src_set.first() {
            _ if locked => Err("This video is for members of this feed. Choose an account that's on its list.".into()),
            Some(source) => Player::new(&source.url),
            None => Err("This post doesn't include a video".into()),
        };
        let social = if locked { None } else { social::State::new(&post, owner) };
        Self { post, feed_url, feed_title, player, shared: false, social, locked, recommendations: None }
    }

    /// `recommendations_open` is whether "Up next" is expanded.
    pub fn view<'a>(&'a self, account: Option<&'a Account>, images: &'a Images, recommendations_open: bool) -> Element<'a, Message> {
        let share = || {
            let (glyph, label) = if self.shared { (icon::check(), "Link copied") } else { (icon::copy(), "Share") };
            // An srv link (feed#id) opens the video in srv; without an id, share the stream.
            let link = match &self.post.guid {
                Some(guid) => Some(srv_core::feed::VideoRef::new(&self.feed_url, guid).to_string()),
                None => self.post.src_set.first().map(|s| s.url.clone()),
            };
            ui::icon_button(glyph, label, link.map(Message::Share))
                .style(button::secondary)
        };

        let player: Element<'_, Message> = match &self.player {
            Ok(player) => player.view().map(Message::Player),
            Err(e) if self.locked => container(
                column![
                    ui::notice(icon::shield(), e.as_str()),
                    ui::icon_button(icon::user(), "Choose an account", Some(Message::NeedAccount)).style(button::primary),
                ]
                .spacing(12)
                .align_x(Center),
            )
            .center(Fill)
            .style(container::dark)
            .into(),
            Err(e) => container(column![ui::notice(icon::alert(), e.as_str()), share()].spacing(12).align_x(Center))
                .center(Fill)
                .style(container::dark)
                .into(),
        };

        let meta = &self.post.meta;
        let mut byline = format!("from {}", self.feed_title);
        if let Some(views) = self.social.as_ref().and_then(social::State::views_label) {
            byline = format!("{byline}  ·  {views}");
        }
        let mut title_row = row![column![ui::heading(&meta.title), ui::subtle(byline)].spacing(4).width(Fill)]
            .spacing(8)
            .align_y(Center);
        if let Some(rating) = self.social.as_ref().and_then(|s| s.rating_buttons(account)) {
            title_row = title_row.push(rating);
        }
        let mut details = column![title_row.push(share())].spacing(ui::SPACING);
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
        if let Some(recommendations) = &self.recommendations {
            details = details.push(recommendations.view(images, recommendations_open));
        }
        if let Some(social) = &self.social {
            details = details.push(social.view(account));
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
