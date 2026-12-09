//! Watch mode: the feeds you follow in the sidebar; a feed or video in the main area.
//!
//! Navigation is a short stack: home → a feed → one of its videos. Back pops it, and picking
//! a feed in the sidebar (or opening one by URL) starts again from that feed.
use iced::{
    Alignment::Center,
    Element,
    Length::Fill,
    Subscription, Task, keyboard, window,
    widget::{button, column, container, row, text_input},
};
use srv_core::{
    account::{self, Account},
    feed::{Feed, VideoPost, VideoRef},
    watch::{self, FollowedFeed, fetch::fetch_resolutions, fetch_feed, follow, recommend},
};
use std::{sync::Arc, time::Duration};

mod downloads;
mod explore;
mod feed_list;
mod feed_page;
mod home;
mod images;
mod player;
mod recommendations;
mod social;
mod video_page;

use crate::{icon, ui};

#[derive(Debug)]
pub struct WatchMode {
    following: Vec<FollowedFeed>,
    url_input: String,
    feed: Option<feed_page::State>,
    video: Option<video_page::State>,
    images: images::Images,
    /// The active account and a logged-in client per host, for rating and commenting.
    clients: social::Clients,
    /// Whether "Up next" is expanded.
    recommendations_open: bool,
    /// The home page's recommendations, and the sidebar's Explore. Rebuilt when the feeds you
    /// follow change.
    home: Option<recommendations::State>,
    explore: Option<explore::State>,
    following_open: bool,
    explore_open: bool,
    /// A video to open once its feed loads (from a pasted link, or a members-only suggestion).
    pending_video: Option<String>,
    downloads: downloads::State,
    /// Whether the downloads page is open, under any video playing from it.
    downloads_open: bool,
    /// Volume and mute, kept from one video to the next.
    audio: player::Audio,
    /// The open video fills the screen, without the rest of the app around it.
    fullscreen: bool,
    error: Option<String>,
}

/// How often the feeds recommendations draw on are refreshed in the background.
const WARM_EVERY: Duration = Duration::from_secs(30 * 60);

#[derive(Debug, Clone)]
pub enum Message {
    Select(FollowedFeed),
    UrlChanged(String),
    OpenUrl,
    Back,
    /// The feed, and whether the active account may watch it (for members-only feeds).
    FeedLoaded { url: String, result: Result<(Box<Feed>, bool), feed_page::LoadError> },
    Retry,
    Follow,
    Unfollow,
    OpenVideo(Box<VideoPost>),
    Player(player::Message),
    /// What sizes a video's dynamic source offers.
    ResolutionsLoaded { source: String, resolutions: Vec<(u64, u64)> },
    OpenDownloads,
    Downloads(downloads::Message),
    ExitFullscreen,
    OpenLink(String),
    /// Copies a video's link, for sending to someone.
    Share(String),
    Images(images::Message),
    Social(social::Message),
    Recommendations(recommendations::Source, recommendations::Message),
    /// Opens the recommendation at this index of that list.
    OpenRecommendation(recommendations::Source, usize),
    /// A new shuffle of the home page.
    RefreshHome,
    Explore(explore::Message),
    /// Opens the Explore feed at this index.
    OpenExplored(usize),
    ToggleFollowing,
    ToggleExplore,
    ToggleRecommendations,
    /// Refresh cached feeds for recommendations.
    Warm,
    Warmed,
    /// Handled by the app: opens the account menu.
    NeedAccount,
    DismissError,
}

/// A seed for shuffling recommendations: different every time.
fn new_seed() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64)
}

/// Whether a members-only feed was served with access tokens, i.e. to a member.
fn has_access_tokens(feed: &Feed) -> bool {
    feed.videos.iter().any(|v| v.src_set.iter().any(|s| s.url.contains("access=")))
}

