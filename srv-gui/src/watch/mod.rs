//! Watch mode: the feeds you follow in the sidebar; a feed or video in the main area.
//!
//! Navigation is a short stack: home → a feed → one of its videos. Back pops it, and picking
//! a feed in the sidebar (or opening one by URL) starts again from that feed.
use iced::{
    Alignment::Center,
    Element,
    Length::Fill,
    Task,
    widget::{button, column, container, row, text_input},
};
use srv_core::{
    feed::{Feed, VideoPost},
    watch::{self, FollowedFeed, fetch_feed, follow},
};

mod feed_list;
mod feed_page;
mod home;
mod images;
mod player;
mod video_page;

use crate::{icon, ui};

#[derive(Debug)]
pub struct WatchMode {
    following: Vec<FollowedFeed>,
    url_input: String,
    feed: Option<feed_page::State>,
    video: Option<video_page::State>,
    images: images::Images,
    error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Message {
    Select(FollowedFeed),
    UrlChanged(String),
    OpenUrl,
    Back,
    FeedLoaded { url: String, result: Result<Box<Feed>, String> },
    Retry,
    Follow,
    Unfollow,
    OpenVideo(Box<VideoPost>),
    Player(player::Message),
    OpenLink(String),
    /// Copies a video's link, for sending to someone.
    Share(String),
    Images(images::Message),
    Failed(String),
    DismissError,
}

/// Lets people paste `videos.example.com/feeds/cats.xml` without the scheme.
fn normalize_url(input: &str) -> String {
    let input = input.trim();
    if input.contains("://") { input.to_string() } else { format!("https://{input}") }
}

impl WatchMode {
    pub fn new() -> Self {
        let mut mode = Self {
            following: Vec::new(),
            url_input: String::new(),
            feed: None,
            video: None,
            images: images::Images::default(),
            error: None,
        };
        mode.reload_following();
        mode
    }

    fn reload_following(&mut self) {
        match watch::open_db().and_then(|db| follow::list(&db)) {
            Ok(following) => self.following = following,
            Err(e) => self.error = Some(format!("Could not load the feeds you follow: {e}")),
        }
    }

    fn is_followed(&self, url: &str) -> bool {
        self.following.iter().any(|f| f.url == url)
    }

    /// Shows `url`'s page right away (with what's known), then loads it.
    fn open_feed(&mut self, url: String, title: String) -> Task<Message> {
        self.video = None;
        self.feed = Some(feed_page::State::loading(url.clone(), title, self.is_followed(&url)));
        Task::perform(
            async move {
                let result = fetch_feed(&url).await.map(Box::new).map_err(|e| e.to_string());
                (url, result)
            },
            |(url, result)| Message::FeedLoaded { url, result },
        )
    }

