//! srv's desktop app. The upper-left button switches between watch mode (feeds you follow)
//! and host mode (running a host and publishing to it). Both modes keep their state while
//! the other is shown, so an upload carries on while you watch.
use iced::{
    Alignment::Center,
    Element,
    Length::{Fill, Fixed},
    Subscription, Task, Theme,
    widget::{button, column, container, row, scrollable, text},
    window,
};
mod account;
mod host;
mod icon;
mod theme;
mod top_bar;
mod transfer;
mod ui;
mod watch;

use top_bar::{TopBar, TopBarAction};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppMode {
    Watch,
    Host,
}

struct App {
    top_bar: TopBar,
    mode: AppMode,
    account: account::AccountState,
    watch: watch::WatchMode,
    host: host::HostMode,
    /// Set while asking whether to quit during an upload.
    confirm_close: Option<window::Id>,
    sidebar_open: bool,
    theme: Theme,
}

#[derive(Debug, Clone)]
enum Message {
    TopBar(TopBarAction),
    Watch(watch::Message),
    Host(host::Message),
    Account(account::Message),
    CloseRequested(window::Id),
    CloseAnswered(bool),
}

fn main() -> iced::Result {
    iced::application(App::new, App::update, App::view)
        .subscription(App::subscription)
        .exit_on_close_request(false)
        .theme(App::theme)
        .title("srv")
        .font(icon::FONT)
        .run()
}

impl App {
    fn new() -> (Self, Task<Message>) {
        let mut app = Self {
            top_bar: TopBar::new(),
            mode: AppMode::Watch,
            account: account::AccountState::default(),
            watch: watch::WatchMode::new(),
            host: host::HostMode::new(),
            confirm_close: None,
            sidebar_open: true,
            theme: theme::load(),
        };
        let warm = app.watch.start().map(Message::Watch);
        (app, Task::batch([account::load().map(Message::Account), warm]))
    }

    fn update(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::TopBar(TopBarAction::Close) => {
                window::latest().and_then(|id| Task::done(Message::CloseRequested(id)))
            }
            Message::TopBar(TopBarAction::Minimize) => window::latest().and_then(|id| window::minimize(id, true)),
            Message::TopBar(TopBarAction::ToggleMaximize) => window::latest().and_then(window::toggle_maximize),
            Message::TopBar(TopBarAction::ToggleSidebar) => {
                self.sidebar_open = !self.sidebar_open;
                Task::none()
            }
            Message::TopBar(TopBarAction::ChangeTheme(theme)) => {
                // The theme still applies to this run if it can't be saved.
                if let Err(e) = theme::save(&theme) {
                    eprintln!("Could not save the theme: {e}");
                }
                self.theme = theme;
                Task::none()
            }
            Message::TopBar(TopBarAction::ChangeAppMode(mode)) => {
                self.mode = mode;
                self.account.close_page();
                if mode == AppMode::Host {
                    return Task::done(Message::Host(host::Message::Tick));
                }
                Task::none()
            }
            Message::Watch(watch::Message::NeedAccount) | Message::Host(host::Message::NeedAccount) => {
                self.account.open_menu();
                Task::none()
            }
            Message::Watch(msg) => self.watch.update(msg).map(Message::Watch),
            Message::Host(msg) => self.host.update(msg).map(Message::Host),
            // Feeds, accounts or a host arrived from another device, so everything looks again.
            Message::Account(account::Message::Transfer(transfer::Message::Saved(Ok(saved)))) => {
                let shown = self.account.update(account::Message::Transfer(transfer::Message::Saved(Ok(saved)))).map(Message::Account);
                let watch = self.watch.follows_changed().map(Message::Watch);
                let host = if saved.host { self.host.connection_changed().map(Message::Host) } else { Task::none() };
                Task::batch([shown, account::load().map(Message::Account), watch, host])
            }
            Message::Account(msg) => {
                let before = self.account.active().map(|a| (a.fingerprint(), a.username.clone()));
                let task = self.account.update(msg).map(Message::Account);
                let after = self.account.active().map(|a| (a.fingerprint(), a.username.clone()));
                if before == after {
                    return task;
                }
                let active = self.account.active().cloned();
                let mut tasks = vec![task, self.watch.set_account(active.clone()).map(Message::Watch)];
                // Only a different key matters to host mode; a rename would just reconnect it.
                if before.map(|b| b.0) != after.map(|a| a.0) {
                    tasks.push(self.host.set_account(active).map(Message::Host));
                }
                Task::batch(tasks)
            }
            Message::CloseRequested(id) => {
                if self.host.is_uploading() {
                    self.confirm_close = Some(id);
                    Task::none()
                } else {
                    window::close(id)
                }
            }
            Message::CloseAnswered(quit) => match self.confirm_close.take() {
                Some(id) if quit => {
                    self.host.cancel_upload();
                    window::close(id)
                }
                _ => Task::none(),
            },
        }
    }

    fn theme(&self) -> Theme {
        self.theme.clone()
    }

    fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            window::close_requests().map(Message::CloseRequested),
            self.host.subscription(self.mode == AppMode::Host).map(Message::Host),
            self.watch.subscription().map(Message::Watch),
        ])
    }

    fn view(&self) -> Element<'_, Message> {
        let mode_sidebar = match self.mode {
            AppMode::Watch => self.watch.sidebar().map(Message::Watch),
            AppMode::Host => self.host.sidebar().map(Message::Host),
        };
        let sidebar = container(
            column![
                scrollable(mode_sidebar).height(Fill),
                self.account.panel().map(Message::Account),
            ]
            .spacing(ui::SPACING),
        )
        .width(Fixed(ui::SIDEBAR_WIDTH))
        .height(Fill)
        .padding(10)
        .style(container::bordered_box);

        let fullscreen = self.mode == AppMode::Watch && self.watch.is_fullscreen();
        let content = if fullscreen {
            self.watch.fullscreen_view().map(Message::Watch)
        } else if self.account.is_page_open() {
            self.account.page().map(Message::Account)
        } else {
            match self.mode {
                AppMode::Watch => self.watch.content().map(Message::Watch),
                AppMode::Host => self.host.content().map(Message::Host),
            }
        };

        let mut main = column![].height(Fill).width(Fill);
        if self.confirm_close.is_some() {
            main = main.push(
                container(
                    row![
                        ui::glyph(icon::alert()).color(ui::AMBER),
                        text("A video is still uploading. Quit and cancel the upload?").width(Fill),
                        button(text("Quit")).style(button::danger).on_press(Message::CloseAnswered(true)),
                        button(text("Keep uploading")).on_press(Message::CloseAnswered(false)),
                    ]
                    .spacing(10)
                    .align_y(Center),
                )
                .padding(10)
                .style(container::bordered_box),
            );
        }
        main = main.push(content);
        if fullscreen {
            return main.into();
        }

        let body = if self.sidebar_open { row![sidebar, main] } else { row![main] };
        column![self.top_bar.view(&self.mode, self.sidebar_open, &self.theme).map(Message::TopBar), body.height(Fill)].into()
    }
}
