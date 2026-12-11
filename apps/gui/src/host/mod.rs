//! Host mode: run a host and publish to it.
//!
//! Everything except starting/stopping a local server goes through the host's management API
//! (`srv_core::api::ApiClient`), so a remote host works exactly like the local one. Each page
//! is a file with its own state, messages, update and view; this file holds what they share
//! (connection, client, server status, feeds and the selected feed) and the sidebar.
use iced::{
    Alignment::Center,
    Element,
    Length::Fill,
    Subscription, Task,
    widget::{button, column, container, pick_list, row, rule},
};
use srv_core::{
    Error,
    account::Account,
    api::{
        ApiClient,
        feeds::FeedInfo,
        server::ServerStatus,
    },
    host::{
        HostConfig,
        connection::Connection,
        daemon::{self, ControlFile, LocalStatus},
    },
};
use std::{fmt, path::PathBuf, time::Duration};

mod access;
mod feed;
mod links;
mod server;
mod settings;
mod upload;
mod videos;


use crate::{icon, ui};

const POLL_INTERVAL: Duration = Duration::from_secs(2);

/// Shown when the local server binary is out of date with this app.
pub const OTHER_BUILD: &str = "The running server is a different version from this app, so some features may fail. \
    Install the same version of both, then restart the server.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Videos,
    Upload,
    Feed,
    Access,
    Server,
    Settings,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ServerState {
    Unknown,
    Stopped,
    /// Crashed or was killed, leaving its control file behind.
    Stale,
    /// `control` is only for the local server, and `status` only for admins.
    Running { control: Option<ControlFile>, status: Option<ServerStatus> },
    /// A remote host that isn't answering.
    Unreachable(String),
}

impl ServerState {
    pub fn is_running(&self) -> bool {
        matches!(self, Self::Running { .. })
    }

    /// Running, but built from different code than this app (see `srv_core::BUILD_ID`).
    /// Only meaningful for the local server: remote hosts run whatever they run.
    pub fn is_other_build(&self) -> bool {
        matches!(self, Self::Running { control: Some(control), .. } if control.build != srv_core::BUILD_ID)
    }

    fn color(&self) -> iced::Color {
        match self {
            Self::Running { .. } => ui::GREEN,
            Self::Stale | Self::Unreachable(_) => ui::RED,
            Self::Stopped => ui::GRAY,
            Self::Unknown => ui::AMBER,
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Self::Running { .. } => "Running",
            Self::Stopped => "Stopped",
            Self::Stale => "Stopped unexpectedly",
            Self::Unreachable(_) => "Not reachable",
            Self::Unknown => "Checking…",
        }
    }
}

/// A feed in the sidebar picker.
#[derive(Debug, Clone, PartialEq)]
pub struct FeedChoice {
    slug: String,
    title: String,
}

impl fmt::Display for FeedChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.title)
    }
}

/// What pages get to read.
pub struct Ctx<'a> {
    pub client: Option<&'a ApiClient>,
    pub account: Option<&'a Account>,
    pub connection: &'a Connection,
    /// The effective config of the local host (env overrides applied).
    pub config: &'a HostConfig,
    pub server: &'a ServerState,
    pub feed: Option<&'a FeedInfo>,
}

/// State every page reads, kept apart from the pages so they can be updated while it's lent.
struct Shared {
    connection: Connection,
    config: HostConfig,
    account: Option<Account>,
    client: Option<ApiClient>,
    server: ServerState,
    feeds: Vec<FeedInfo>,
    selected: Option<String>,
}

impl Shared {
    fn ctx(&self) -> Ctx<'_> {
        Ctx {
            client: self.client.as_ref(),
            account: self.account.as_ref(),
            connection: &self.connection,
            config: &self.config,
            server: &self.server,
            feed: self.selected_feed(),
        }
    }

    fn selected_feed(&self) -> Option<&FeedInfo> {
        let slug = self.selected.as_deref()?;
        self.feeds.iter().find(|f| f.slug == slug)
    }
}

pub struct HostMode {
    page: Page,
    shared: Shared,
    polling: bool,
    error: Option<String>,
    server_page: server::State,
    settings_page: settings::State,
    feed_page: feed::State,
    videos_page: videos::State,
    upload_page: upload::State,
    access_page: access::State,
}

