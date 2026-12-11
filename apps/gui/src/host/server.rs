//! The Server page: status, start/stop/restart (local hosts), and the daemon's log.
use iced::{
    Alignment::Center,
    Element,
    Length::{Fill, Fixed},
    Task,
    widget::{column, container, row, scrollable, text},
};
use srv_core::{
    account,
    api::ApiClient,
    host::{HostConfig, daemon},
};

use super::{Ctx, ServerState};
use crate::{icon, ui};

const LOG_LINES: usize = 200;

#[derive(Debug, Default)]
pub struct State {
    busy: Option<&'static str>,
    notice: Option<Result<String, String>>,
    log: Vec<String>,
}

#[derive(Debug, Clone)]
pub enum Message {
    Start,
    Stop,
    Restart,
    Done(Result<String, String>),
    RefreshLog,
    Log(Vec<String>),
}

fn wrap(msg: Message) -> super::Message {
    super::Message::Server(msg)
}

impl State {
    pub fn update(&mut self, msg: Message, ctx: &Ctx) -> Task<super::Message> {
        let fingerprint = ctx.account.map(|a| a.fingerprint());
        match msg {
            Message::Start => {
                let Some(fp) = fingerprint else { return Task::none() };
                self.busy = Some("Starting…");
                return Task::perform(start(fp), |r| wrap(Message::Done(r)));
            }
            Message::Stop => {
                let Some(client) = ctx.client.cloned() else { return Task::none() };
                self.busy = Some("Stopping…");
                return Task::perform(
                    async move { stop(client).await.map(|()| "Stopped".to_string()) },
                    |r| wrap(Message::Done(r)),
                );
            }
            Message::Restart => {
                let (Some(client), Some(fp)) = (ctx.client.cloned(), fingerprint) else { return Task::none() };
                self.busy = Some("Restarting…");
                return Task::perform(
                    async move {
                        stop(client).await?;
                        start(fp).await.map(|_| "Restarted".to_string())
                    },
                    |r| wrap(Message::Done(r)),
                );
            }
            Message::Done(result) => {
                self.busy = None;
                self.notice = Some(result);
                return Task::batch([Task::done(super::Message::Reconnect), Task::done(wrap(Message::RefreshLog))]);
            }
            Message::RefreshLog => {
                let config = ctx.config.clone();
                return Task::perform(
                    async move { daemon::log_tail(&config, LOG_LINES).unwrap_or_default() },
                    |lines| wrap(Message::Log(lines)),
                );
            }
            Message::Log(lines) => self.log = lines,
        }
        Task::none()
    }