    pub fn update(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::Select(followed) => {
                let title = followed.state.title().to_string();
                return self.open_feed(followed.url, title);
            }
            Message::UrlChanged(v) => self.url_input = v,
            Message::OpenUrl => {
                if self.url_input.trim().is_empty() {
                    return Task::none();
                }
                let url = normalize_url(&self.url_input);
                self.url_input.clear();
                return self.open_feed(url.clone(), url);
            }
            Message::Back => {
                if self.video.take().is_none() {
                    self.feed = None;
                }
            }
            Message::FeedLoaded { url, result } => {
                // Ignore a slow response for a feed that's no longer open.
                let Some(page) = self.feed.as_mut().filter(|p| p.url == url) else { return Task::none() };
                page.status = match result {
                    Ok(feed) => feed_page::Status::Ready(feed),
                    Err(e) => feed_page::Status::Failed(e),
                };
                // Keep the sidebar's title/description current for feeds you follow.
                if let (true, Some(feed)) = (page.followed, page.feed().cloned())
                    && watch::open_db().and_then(|db| follow::follow(&db, url, feed)).is_ok()
                {
                    self.reload_following();
                }
                let urls = self.feed.as_ref().map(|p| p.image_urls()).unwrap_or_default();
                return self.images.request(urls).map(Message::Images);
            }
            Message::Retry => {
                if let Some(page) = &self.feed {
                    let (url, title) = (page.url.clone(), page.title().to_string());
                    return self.open_feed(url, title);
                }
            }
            Message::Follow => {
                let Some(page) = &mut self.feed else { return Task::none() };
                let Some(feed) = page.feed().cloned() else { return Task::none() };
                match watch::open_db().and_then(|db| follow::follow(&db, page.url.clone(), feed)) {
                    Ok(_) => {
                        page.followed = true;
                        self.reload_following();
                    }
                    Err(e) => self.error = Some(format!("Could not follow this feed: {e}")),
                }
            }
            Message::Unfollow => {
                let Some(page) = &mut self.feed else { return Task::none() };
                match watch::open_db().and_then(|db| follow::unfollow(&db, &page.url)) {
                    Ok(_) => {
                        page.followed = false;
                        self.reload_following();
                    }
                    Err(e) => self.error = Some(format!("Could not unfollow this feed: {e}")),
                }
            }
            Message::OpenVideo(post) => {
                let feed_title = self.feed.as_ref().map_or_else(String::new, |p| p.title().to_string());
                self.video = Some(video_page::State::new(*post, feed_title));
            }
            Message::Player(msg) => {
                if let Some(Ok(player)) = self.video.as_mut().map(|v| v.player.as_mut()) {
                    player.update(msg);
                }
            }
            Message::OpenLink(url) => {
                if let Err(e) = ui::open_link(&url) {
                    self.error = Some(e);
                }
            }
            Message::Share(url) => {
                if let Some(video) = &mut self.video {
                    video.shared = true;
                }
                return iced::clipboard::write(url);
            }
            Message::Images(msg) => self.images.update(msg),
            Message::Failed(e) => self.error = Some(e),
            Message::DismissError => self.error = None,
        }
        Task::none()
    }

    pub fn sidebar(&self) -> Element<'_, Message> {
        feed_list::view(&self.following, self.feed.as_ref().map(|p| p.url.as_str()))
    }

    pub fn content(&self) -> Element<'_, Message> {
        let page = match (&self.video, &self.feed) {
            (Some(video), _) => video.view(),
            (None, Some(feed)) => feed.view(&self.images),
            (None, None) => home::view(!self.following.is_empty()),
        };

        let mut content = column![self.toolbar()].spacing(ui::SPACING + 4);
        if let Some(e) = &self.error {
            content = content.push(ui::error_banner(e, Message::DismissError));
        }
        container(content.push(page)).padding(ui::PAGE_PADDING).width(Fill).height(Fill).into()
    }

    fn toolbar(&self) -> Element<'_, Message> {
        let back = match (&self.video, &self.feed) {
            (Some(_), Some(feed)) => Some(format!("Back to {}", ui::truncate(feed.title(), 30))),
            (Some(_), None) | (None, Some(_)) => Some("Back".to_string()),
            (None, None) => None,
        };
        let mut bar = row![].spacing(8).align_y(Center);
        if let Some(label) = back {
            bar = bar.push(
                button(row![ui::glyph(icon::arrow_left()), iced::widget::text(label)].spacing(6).align_y(Center))
                    .style(button::text)
                    .on_press(Message::Back),
            );
        }
        bar.push(
            text_input("Paste a feed URL", &self.url_input)
                .on_input(Message::UrlChanged)
                .on_submit(Message::OpenUrl)
                .width(Fill),
        )
        .push(ui::icon_button(
            icon::search(),
            "Open",
            (!self.url_input.trim().is_empty()).then_some(Message::OpenUrl),
        ))
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::normalize_url;

    #[test]
    fn urls_get_a_scheme() {
        assert_eq!(normalize_url(" videos.example.com/feeds/a.xml "), "https://videos.example.com/feeds/a.xml");
        assert_eq!(normalize_url("http://127.0.0.1:8080/feeds/a.xml"), "http://127.0.0.1:8080/feeds/a.xml");
    }
}