#[derive(Debug, Clone)]
pub enum Message {
    Navigate(Page),
    SelectFeed(FeedChoice),
    NewFeed,
    Tick,
    Polled(ServerState),
    /// Reload the feed list, then select `slug` if given.
    ReloadFeeds(Option<String>),
    FeedsLoaded(Result<Vec<FeedInfo>, String>, Option<String>),
    /// The connection or the local config changed: rebuild the client and check again.
    Reconnect,
    DismissError,
    /// Handled by the app: opens the account menu.
    NeedAccount,
    Server(server::Message),
    Settings(settings::Message),
    Feed(feed::Message),
    Videos(videos::Message),
    Access(access::Message),
    Upload(upload::Message),
}

impl HostMode {
    pub fn new() -> Self {
        let connection = Connection::load();
        let (config, error) = match HostConfig::load(None) {
            Ok(config) => (config, None),
            Err(e) => (HostConfig::default(), Some(format!("Could not read the host config: {e}"))),
        };
        Self {
            page: Page::Server,
            settings_page: settings::State::new(&connection),
            shared: Shared {
                connection,
                config,
                account: None,
                client: None,
                server: ServerState::Unknown,
                feeds: Vec::new(),
                selected: None,
            },
            polling: false,
            error,
            server_page: server::State::default(),
            feed_page: feed::State::default(),
            videos_page: videos::State::default(),
            access_page: access::State::default(),
            upload_page: upload::State::default(),
        }
    }

    pub fn set_account(&mut self, account: Option<Account>) -> Task<Message> {
        self.shared.account = account;
        Task::done(Message::Reconnect)
    }

    /// The host to manage was chosen somewhere other than on the settings page.
    pub fn connection_changed(&mut self) -> Task<Message> {
        self.shared.connection = Connection::load();
        self.settings_page = settings::State::new(&self.shared.connection);
        Task::done(Message::Reconnect)
    }

    pub fn is_uploading(&self) -> bool {
        self.upload_page.is_uploading()
    }

    pub fn cancel_upload(&mut self) {
        self.upload_page.cancel();
    }