/// Loads a feed. Members-only feeds are fetched again signed in (if there's an account), so
/// the host can include this account's access tokens. Returns the feed and whether the
/// account is a member.
async fn load_feed(url: String, account: Option<Account>) -> Result<(Box<Feed>, bool), feed_page::LoadError> {
    use feed_page::LoadError;
    use srv_core::{Error, api::ApiClient};

    let signed_in = async |account: Account| {
        ApiClient::for_url(&url, account)?.fetch_feed(&url).await
    };
    match fetch_feed(&url).await {
        Ok(feed) if !feed.access.members_only() => Ok((Box::new(feed), false)),
        // A teaser: public, but only members get video links that work.
        Ok(teaser) => match account {
            None => Ok((Box::new(teaser), false)),
            Some(account) => match signed_in(account).await {
                Ok(feed) => {
                    let member = has_access_tokens(&feed) || feed.videos.is_empty();
                    Ok((Box::new(feed), member))
                }
                Err(Error::Forbidden(_) | Error::Unauthorized(_)) => Ok((Box::new(teaser), false)),
                Err(e) => Err(LoadError::Other(e.to_string())),
            },
        },
        Err(Error::Unauthorized(_)) => match account {
            None => Err(LoadError::SignIn),
            Some(account) => match signed_in(account).await {
                Ok(feed) => Ok((Box::new(feed), true)),
                Err(Error::Forbidden(_)) => Err(LoadError::NotListed),
                Err(e) => Err(LoadError::Other(e.to_string())),
            },
        },
        Err(e) => Err(LoadError::Other(e.to_string())),
    }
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
            clients: social::Clients::default(),
            recommendations_open: true,
            home: None,
            explore: None,
            following_open: true,
            explore_open: true,
            pending_video: None,
            downloads: downloads::State::default(),
            downloads_open: false,
            audio: player::Audio::default(),
            fullscreen: false,
            error: None,
        };
        mode.reload_following();
        match downloads::State::load() {
            Ok(downloads) => mode.downloads = downloads,
            Err(e) => mode.error = Some(format!("Could not load your downloads: {e}")),
        }
        mode
    }

    fn reload_following(&mut self) {
        match watch::open_db().and_then(|db| follow::list(&db)) {
            Ok(following) => self.following = following,
            Err(e) => self.error = Some(format!("Could not load the feeds you follow: {e}")),
        }
    }

    /// Switches accounts, refreshing the open video's ratings so yours are shown.
    pub fn set_account(&mut self, account: Option<Account>) -> Task<Message> {
        self.clients.set_account(account);
        // Members-only feeds give each account its own video links, so load them again.
        if let Some(page) = &self.feed {
            let members_only = page.feed().is_some_and(|f| f.access.members_only());
            if members_only || matches!(page.status, feed_page::Status::SignIn | feed_page::Status::NotListed) {
                let (url, title) = (page.url.clone(), page.title().to_string());
                return self.open_feed(url, title);
            }
        }
        match self.video.as_mut().and_then(|v| v.social.as_mut()) {
            Some(social) => social.reload(&mut self.clients).map(Message::Social),
            None => Task::none(),
        }
    }

    /// Refreshes the cached copies of followed feeds and the feeds they recommend, so
    /// recommendations come up quickly.
    pub fn warm(&self) -> Task<Message> {
        let followed = self.following.iter().map(|f| f.url.clone()).collect();
        Task::perform(recommend::warm(followed), |()| Message::Warmed)
    }

    /// What watch mode starts with: refreshing cached feeds, the home page and Explore.
    pub fn start(&mut self) -> Task<Message> {
        Task::batch([self.warm(), self.discover()])
    }

    fn followed_urls(&self) -> Vec<String> {
        self.following.iter().map(|f| f.url.clone()).collect()
    }

    /// (Re)builds the home page and Explore from the feeds you follow.
    fn discover(&mut self) -> Task<Message> {
        let seed = new_seed();
        let followed = self.followed_urls();
        let (explore, explore_task) = explore::State::new(followed.clone(), seed);
        self.explore = Some(explore);
        let home_task = if followed.is_empty() {
            self.home = None;
            Task::none()
        } else {
            let (home, task) =
                recommendations::State::new(recommendations::Source::Home, recommend::Recommender::home(followed, seed), seed);
            self.home = Some(home);
            task.map(|m| Message::Recommendations(recommendations::Source::Home, m))
        };
        Task::batch([explore_task.map(Message::Explore), home_task])
    }

    fn recommendations_mut(&mut self, source: recommendations::Source) -> Option<&mut recommendations::State> {
        match source {
            recommendations::Source::Home => self.home.as_mut(),
            recommendations::Source::Video => self.video.as_mut().and_then(|v| v.recommendations.as_mut()),
        }
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let warm = iced::time::every(WARM_EVERY).map(|_| Message::Warm);
        if !self.is_fullscreen() {
            return warm;
        }
        let escape = keyboard::listen().filter_map(|event| match event {
            keyboard::Event::KeyPressed { key: keyboard::Key::Named(keyboard::key::Named::Escape), .. } => Some(Message::ExitFullscreen),
            _ => None,
        });
        Subscription::batch([warm, escape])
    }

    /// Whether the app should show only [`Self::fullscreen_view`].
    pub fn is_fullscreen(&self) -> bool {
        self.fullscreen && self.video.as_ref().is_some_and(|v| v.player.is_ok())
    }

    fn set_fullscreen(&mut self, fullscreen: bool) -> Task<Message> {
        self.fullscreen = fullscreen;
        let mode = if fullscreen { window::Mode::Fullscreen } else { window::Mode::Windowed };
        window::latest().and_then(move |id| window::set_mode(id, mode))
    }

    /// Starts recommendations for the open video, if its feed is loaded.
    fn recommend(&mut self) -> Task<Message> {
        let (Some(video), Some(page)) = (&mut self.video, &self.feed) else { return Task::none() };
        let Some(feed) = page.feed() else { return Task::none() };
        let followed = self.following.iter().map(|f| f.url.clone()).collect();
        // A new order each time a video is opened.
        let seed = new_seed();
        let recommender = recommend::Recommender::new(&page.url, Arc::new(feed.clone()), &video.post, followed, seed);
        let (state, task) = recommendations::State::new(recommendations::Source::Video, recommender, seed);
        video.recommendations = Some(state);
        task.map(|m| Message::Recommendations(recommendations::Source::Video, m))
    }

    fn is_followed(&self, url: &str) -> bool {
        self.following.iter().any(|f| f.url == url)
    }

    /// Shows `url`'s page right away (with what's known), then loads it.
    fn open_feed(&mut self, url: String, title: String) -> Task<Message> {
        self.video = None;
        self.downloads_open = false;
        self.pending_video = None;
        self.feed = Some(feed_page::State::loading(url.clone(), title, self.is_followed(&url)));
        let account = self.clients.account().cloned();
        Task::perform(
            async move {
                let result = load_feed(url.clone(), account).await;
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
                // A video link (feed#id) opens the feed, then the video.
                if let Ok(link) = VideoRef::parse(&url) {
                    let task = self.open_feed(link.feed_url.clone(), link.feed_url);
                    self.pending_video = Some(link.guid);
                    return task;
                }
                return self.open_feed(url.clone(), url);
            }
            Message::Back => {
                if self.video.take().is_none() {
                    self.feed = None;
                    self.downloads_open = false;
                }
            }
            Message::FeedLoaded { url, result } => {
                // Ignore a slow response for a feed that's no longer open.
                let Some(page) = self.feed.as_mut().filter(|p| p.url == url) else { return Task::none() };
                page.status = match result {
                    Ok((feed, member)) => {
                        page.member = member;
                        feed_page::Status::Ready(feed)
                    }
                    Err(feed_page::LoadError::SignIn) => feed_page::Status::SignIn,
                    Err(feed_page::LoadError::NotListed) => feed_page::Status::NotListed,
                    Err(feed_page::LoadError::Other(e)) => feed_page::Status::Failed(e),
                };
                // Keep the sidebar's title/description current for feeds you follow.
                if let (true, Some(feed)) = (page.followed, page.feed().cloned())
                    && watch::open_db().and_then(|db| follow::follow(&db, url, feed)).is_ok()
                {
                    self.reload_following();
                }
                let urls = self.feed.as_ref().map(|p| p.image_urls()).unwrap_or_default();
                let images = self.images.request(urls).map(Message::Images);
                // Open the video this feed was loaded for, if any.
                let pending = self.pending_video.take();
                let feed = self.feed.as_ref().and_then(|p| p.feed());
                let post = pending.as_deref().zip(feed).and_then(|(guid, feed)| feed.video(guid).cloned());
                // A feed that failed to load says so itself.
                if let (Some(guid), Some(feed), None) = (&pending, feed, &post) {
                    self.error = Some(format!("{} has no video \"{guid}\": it may have been removed", feed.title));
                }
                return match post {
                    Some(post) => Task::batch([images, self.update(Message::OpenVideo(Box::new(post)))]),
                    None => images,
                };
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
                        return self.discover();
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
                        return self.discover();
                    }
                    Err(e) => self.error = Some(format!("Could not unfollow this feed: {e}")),
                }
            }
            Message::OpenVideo(post) => {
                let feed_title = self.feed.as_ref().map_or_else(String::new, |p| p.title().to_string());
                let owner = self.feed.as_ref().and_then(|p| p.feed()).map(|f| account::fingerprint(&f.owner));
                // A teaser's videos only play for members.
                let locked = self.feed.as_ref().is_some_and(|p| !p.member && p.feed().is_some_and(|f| f.access.members_only()));
                let feed_url = self.feed.as_ref().map_or_else(String::new, |p| p.url.clone());
                let video = self.video.insert(video_page::State::new(*post, feed_url, feed_title, owner, locked, self.audio));
                let social = match &mut video.social {
                    Some(social) => social.open(&mut self.clients).map(Message::Social),
                    None => Task::none(),
                };
                // Without this the original is still there to watch, so a failure stays quiet.
                let resolutions = match video.dynamic_source() {
                    Some(source) => Task::perform(
                        async move {
                            let resolutions = fetch_resolutions(&source).await.unwrap_or_default();
                            (source, resolutions)
                        },
                        |(source, resolutions)| Message::ResolutionsLoaded { source, resolutions },
                    ),
                    None => Task::none(),
                };
                return Task::batch([social, resolutions, self.recommend()]);
            }
            Message::Recommendations(source, msg) => {
                let Some(state) = self.recommendations_mut(source) else { return Task::none() };
                let (task, thumbnails) = state.update(msg);
                return Task::batch([
                    task.map(move |m| Message::Recommendations(source, m)),
                    self.images.request(thumbnails).map(Message::Images),
                ]);
            }
            Message::RefreshHome => return self.discover(),
            Message::Explore(msg) => {
                if let Some(explore) = &mut self.explore {
                    return explore.update(msg).map(Message::Explore);
                }
            }
            Message::OpenExplored(index) => {
                let Some(item) = self.explore.as_ref().and_then(|e| e.items.get(index)).cloned() else { return Task::none() };
                return self.open_feed(item.url, item.feed.title.clone());
            }
            Message::ToggleFollowing => self.following_open = !self.following_open,
            Message::ToggleExplore => self.explore_open = !self.explore_open,
            Message::OpenRecommendation(source, index) => {
                let Some(rec) = self.recommendations_mut(source).and_then(|r| r.items.get(index)).cloned() else {
                    return Task::none();
                };
                // Members-only feeds need loading for this account (for its access tokens).
                if rec.feed.access.members_only() {
                    let task = self.open_feed(rec.feed_url.clone(), rec.feed.title.clone());
                    self.pending_video = rec.post.guid.clone();
                    return task;
                }
                // Otherwise show it right away, with its feed (from the cache) under it for
                // Back, and refresh that feed quietly.
                self.downloads_open = false;
                let mut page = feed_page::State::loading(rec.feed_url.clone(), rec.feed.title.clone(), self.is_followed(&rec.feed_url));
                page.status = feed_page::Status::Ready(Box::new((*rec.feed).clone()));
                self.feed = Some(page);
                self.pending_video = None;
                let open = self.update(Message::OpenVideo(Box::new(rec.post)));
                let (url, account) = (rec.feed_url, self.clients.account().cloned());
                let refresh = Task::perform(
                    async move {
                        let result = load_feed(url.clone(), account).await;
                        (url, result)
                    },
                    |(url, result)| Message::FeedLoaded { url, result },
                );
                return Task::batch([open, refresh]);
            }
            Message::ToggleRecommendations => self.recommendations_open = !self.recommendations_open,
            Message::Warm => return self.warm(),
            Message::Warmed => {}
            Message::Social(msg) => {
                if let Some(social) = self.video.as_mut().and_then(|v| v.social.as_mut()) {
                    return social.update(msg, &mut self.clients).map(Message::Social);
                }
            }
            Message::NeedAccount => {}
            Message::Player(player::Message::Download) => return self.press_download(),
            Message::Player(player::Message::ToggleFullscreen) => return self.set_fullscreen(!self.fullscreen),
            Message::ExitFullscreen => return self.set_fullscreen(false),
            Message::Player(msg) => {
                if let Some(Ok(player)) = self.video.as_mut().map(|v| v.player.as_mut()) {
                    let task = player.update(msg);
                    self.audio = player.audio();
                    return task.map(Message::Player);
                }
            }
            Message::ResolutionsLoaded { source, resolutions } => {
                if let Some(video) = &mut self.video {
                    video.set_resolutions(&source, &resolutions);
                }
            }
            Message::OpenDownloads => {
                self.video = None;
                self.feed = None;
                self.pending_video = None;
                self.downloads_open = true;
            }
            Message::Downloads(downloads::Message::Play(id)) => {
                if let Some(download) = self.downloads.get(&id) {
                    self.video = Some(video_page::State::downloaded(download, self.audio));
                }
            }
            Message::Downloads(msg) => {
                if let Some(e) = self.downloads.update(msg) {
                    self.error = Some(e);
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
            Message::DismissError => self.error = None,
        }
        Task::none()
    }

    /// The player's download button: starts this video's download, stops it, or once it's
    /// done, shows your downloads.
    fn press_download(&mut self) -> Task<Message> {
        let Some(video) = &self.video else { return Task::none() };
        let Some(id) = video.download_id() else { return Task::none() };
        if self.downloads.is_running(&id) {
            self.downloads.cancel(&id);
            Task::none()
        } else if self.downloads.is_finished(&id) {
            self.update(Message::OpenDownloads)
        } else {
            self.downloads.start(video.download_request()).map(Message::Downloads)
        }
    }

    fn download_button(&self, video: &video_page::State) -> player::DownloadButton {
        use player::DownloadButton;
        match video.download_id() {
            None => DownloadButton::Hidden,
            Some(id) if self.downloads.is_running(&id) => DownloadButton::Running(self.downloads.progress(&id)),
            Some(id) if self.downloads.is_finished(&id) => DownloadButton::Done,
            Some(_) => DownloadButton::Ready,
        }
    }

    pub fn sidebar(&self) -> Element<'_, Message> {
        let selected = self.feed.as_ref().map(|p| p.url.as_str());
        let running = self.downloads.running();
        let badge = (running > 0).then(|| ui::subtle(running.to_string()).into());
        let mut sidebar = column![
            ui::menu_item(icon::download(), "Downloads", self.downloads_open, badge, Message::OpenDownloads),
            iced::widget::space().height(ui::SPACING),
            feed_list::section("FOLLOWING", self.following_open, Message::ToggleFollowing),
        ]
        .spacing(6);
        if self.following_open {
            sidebar = sidebar.push(feed_list::view(&self.following, selected));
        }
        sidebar = sidebar.push(iced::widget::space().height(ui::SPACING)).push(feed_list::section(
            "EXPLORE",
            self.explore_open,
            Message::ToggleExplore,
        ));
        if let (true, Some(explore)) = (self.explore_open, &self.explore) {
            sidebar = sidebar.push(explore.view(selected));
        }
        sidebar.into()
    }

    pub fn fullscreen_view(&self) -> Element<'_, Message> {
        let page = self.video.as_ref().and_then(|video| video.fullscreen(self.download_button(video)));
        container(page.unwrap_or_else(|| row![].into())).width(Fill).height(Fill).into()
    }

    pub fn content(&self) -> Element<'_, Message> {
        let page = match (&self.video, &self.feed) {
            (Some(video), _) => video.view(self.clients.account(), &self.images, self.recommendations_open, self.download_button(video)),
            (None, _) if self.downloads_open => self.downloads.view().map(Message::Downloads),
            (None, Some(feed)) => feed.view(&self.images),
            (None, None) => match &self.home {
                Some(home) => home.page(&self.images),
                None => home::view(!self.following.is_empty()),
            },
        };

        let mut content = column![self.toolbar()].spacing(ui::SPACING + 4);
        if let Some(e) = &self.error {
            content = content.push(ui::error_banner(e, Message::DismissError));
        }
        container(content.push(page)).padding(ui::PAGE_PADDING).width(Fill).height(Fill).into()
    }

    fn toolbar(&self) -> Element<'_, Message> {
        let back = match (&self.video, &self.feed) {
            (Some(_), _) if self.downloads_open => Some("Back to Downloads".to_string()),
            (None, _) if self.downloads_open => Some("Back".to_string()),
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
