//! A feed: its header (picture, title, description, follow button) and a grid of its videos.
use iced::{
    Alignment::Center,
    ContentFit, Element,
    Length::{Fill, Fixed},
    widget::{button, column, container, grid, image, row, scrollable, text, tooltip},
};
use srv_core::feed::{Feed, VideoPost};

use super::{Message, images::Images};
use crate::{icon, ui};

const CARD_WIDTH: f32 = 260.0;
/// Room for a 16:9 thumbnail at the card width, plus the title and tags under it. A grid's
/// cells are at most the card width, so the thumbnail takes whatever height is left.
const CARD_HEIGHT: f32 = 210.0;

#[derive(Debug)]
pub struct State {
    pub url: String,
    /// Known before the feed loads (from the follow list, or the URL), so the page has a title.
    title: String,
    pub status: Status,
    pub followed: bool,
    /// Whether the active account may watch this members-only feed's videos.
    pub member: bool,
}

#[derive(Debug)]
pub enum Status {
    Loading,
    Ready(Box<Feed>),
    Failed(String),
    /// A private feed, and no account to sign in with.
    SignIn,
    /// A private feed the active account isn't on the list of.
    NotListed,
}

/// Why a feed couldn't be shown.
#[derive(Debug, Clone)]
pub enum LoadError {
    SignIn,
    NotListed,
    Other(String),
}

impl State {
    pub fn loading(url: String, title: String, followed: bool) -> Self {
        Self { url, title, status: Status::Loading, followed, member: false }
    }

    pub fn feed(&self) -> Option<&Feed> {
        match &self.status {
            Status::Ready(feed) => Some(feed),
            _ => None,
        }
    }

    pub fn title(&self) -> &str {
        self.feed().map_or(&self.title, |f| &f.title)
    }

    /// Every image the page shows, for preloading.
    pub fn image_urls(&self) -> Vec<String> {
        let Some(feed) = self.feed() else { return Vec::new() };
        feed.image.iter().cloned().chain(feed.videos.iter().filter_map(|v| v.meta.thumbnail.clone())).collect()
    }

    pub fn view<'a>(&'a self, images: &'a Images) -> Element<'a, Message> {
        let feed = match &self.status {
            Status::Loading => {
                return column![ui::heading(&self.title), ui::subtle("Loading…")].spacing(ui::SPACING).into();
            }
            Status::Failed(e) => {
                return column![
                    ui::heading(&self.title),
                    ui::notice(icon::alert(), format!("Couldn't load this feed: {e}")),
                    row![
                        button(text("Try again")).on_press(Message::Retry),
                        self.follow_button(),
                    ]
                    .spacing(8),
                ]
                .spacing(ui::SPACING)
                .into();
            }
            Status::SignIn => {
                return column![
                    ui::heading(&self.title),
                    ui::notice(icon::shield(), "This feed is private. Choose an account that's on its list to see it."),
                    ui::icon_button(icon::user(), "Choose an account", Some(Message::NeedAccount)).style(button::primary),
                ]
                .spacing(ui::SPACING)
                .into();
            }
            Status::NotListed => {
                return column![
                    ui::heading(&self.title),
                    ui::notice(
                        icon::shield(),
                        "This feed is private, and this account isn't on its list. Its owner can add your fingerprint (on your account page).",
                    ),
                    ui::icon_button(icon::user(), "Switch account", Some(Message::NeedAccount)).style(button::secondary),
                ]
                .spacing(ui::SPACING)
                .into();
            }
            Status::Ready(feed) => feed,
        };

        let header = self.header(feed, images);
        if feed.videos.is_empty() {
            return column![header, ui::empty_state(icon::film(), "This feed has no videos yet", None)].spacing(ui::SPACING * 2).into();
        }
        let cards = feed.videos.iter().map(|video| card(video, images));
        column![header, scrollable(grid(cards).fluid(CARD_WIDTH).spacing(16).height(grid::aspect_ratio(CARD_WIDTH, CARD_HEIGHT)))]
            .spacing(ui::SPACING * 2)
            .into()
    }

    fn header<'a>(&'a self, feed: &'a Feed, images: &'a Images) -> Element<'a, Message> {
        let picture: Element<'a, Message> = match feed.image.as_deref().and_then(|url| images.get(url)) {
            Some(handle) => image(handle.clone()).width(Fixed(72.0)).height(Fixed(72.0)).content_fit(ContentFit::Cover).into(),
            None => container(ui::glyph(icon::rss()).size(30).color(ui::GRAY))
                .center(Fixed(72.0))
                .style(container::rounded_box)
                .into(),
        };

        let count = match feed.videos.len() {
            1 => "1 video".to_string(),
            n => format!("{n} videos"),
        };
        let mut meta = row![ui::subtle(count)].spacing(12).align_y(Center);
        if feed.access.members_only() {
            let label = if self.member { "Members only: you're a member" } else { "Members only: videos need an account on its list" };
            meta = meta.push(row![ui::glyph(icon::shield()).size(13).color(ui::AMBER), ui::subtle(label)].spacing(4).align_y(Center));
        }
        if !feed.link.is_empty() {
            meta = meta.push(
                button(row![ui::glyph(icon::external_link()).size(13), ui::subtle("Website")].spacing(4).align_y(Center))
                    .style(button::text)
                    .padding(0)
                    .on_press(Message::OpenLink(feed.link.clone())),
            );
        }

        let mut info = column![ui::heading(&feed.title)].spacing(4).width(Fill);
        if !feed.description.is_empty() {
            info = info.push(text(&feed.description));
        }
        row![picture, info.push(meta), self.follow_button()].spacing(16).align_y(Center).into()
    }

    fn follow_button(&self) -> Element<'_, Message> {
        if self.followed {
            tooltip(
                ui::icon_button(icon::check(), "Following", Some(Message::Unfollow)).style(button::secondary),
                container(text("Unfollow").size(13)).padding(6).style(container::rounded_box),
                tooltip::Position::Bottom,
            )
            .into()
        } else {
            // Following needs the feed itself, so wait until it's loaded.
            let ready = self.feed().is_some();
            ui::icon_button(icon::plus(), "Follow", ready.then_some(Message::Follow)).style(button::primary).into()
        }
    }
}

fn card<'a>(video: &'a VideoPost, images: &'a Images) -> Element<'a, Message> {
    let thumbnail: Element<'a, Message> = match video.meta.thumbnail.as_deref().and_then(|url| images.get(url)) {
        Some(handle) => image(handle.clone()).width(Fill).height(Fill).content_fit(ContentFit::Cover).into(),
        None => container(ui::glyph(icon::film()).size(32).color(ui::GRAY))
            .center(Fill)
            .style(container::rounded_box)
            .into(),
    };

    let tags = video.meta.tags.iter().take(4).map(|t| format!("#{t}")).collect::<Vec<_>>().join(" ");
    button(column![thumbnail, text(ui::truncate(&video.meta.title, 60)).size(15), ui::subtle(tags)].spacing(6))
        .style(button::text)
        .padding(4)
        .on_press(Message::OpenVideo(Box::new(video.clone())))
        .into()
}