    fn ctx(&self) -> Ctx<'_> {
        self.shared.ctx()
    }

    fn selected_feed(&self) -> Option<&FeedInfo> {
        self.shared.selected_feed()
    }

    fn reconnect(&mut self) {
        if let Ok(config) = HostConfig::load(None) {
            self.shared.config = config;
        }
        let config = &self.shared.config;
        let connection = &self.shared.connection;
        let client = self.shared.account.clone().map(|account| match connection {
            Connection::Local => ApiClient::local(&daemon::local_url(config), account, &config.public_url),
            Connection::Remote(url) => ApiClient::new(url, account),
        });
        self.shared.client = match client {
            Some(Ok(client)) => Some(client),
            Some(Err(e)) => {
                self.error = Some(e.to_string());
                None
            }
            None => None,
        };
        self.shared.server = ServerState::Unknown;
        self.shared.feeds.clear();
    }

    fn poll(&mut self) -> Task<Message> {
        if self.polling {
            return Task::none();
        }
        self.polling = true;
        Task::perform(poll(self.shared.connection.clone(), self.shared.config.clone(), self.shared.client.clone()), Message::Polled)
    }

    fn load_feeds(&self, select: Option<String>) -> Task<Message> {
        let Some(client) = self.shared.client.clone() else { return Task::none() };
        Task::perform(async move { client.list_feeds().await.map_err(|e| e.to_string()) }, move |r| {
            Message::FeedsLoaded(r, select.clone())
        })
    }

    /// Lets pages react to the selected feed changing.
    fn feed_changed(&mut self) -> Task<Message> {
        if let Some(feed) = self.selected_feed().cloned() {
            self.feed_page.edit(&feed);
        } else {
            self.feed_page.start_create();
        }
        let ctx = self.shared.ctx();
        Task::batch([self.videos_page.load(&ctx), self.access_page.load(&ctx)])
    }

    pub fn update(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::Navigate(page) => {
                self.page = page;
                if page == Page::Videos {
                    return self.videos_page.load(&self.shared.ctx());
                }
                if page == Page::Access {
                    return self.access_page.load(&self.shared.ctx());
                }
                if page == Page::Feed
                    && let Some(feed) = self.selected_feed().cloned()
                {
                    self.feed_page.edit(&feed);
                }
            }
            Message::SelectFeed(choice) => {
                self.shared.selected = Some(choice.slug);
                return self.feed_changed();
            }
            Message::NewFeed => {
                self.feed_page.start_create();
                self.page = Page::Feed;
            }
            Message::Tick => return self.poll(),
            Message::Polled(state) => {
                self.polling = false;
                let came_up = state.is_running() && !self.shared.server.is_running();
                if !state.is_running() {
                    self.shared.feeds.clear();
                }
                self.shared.server = state;
                if came_up {
                    return self.load_feeds(None);
                }
            }
            Message::ReloadFeeds(select) => return self.load_feeds(select),
            Message::FeedsLoaded(Ok(feeds), select) => {
                self.shared.feeds = feeds;
                let keep = select.or(self.shared.selected.take()).filter(|s| self.shared.feeds.iter().any(|f| &f.slug == s));
                self.shared.selected = keep.or_else(|| self.shared.feeds.first().map(|f| f.slug.clone()));
                return self.feed_changed();
            }
            Message::FeedsLoaded(Err(e), _) => self.error = Some(format!("Could not load feeds: {e}")),
            Message::Reconnect => {
                self.reconnect();
                self.polling = false;
                return self.poll();
            }
            Message::DismissError => self.error = None,
            Message::NeedAccount => {}
            Message::Server(msg) => return self.server_page.update(msg, &self.shared.ctx()),
            Message::Settings(msg) => {
                let (task, saved) = self.settings_page.update(msg, &self.shared.ctx());
                if let Some(connection) = saved {
                    self.shared.connection = connection;
                    return Task::batch([task, Task::done(Message::Reconnect)]);
                }
                return task;
            }
            Message::Feed(msg) => return self.feed_page.update(msg, &self.shared.ctx()),
            Message::Videos(msg) => return self.videos_page.update(msg, &self.shared.ctx()),
            Message::Access(msg) => return self.access_page.update(msg, &self.shared.ctx()),
            Message::Upload(msg) => return self.upload_page.update(msg, &self.shared.ctx()),
        }
        Task::none()
    }

    /// Polls the server while host mode is on screen, or an upload needs watching.
    pub fn subscription(&self, visible: bool) -> Subscription<Message> {
        if visible || self.is_uploading() {
            iced::time::every(POLL_INTERVAL).map(|_| Message::Tick)
        } else {
            Subscription::none()
        }
    }

    pub fn sidebar(&self) -> Element<'_, Message> {
        let choices: Vec<FeedChoice> =
            self.shared.feeds.iter().map(|f| FeedChoice { slug: f.slug.clone(), title: f.fields.title.clone() }).collect();
        let selected = self.selected_feed().map(|f| FeedChoice { slug: f.slug.clone(), title: f.fields.title.clone() });
        let can_create = self.shared.server.is_running();

        let picker = row![
            pick_list(choices, selected, Message::SelectFeed).placeholder("No feeds yet").width(Fill),
            button(ui::glyph(icon::plus())).on_press_maybe(can_create.then_some(Message::NewFeed)),
        ]
        .spacing(6)
        .align_y(Center);

        let item = |icon, label, page| ui::menu_item(icon, label, self.page == page, None, Message::Navigate(page));
        column![
            ui::subtle("POSTING TO"),
            picker,
            rule::horizontal(1),
            item(icon::film(), "Videos", Page::Videos),
            item(icon::upload(), "New video", Page::Upload),
            item(icon::rss(), "Feed", Page::Feed),
            item(icon::shield(), "Access", Page::Access),
            ui::menu_item(
                icon::server(),
                "Server",
                self.page == Page::Server,
                Some(ui::dot(self.shared.server.color()).into()),
                Message::Navigate(Page::Server),
            ),
            item(icon::settings(), "Settings", Page::Settings),
        ]
        .spacing(6)
        .into()
    }

    pub fn content(&self) -> Element<'_, Message> {
        let ctx = self.ctx();
        let page = match self.page {
            Page::Server => self.server_page.view(ctx),
            Page::Settings => self.settings_page.view(ctx),
            page => self.gate(page).unwrap_or_else(|| match page {
                Page::Feed => self.feed_page.view(ctx),
                Page::Videos => self.videos_page.view(ctx),
                Page::Access => self.access_page.view(ctx),
                _ => self.upload_page.view(ctx),
            }),
        };
        let mut content = column![].spacing(ui::SPACING);
        if let Some(e) = &self.error {
            content = content.push(ui::error_banner(e, Message::DismissError));
        }
        if self.shared.connection.is_local() && self.shared.server.is_other_build() {
            content = content.push(ui::notice(icon::alert(), OTHER_BUILD));
        }
        container(content.push(page)).padding(ui::PAGE_PADDING).width(Fill).height(Fill).into()
    }

    /// Pages that need the API show what's missing instead. An upload in progress is always
    /// shown, so it can be watched or cancelled.
    fn gate(&self, page: Page) -> Option<Element<'_, Message>> {
        if page == Page::Upload && self.is_uploading() {
            return None;
        }
        if self.shared.account.is_none() {
            return Some(ui::empty_state(
                icon::user(),
                "Hosting needs an account: create or import one",
                Some(("Choose an account", Message::NeedAccount)),
            ));
        }
        if !self.shared.server.is_running() {
            let message = if self.shared.connection.is_local() {
                "The server isn't running"
            } else {
                "Can't reach the host"
            };
            return Some(ui::empty_state(icon::server(), message, Some(("Go to Server", Message::Navigate(Page::Server)))));
        }
        let creating = page == Page::Feed && self.feed_page.is_creating();
        if self.shared.feeds.is_empty() && !creating {
            return Some(ui::empty_state(icon::rss(), "Create your first feed to post to", Some(("New feed", Message::NewFeed))));
        }
        None
    }
}

