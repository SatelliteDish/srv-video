//! An editable list of srv links: related feeds (feed URLs) or related videos (`feed#guid`).
//! Each link is checked before it's added, by fetching it: only srv feeds and videos count,
//! since viewers' recommendations follow these links.
use iced::{
    Alignment::Center,
    Element,
    Length::Fill,
    Task,
    widget::{button, column, row, text, text_input},
};
use srv_core::{
    Error,
    feed::VideoRef,
    host::feed_store::MAX_RELATED,
    watch::fetch_feed,
};

use crate::{icon, ui};

/// What the links point at. Passed in rather than stored, so pages can reset to `Default`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Feeds,
    Videos,
}

#[derive(Debug, Clone, Default)]
pub struct LinkList {
    pub links: Vec<String>,
    input: String,
    checking: bool,
    error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Message {
    Input(String),
    Add,
    Checked(Result<String, String>),
    Remove(usize),
}

/// Lets people leave off `https://`.
fn with_scheme(input: &str) -> String {
    let input = input.trim();
    if input.contains("://") { input.to_string() } else { format!("https://{input}") }
}

/// Fetches the link to make sure it's an srv feed (or a video in one). Returns it normalized.
async fn check(kind: Kind, input: String) -> Result<String, String> {
    match kind {
        Kind::Feeds => {
            let url = with_scheme(&input);
            match fetch_feed(&url).await {
                // Private feeds are still srv feeds; only their members will see them suggested.
                Ok(_) | Err(Error::Unauthorized(_)) => Ok(url),
                Err(Error::Feed(_)) => Err(format!("{url} isn't an srv feed")),
                Err(e) => Err(format!("Couldn't check {url}: {e}")),
            }
        }
        Kind::Videos => {
            let link = VideoRef::parse(&with_scheme(&input)).map_err(|_| {
                "That isn't an srv video link. Use \"Copy srv link\" on a video: its feed URL, #, then the video's id.".to_string()
            })?;
            match fetch_feed(&link.feed_url).await {
                Ok(feed) if feed.videos.iter().any(|v| v.guid.as_deref() == Some(link.guid.as_str())) => Ok(link.to_string()),
                Ok(_) => Err(format!("{} has no video \"{}\"", link.feed_url, link.guid)),
                Err(Error::Unauthorized(_)) => Ok(link.to_string()),
                Err(Error::Feed(_)) => Err(format!("{} isn't an srv feed", link.feed_url)),
                Err(e) => Err(format!("Couldn't check {}: {e}", link.feed_url)),
            }
        }
    }
}

impl LinkList {
    pub fn new(links: Vec<String>) -> Self {
        Self { links, ..Self::default() }
    }

    pub fn update(&mut self, msg: Message, kind: Kind) -> Task<Message> {
        match msg {
            Message::Input(v) => {
                self.input = v;
                self.error = None;
            }
            Message::Add => {
                if self.input.trim().is_empty() || self.checking {
                    return Task::none();
                }
                if self.links.len() >= MAX_RELATED {
                    self.error = Some(format!("At most {MAX_RELATED} links"));
                    return Task::none();
                }
                self.checking = true;
                return Task::perform(check(kind, self.input.clone()), Message::Checked);
            }
            Message::Checked(result) => {
                self.checking = false;
                match result {
                    Ok(link) => {
                        if !self.links.contains(&link) {
                            self.links.push(link);
                        }
                        self.input.clear();
                    }
                    Err(e) => self.error = Some(e),
                }
            }
            Message::Remove(i) => {
                if i < self.links.len() {
                    self.links.remove(i);
                }
            }
        }
        Task::none()
    }

    pub fn view(&self, kind: Kind) -> Element<'_, Message> {
        let placeholder = match kind {
            Kind::Feeds => "https://host/feeds/name.xml",
            Kind::Videos => "https://host/feeds/name.xml#video-id",
        };
        let ready = !self.checking && !self.input.trim().is_empty();
        let add = row![
            text_input(placeholder, &self.input).on_input(Message::Input).on_submit_maybe(ready.then_some(Message::Add)).width(Fill),
            ui::icon_button(icon::plus(), if self.checking { "Checking…" } else { "Add" }, ready.then_some(Message::Add)),
        ]
        .spacing(8);
        let rows = self.links.iter().enumerate().map(|(i, link)| {
            row![
                ui::glyph(icon::link()).size(13).color(ui::GRAY),
                text(ui::truncate(link, 90)).size(13).width(Fill),
                button(ui::glyph(icon::x())).style(button::text).padding(2).on_press(Message::Remove(i)),
            ]
            .spacing(8)
            .align_y(Center)
            .into()
        });
        let mut list = column![add].extend(rows).spacing(6);
        if let Some(e) = &self.error {
            list = list.push(ui::notice(icon::alert(), e.as_str()));
        }
        list.into()
    }
}
