//! The Settings page: which host to manage, and (for this computer's host) its `host.json`.
use iced::{
    Alignment::Center,
    Element,
    Length::Fill,
    Task,
    widget::{button, column, radio, row, scrollable, text, text_input},
};
use srv_core::{account, host::HostConfig};
use std::path::PathBuf;

use super::{Ctx, connection::Connection};
use crate::{icon, ui};

const MIB: u64 = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Location {
    Local,
    Remote,
}

#[derive(Debug)]
pub struct State {
    location: Location,
    remote_url: String,
    public_url: String,
    bind: String,
    port: String,
    data_dir: String,
    daemon_bin: String,
    max_upload_mib: String,
    admins: Vec<String>,
    load_error: Option<String>,
    notice: Option<Result<String, String>>,
}

#[derive(Debug, Clone)]
pub enum Message {
    Location(Location),
    RemoteUrl(String),
    PublicUrl(String),
    Bind(String),
    Port(String),
    DataDir(String),
    DaemonBin(String),
    MaxUpload(String),
    AddMe,
    RemoveAdmin(usize),
    Save,
    Revert,
}

fn wrap(msg: Message) -> super::Message {
    super::Message::Settings(msg)
}

fn path_text(path: &Option<PathBuf>) -> String {
    path.as_ref().map(|p| p.display().to_string()).unwrap_or_default()
}

impl State {
    pub fn new(connection: &Connection) -> Self {
        let mut state = Self {
            location: Location::Local,
            remote_url: String::new(),
            public_url: String::new(),
            bind: String::new(),
            port: String::new(),
            data_dir: String::new(),
            daemon_bin: String::new(),
            max_upload_mib: String::new(),
            admins: Vec::new(),
            load_error: None,
            notice: None,
        };
        state.reload(connection);
        state
    }

    /// Fills the form from what's saved, ignoring env overrides so they're never written back.
    fn reload(&mut self, connection: &Connection) {
        match connection {
            Connection::Local => self.location = Location::Local,
            Connection::Remote(url) => {
                self.location = Location::Remote;
                self.remote_url = url.clone();
            }
        }
        let saved = match HostConfig::load_saved() {
            Ok(saved) => saved,
            Err(e) => {
                self.load_error = Some(format!("Could not read host.json: {e}"));
                HostConfig::default()
            }
        };
        self.public_url = saved.public_url;
        self.bind = saved.server.bind;
        self.port = saved.server.port.to_string();
        self.data_dir = path_text(&saved.data_dir);
        self.daemon_bin = path_text(&saved.daemon_bin);
        self.max_upload_mib = (saved.max_upload_bytes / MIB).to_string();
        self.admins = saved.admins;
    }

    fn connection(&self) -> Connection {
        match self.location {
            Location::Local => Connection::Local,
            Location::Remote => Connection::Remote(self.remote_url.trim().trim_end_matches('/').to_string()),
        }
    }

    fn build_config(&self) -> Result<HostConfig, String> {
        let mut config = HostConfig::load_saved().map_err(|e| e.to_string())?;
        let optional_path = |s: &str| Some(PathBuf::from(s.trim())).filter(|p| !p.as_os_str().is_empty());
        config.public_url = self.public_url.trim().trim_end_matches('/').to_string();
        config.server.bind = self.bind.trim().to_string();
        config.server.port = self.port.trim().parse().map_err(|_| "The port must be a number from 1 to 65535".to_string())?;
        config.data_dir = optional_path(&self.data_dir);
        config.daemon_bin = optional_path(&self.daemon_bin);
        let mib: u64 = self.max_upload_mib.trim().parse().map_err(|_| "The upload limit must be a whole number of MiB".to_string())?;
        config.max_upload_bytes = mib * MIB;
        config.admins = self.admins.clone();
        if !config.public_url.starts_with("http://") && !config.public_url.starts_with("https://") {
            return Err("The public URL must start with http:// or https://".into());
        }
        Ok(config)
    }

    /// Returns the connection to switch to when the user saves.
    pub fn update(&mut self, msg: Message, ctx: &Ctx) -> (Task<super::Message>, Option<Connection>) {
        match msg {
            Message::Location(l) => self.location = l,
            Message::RemoteUrl(v) => self.remote_url = v,
            Message::PublicUrl(v) => self.public_url = v,
            Message::Bind(v) => self.bind = v,
            Message::Port(v) => self.port = v,
            Message::DataDir(v) => self.data_dir = v,
            Message::DaemonBin(v) => self.daemon_bin = v,
            Message::MaxUpload(v) => self.max_upload_mib = v,
            Message::AddMe => {
                if let Some(fp) = ctx.account.map(|a| a.fingerprint())
                    && !self.admins.contains(&fp)
                {
                    self.admins.push(fp);
                }
            }
            Message::RemoveAdmin(i) => {
                if i < self.admins.len() {
                    self.admins.remove(i);
                }
            }
            Message::Revert => {
                self.reload(ctx.connection);
                self.notice = None;
            }
            Message::Save => {
                let connection = self.connection();
                let result = (|| {
                    if let Connection::Remote(url) = &connection
                        && url.is_empty()
                    {
                        return Err("Enter the remote host's URL".to_string());
                    }
                    if connection.is_local() {
                        self.build_config()?.save().map_err(|e| e.to_string())?;
                    }
                    connection.save().map_err(|e| e.to_string())
                })();
                self.notice = Some(result.map(|()| {
                    if connection.is_local() && ctx.server.is_running() {
                        "Saved. Restart the server to apply the changes.".into()
                    } else {
                        "Saved".into()
                    }
                }));
                if matches!(self.notice, Some(Ok(_))) {
                    return (Task::none(), Some(connection));
                }
            }
        }
        (Task::none(), None)
    }