const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp"];

/// Opens the file dialog for one file of the given kind.
async fn pick_file(title: &str, filter: &str, extensions: &[&str]) -> Option<PathBuf> {
    rfd::AsyncFileDialog::new()
        .set_title(title)
        .add_filter(filter, extensions)
        .pick_file()
        .await
        .map(|f| f.path().to_path_buf())
}

async fn pick_image(title: &str) -> Option<PathBuf> {
    pick_file(title, "Images", IMAGE_EXTENSIONS).await
}

/// Checks a picked image the way the host will (type and size), so a bad file is caught
/// before anything uploads. `what` names it in the error ("thumbnail").
fn check_image(path: &std::path::Path, what: &str) -> Result<(), String> {
    let size = std::fs::metadata(path).map_err(|e| format!("Can't read {}: {e}", path.display()))?.len();
    if size > srv_core::protocol::MAX_IMAGE_BYTES as u64 {
        return Err(format!("The {what} is {}; the limit is {}", ui::human_size(size), ui::human_size(srv_core::protocol::MAX_IMAGE_BYTES as u64)));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("Can't read {}: {e}", path.display()))?;
    srv_core::host::image::validate(&bytes, what).map(|_| ()).map_err(|e| e.to_string())
}

async fn poll(connection: Connection, config: HostConfig, client: Option<ApiClient>) -> ServerState {
    match connection {
        Connection::Local => match daemon::local_status(&config).await {
            Ok(LocalStatus::Stopped) => ServerState::Stopped,
            Ok(LocalStatus::Stale(_)) => ServerState::Stale,
            Ok(LocalStatus::Running(control)) => {
                let status = match &client {
                    Some(c) => c.status().await.ok(),
                    None => None,
                };
                ServerState::Running { control, status }
            }
            Err(e) => ServerState::Unreachable(e.to_string()),
        },
        Connection::Remote(_) => match &client {
            None => ServerState::Unknown,
            Some(c) => match c.status().await {
                Ok(status) => ServerState::Running { control: None, status: Some(status) },
                // It's there, but only tells admins more than that.
                Err(Error::Forbidden(_) | Error::Unauthorized(_)) => ServerState::Running { control: None, status: None },
                Err(e) => ServerState::Unreachable(e.to_string()),
            },
        },
    }
}