    pub fn view<'a>(&'a self, ctx: Ctx<'a>) -> Element<'a, super::Message> {
        let local = ctx.connection.is_local();
        let running = ctx.server.is_running();
        let idle = self.busy.is_none();

        let mut status = row![ui::dot(ctx.server.color()).size(14), text(ctx.server.label()).size(18)]
            .spacing(10)
            .align_y(Center);
        if let Some(busy) = self.busy {
            status = status.push(ui::subtle(busy));
        }

        let mut controls = row![].spacing(8);
        if local {
            let startable = matches!(ctx.server, ServerState::Stopped | ServerState::Stale);
            controls = controls
                .push(ui::icon_button(icon::play(), "Start", (idle && startable).then_some(wrap(Message::Start))))
                .push(ui::icon_button(icon::square(), "Stop", (idle && running).then_some(wrap(Message::Stop))))
                .push(ui::icon_button(icon::rotate_cw(), "Restart", (idle && running).then_some(wrap(Message::Restart))));
        }

        let address = match ctx.client {
            Some(c) => c.base_url().to_string(),
            None => daemon::local_url(ctx.config),
        };
        let mut details = column![detail("Address", address)].spacing(6);
        match ctx.server {
            ServerState::Running { control, status } => {
                let about = match (status, control) {
                    (Some(s), _) => Some((&s.version, s.uptime_secs)),
                    (None, Some(c)) => Some((&c.version, srv_core::unix_now().saturating_sub(c.started_at))),
                    (None, None) => None,
                };
                if let Some((version, uptime_secs)) = about {
                    details = details.push(detail("Version", version.clone())).push(detail("Uptime", ui::human_duration(uptime_secs)));
                }
                match status {
                    Some(s) => {
                        details = details
                            .push(detail("Public URL", s.public_url.clone()))
                            .push(detail("Process", format!("pid {}", s.pid)))
                            .push(detail("Content", format!("{} feeds, {} videos", s.feeds, s.videos)));
                    }
                    None => {
                        let fp = ctx.account.map(|a| a.fingerprint()).unwrap_or_default();
                        details = details.push(ui::notice(
                            icon::alert(),
                            format!(
                                "You aren't an admin of this host. On the server, run `srv-host admin add {}` and restart it.",
                                account::short_fingerprint(&fp)
                            ),
                        ));
                    }
                }
                if let Some(hint) = local.then(|| restart_hint(ctx.config, status.as_ref())).flatten() {
                    details = details.push(ui::notice(icon::rotate_cw(), hint));
                }
            }
            ServerState::Stale => {
                details = details.push(ui::notice(icon::alert(), "The server stopped without shutting down cleanly. Check the log below."));
            }
            ServerState::Unreachable(e) => details = details.push(ui::notice(icon::alert(), e.as_str())),
            ServerState::Stopped | ServerState::Unknown => {}
        }

        let mut page = column![ui::heading("Server"), status, controls, container(details).padding(12).style(container::rounded_box).width(Fill)]
            .spacing(ui::SPACING + 4);
        if let Some(notice) = &self.notice {
            page = page.push(match notice {
                Ok(m) => ui::notice(icon::check(), m.as_str()),
                Err(e) => ui::notice(icon::alert(), e.as_str()),
            });
        }
        if local {
            let lines = column(self.log.iter().map(|l| text(l).font(iced::Font::MONOSPACE).size(12).into()));
            page = page
                .push(row![text("Log").size(18).width(Fill), ui::icon_button(icon::rotate_cw(), "Refresh", Some(wrap(Message::RefreshLog)))].align_y(Center))
                .push(
                    container(scrollable(lines).anchor_bottom().height(Fixed(260.0)).width(Fill))
                        .padding(8)
                        .style(container::bordered_box),
                );
        } else {
            page = page.push(ui::subtle("This host runs elsewhere, so it's started and stopped on that machine."));
        }
        scrollable(page).into()
    }
}

fn detail<'a>(label: &'a str, value: String) -> Element<'a, super::Message> {
    row![text(label).width(Fixed(110.0)).color(ui::GRAY), text(value)].spacing(8).into()
}

/// Whether the saved settings differ from what the running server uses.
fn restart_hint(saved: &HostConfig, running: Option<&srv_core::api::server::ServerStatus>) -> Option<&'static str> {
    let running = running?;
    let saved = HostConfig::load(None).unwrap_or_else(|_| saved.clone());
    let differs = saved.public_url != running.public_url || saved.server.port != running.port || saved.server.bind != running.bind;
    differs.then_some("Settings changed since the server started. Restart it to apply them.")
}

/// Makes this account an admin (local access is trust enough), then starts the daemon.
async fn start(fingerprint: String) -> Result<String, String> {
    let added = daemon::ensure_admin(&fingerprint).map_err(|e| e.to_string())?;
    let config = HostConfig::load(None).map_err(|e| e.to_string())?;
    daemon::start(&config).await.map_err(|e| e.to_string())?;
    Ok(if added { "Started. Your account is now an admin of this host." } else { "Started" }.into())
}

async fn stop(client: ApiClient) -> Result<(), String> {
    client.shutdown().await.map_err(|e| e.to_string())?;
    let config = HostConfig::load(None).map_err(|e| e.to_string())?;
    daemon::wait_stopped(&config).await.map_err(|e| e.to_string())
}