    pub fn view<'a>(&'a self, ctx: Ctx<'a>) -> Element<'a, super::Message> {
        let location = column![
            text("Host").size(18),
            radio("This computer", Location::Local, Some(self.location), |l| wrap(Message::Location(l))),
            radio("A remote host", Location::Remote, Some(self.location), |l| wrap(Message::Location(l))),
        ]
        .spacing(8);

        let mut page = column![ui::heading("Settings"), location].spacing(ui::SPACING + 4).max_width(720);
        if let Some(e) = &self.load_error {
            page = page.push(ui::notice(icon::alert(), e.as_str()));
        }

        match self.location {
            Location::Remote => {
                page = page.push(ui::field(
                    "Host URL",
                    text_input("https://videos.example.com", &self.remote_url).on_input(|v| wrap(Message::RemoteUrl(v))),
                ));
                page = page.push(ui::subtle(
                    "Remote hosts must use https. Its admin adds your account by fingerprint with `srv-host admin add`.",
                ));
            }
            Location::Local => {
                let input = |placeholder, value: &'a str, msg: fn(String) -> Message| {
                    text_input(placeholder, value).on_input(move |v| wrap(msg(v)))
                };
                page = page
                    .push(text("This computer's host").size(18))
                    .push(ui::field("Public URL (how viewers reach you)", input("https://videos.example.com", &self.public_url, Message::PublicUrl)))
                    .push(
                        row![
                            ui::field("Listen address", input("127.0.0.1", &self.bind, Message::Bind)),
                            ui::field("Port", input("8080", &self.port, Message::Port)),
                        ]
                        .spacing(ui::SPACING),
                    )
                    .push(ui::subtle("Use 0.0.0.0 to accept connections from other machines."))
                    .push(ui::field("Upload limit (MiB)", input("10240", &self.max_upload_mib, Message::MaxUpload)))
                    .push(ui::field("Data folder (blank for the default)", input("", &self.data_dir, Message::DataDir)))
                    .push(ui::field("srv-daemon program (blank to find it automatically)", input("", &self.daemon_bin, Message::DaemonBin)))
                    .push(self.admins_view(ctx));

                let overrides = HostConfig::env_overrides();
                if !overrides.is_empty() {
                    page = page.push(ui::notice(
                        icon::alert(),
                        format!("These environment variables override what's saved here: {}", overrides.join(", ")),
                    ));
                }
            }
        }

        page = page.push(
            row![
                button(text("Save")).on_press(wrap(Message::Save)),
                button(text("Revert")).style(button::secondary).on_press(wrap(Message::Revert)),
            ]
            .spacing(8),
        );
        if let Some(notice) = &self.notice {
            page = page.push(match notice {
                Ok(m) => ui::notice(icon::check(), m.as_str()),
                Err(e) => ui::notice(icon::alert(), e.as_str()),
            });
        }
        scrollable(page).into()
    }

    fn admins_view<'a>(&'a self, ctx: Ctx<'a>) -> Element<'a, super::Message> {
        let me = ctx.account.map(|a| a.fingerprint());
        let rows = self.admins.iter().enumerate().map(|(i, fp)| {
            let label = if me.as_deref() == Some(fp.as_str()) { "(you)" } else { "" };
            row![
                text(account::short_fingerprint(fp)).font(iced::Font::MONOSPACE).width(Fill),
                ui::subtle(label),
                button(ui::glyph(icon::trash())).style(button::text).on_press(wrap(Message::RemoveAdmin(i))),
            ]
            .spacing(8)
            .align_y(Center)
            .into()
        });
        let mut admins = column![text("Admins").size(16), ui::subtle("Admins can start and stop the server and create feeds.")]
            .spacing(6)
            .extend(rows);
        if me.is_some_and(|fp| !self.admins.contains(&fp)) {
            admins = admins.push(ui::icon_button(icon::plus(), "Add my account", Some(wrap(Message::AddMe))));
        }
        admins.into()
    }
}
