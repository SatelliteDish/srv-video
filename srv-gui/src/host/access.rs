//! The Access page: who can see the selected feed.
//!
//! Public feeds use a block list; private and teaser feeds an allow list. Both lists are kept,
//! and the page edits the one the current mode uses. Lists can be imported from and exported
//! to CSV or JSON files, to connect them with other tools.
use iced::{
    Alignment::Center,
    Element,
    Length::Fill,
    Task,
    widget::{button, checkbox, column, container, radio, row, scrollable, text, text_input},
};
use srv_core::{
    api::access::{Access, AccessEntry, AccessLists, ListKind},
    host::access::{self, Format},
};
use std::path::PathBuf;

use super::Ctx;
use crate::{icon, ui};

#[derive(Debug, Default)]
pub struct State {
    feed: Option<String>,
    lists: Option<AccessLists>,
    loading: bool,
    busy: bool,
    fingerprint: String,
    note: String,
    notice: Option<Result<String, String>>,
}

/// The mode radio buttons; teaser is a checkbox under Private.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Visibility {
    Public,
    Private,
}

#[derive(Debug, Clone)]
pub enum Message {
    Loaded(String, Result<AccessLists, String>),
    SetMode(Access),
    Fingerprint(String),
    Note(String),
    Add,
    Remove(String),
    Saved(Result<AccessLists, String>, String),
    Import,
    Imported(Option<(PathBuf, Result<Vec<AccessEntry>, String>)>),
    Export,
    Exported(Result<Option<PathBuf>, String>),
    Copy(String),
}

fn wrap(msg: Message) -> super::Message {
    super::Message::Access(msg)
}

fn pick(v: Visibility) -> super::Message {
    wrap(Message::SetMode(match v {
        Visibility::Public => Access::Public,
        Visibility::Private => Access::Private,
    }))
}

fn list_name(kind: ListKind) -> &'static str {
    match kind {
        ListKind::Block => "Blocked accounts",
        ListKind::Allow => "Allowed accounts",
    }
}

fn accounts(n: usize) -> String {
    if n == 1 { "1 account".into() } else { format!("{n} accounts") }
}

impl State {
    /// Loads the selected feed's lists.
    pub fn load(&mut self, ctx: &Ctx) -> Task<super::Message> {
        let (Some(client), Some(feed)) = (ctx.client.cloned(), ctx.feed.map(|f| f.slug.clone())) else {
            self.lists = None;
            self.feed = None;
            return Task::none();
        };
        if self.feed.as_deref() != Some(feed.as_str()) {
            self.lists = None;
            self.notice = None;
        }
        self.feed = Some(feed.clone());
        self.loading = true;
        Task::perform(
            async move {
                let result = client.access_lists(&feed).await.map_err(|e| e.to_string());
                (feed, result)
            },
            |(feed, r)| wrap(Message::Loaded(feed, r)),
        )
    }

    fn active(&self) -> Option<(ListKind, &[AccessEntry])> {
        let lists = self.lists.as_ref()?;
        let kind = ListKind::for_access(lists.access);
        Some((kind, lists.get(kind)))
    }

    /// Saves `entries` as the active list.
    fn save_list(&mut self, ctx: &Ctx, entries: Vec<AccessEntry>, done: String) -> Task<super::Message> {
        let (Some(client), Some(feed), Some((kind, _))) = (ctx.client.cloned(), self.feed.clone(), self.active()) else {
            return Task::none();
        };
        self.busy = true;
        Task::perform(
            async move { client.set_access_list(&feed, kind, &entries).await.map_err(|e| e.to_string()) },
            move |r| wrap(Message::Saved(r, done.clone())),
        )
    }

    pub fn update(&mut self, msg: Message, ctx: &Ctx) -> Task<super::Message> {
        match msg {
            Message::Loaded(feed, result) => {
                if self.feed.as_deref() == Some(feed.as_str()) {
                    self.loading = false;
                    match result {
                        Ok(lists) => self.lists = Some(lists),
                        Err(e) => self.notice = Some(Err(e)),
                    }
                }
            }
            Message::SetMode(mode) => {
                let (Some(client), Some(feed)) = (ctx.client.cloned(), self.feed.clone()) else { return Task::none() };
                self.busy = true;
                let done = match mode {
                    Access::Public => "The feed is public; blocked accounts can't comment or rate",
                    Access::Private => "The feed is private: only allowed accounts can see it",
                    Access::Teaser => "Teaser: anyone can see the feed, only allowed accounts can watch",
                };
                return Task::perform(
                    async move { client.set_access(&feed, mode).await.map_err(|e| e.to_string()) },
                    move |r| wrap(Message::Saved(r, done.into())),
                );
            }
            Message::Fingerprint(v) => self.fingerprint = v,
            Message::Note(v) => self.note = v,
            Message::Add => {
                let Some((kind, current)) = self.active() else { return Task::none() };
                let fingerprint = match access::normalize_fingerprint(&self.fingerprint) {
                    Ok(fp) => fp,
                    Err(e) => {
                        self.notice = Some(Err(e.to_string()));
                        return Task::none();
                    }
                };
                let entry = AccessEntry { fingerprint, note: self.note.trim().to_string() };
                let (entries, _) = access::merge(current, vec![entry]);
                self.fingerprint.clear();
                self.note.clear();
                let done = match kind {
                    ListKind::Block => "Blocked",
                    ListKind::Allow => "Allowed",
                };
                return self.save_list(ctx, entries, done.into());
            }
            Message::Remove(fingerprint) => {
                let Some((_, current)) = self.active() else { return Task::none() };
                let entries = current.iter().filter(|e| e.fingerprint != fingerprint).cloned().collect();
                return self.save_list(ctx, entries, "Removed".into());
            }
            Message::Saved(result, done) => {
                self.busy = false;
                match result {
                    Ok(lists) => {
                        self.lists = Some(lists);
                        self.notice = Some(Ok(done));
                    }
                    Err(e) => self.notice = Some(Err(e)),
                }
            }
            Message::Import => return Task::perform(pick_import(), |r| wrap(Message::Imported(r))),
            Message::Imported(None) => {}
            Message::Imported(Some((path, Err(e)))) => {
                self.notice = Some(Err(format!("Couldn't import {}: {e}", path.display())));
            }
            Message::Imported(Some((_, Ok(incoming)))) => {
                let Some((_, current)) = self.active() else { return Task::none() };
                let read = incoming.len();
                let (entries, added) = access::merge(current, incoming);
                let done = format!("Imported {}: {} new", accounts(read), accounts(added));
                return self.save_list(ctx, entries, done);
            }
            Message::Export => {
                let (Some(feed), Some((kind, entries))) = (self.feed.clone(), self.active()) else { return Task::none() };
                return Task::perform(export(format!("{feed}-{kind}.csv"), entries.to_vec()), |r| wrap(Message::Exported(r)));
            }
            Message::Exported(result) => {
                self.notice = match result {
                    Ok(Some(path)) => Some(Ok(format!("Saved to {}", path.display()))),
                    Ok(None) => None,
                    Err(e) => Some(Err(e)),
                }
            }
            Message::Copy(fingerprint) => {
                self.notice = Some(Ok("Fingerprint copied".into()));
                return iced::clipboard::write(fingerprint);
            }
        }
        Task::none()
    }

    pub fn view<'a>(&'a self, ctx: Ctx<'a>) -> Element<'a, super::Message> {
        let title = ctx.feed.map_or("Access", |f| f.fields.title.as_str());
        let mut page = column![
            row![ui::heading(title).width(Fill), ui::subtle("Access")].align_y(Center),
        ]
        .spacing(ui::SPACING + 4)
        .max_width(820);
        if let Some(notice) = &self.notice {
            page = page.push(match notice {
                Ok(m) => ui::notice(icon::check(), m.as_str()),
                Err(e) => ui::notice(icon::alert(), e.as_str()),
            });
        }
        let Some(lists) = &self.lists else {
            let message = if self.loading { "Loading…" } else { "Couldn't load this feed's access settings" };
            return page.push(ui::subtle(message)).into();
        };

        page = page.push(self.mode_view(lists.access)).push(self.list_view(lists));
        scrollable(page.padding(iced::padding::right(12))).into()
    }

    fn mode_view(&self, current: Access) -> Element<'_, super::Message> {
        let selected = if current.members_only() { Visibility::Private } else { Visibility::Public };
        let idle = !self.busy;
        let mut mode = column![
            radio("Public: anyone can watch. Blocked accounts can't comment or rate, and what they posted is hidden.", Visibility::Public, Some(selected), pick),
            radio("Private: only allowed accounts can see the feed and its videos.", Visibility::Private, Some(selected), pick),
        ]
        .spacing(8);
        if current.members_only() {
            mode = mode.push(
                container(
                    checkbox(current == Access::Teaser)
                        .label("Teaser: show titles, descriptions and thumbnails to everyone; only allowed accounts can watch")
                        .on_toggle_maybe(idle.then_some(|t| wrap(Message::SetMode(if t { Access::Teaser } else { Access::Private })))),
                )
                .padding(iced::padding::left(28)),
            );
        }
        ui::field("Who can see this feed", mode)
    }

    fn list_view<'a>(&'a self, lists: &'a AccessLists) -> Element<'a, super::Message> {
        let kind = ListKind::for_access(lists.access);
        let entries = lists.get(kind);
        let other = match kind {
            ListKind::Block => ListKind::Allow,
            ListKind::Allow => ListKind::Block,
        };
        let idle = !self.busy;

        let add_ready = idle && !self.fingerprint.trim().is_empty();
        let add = row![
            text_input("Account fingerprint", &self.fingerprint)
                .on_input(|v| wrap(Message::Fingerprint(v)))
                .on_submit_maybe(add_ready.then_some(wrap(Message::Add)))
                .font(iced::Font::MONOSPACE)
                .width(Fill),
            text_input("Note (optional)", &self.note)
                .on_input(|v| wrap(Message::Note(v)))
                .on_submit_maybe(add_ready.then_some(wrap(Message::Add)))
                .width(200),
            ui::icon_button(icon::plus(), "Add", add_ready.then_some(wrap(Message::Add))),
        ]
        .spacing(8);

        let tools = row![
            ui::subtle(accounts(entries.len())).width(Fill),
            ui::icon_button(icon::folder_open(), "Import…", idle.then_some(wrap(Message::Import))).style(button::secondary),
            ui::icon_button(icon::upload(), "Export…", (!entries.is_empty()).then_some(wrap(Message::Export))).style(button::secondary),
        ]
        .spacing(8)
        .align_y(Center);

        let rows = entries.iter().map(|e| {
            container(
                row![
                    text(&e.fingerprint).font(iced::Font::MONOSPACE).size(12),
                    text(&e.note).size(14).width(Fill),
                    button(ui::glyph(icon::copy())).style(button::text).on_press(wrap(Message::Copy(e.fingerprint.clone()))),
                    button(ui::glyph(icon::trash()))
                        .style(button::text)
                        .on_press_maybe(idle.then(|| wrap(Message::Remove(e.fingerprint.clone())))),
                ]
                .spacing(12)
                .align_y(Center),
            )
            .padding([4, 10])
            .width(Fill)
            .style(container::rounded_box)
            .into()
        });

        let hint = match kind {
            ListKind::Block => "Accounts are identified by fingerprint, shown on their account page.",
            ListKind::Allow => {
                "Accounts are identified by fingerprint, shown on their account page. You and this host's admins always have access."
            }
        };
        let mut section = column![ui::subtle(hint), add, tools].extend(rows).spacing(8);
        let kept = lists.get(other).len();
        if kept > 0 {
            let unused = match other {
                ListKind::Allow => "allowed",
                ListKind::Block => "blocked",
            };
            section = section.push(ui::subtle(format!("{} {unused} are kept, but not used while the feed is {}.", accounts(kept), lists.access)));
        }
        ui::field(list_name(kind), section)
    }
}

/// Picks a .csv or .json file and reads its list.
async fn pick_import() -> Option<(PathBuf, Result<Vec<AccessEntry>, String>)> {
    let file = rfd::AsyncFileDialog::new()
        .set_title("Import accounts")
        .add_filter("Account lists", &["csv", "json"])
        .pick_file()
        .await?;
    let path = file.path().to_path_buf();
    let read = path.clone();
    let result = ui::blocking(move || {
        let format = Format::from_path(&read).map_err(|e| e.to_string())?;
        let bytes = std::fs::read(&read).map_err(|e| e.to_string())?;
        access::parse_entries(&bytes, format).map_err(|e| e.to_string())
    })
    .await;
    Some((path, result))
}

/// Saves a list as CSV or JSON, by the extension chosen.
async fn export(name: String, entries: Vec<AccessEntry>) -> Result<Option<PathBuf>, String> {
    let Some(file) = rfd::AsyncFileDialog::new()
        .set_title("Export accounts")
        .set_file_name(name)
        .add_filter("CSV", &["csv"])
        .add_filter("JSON", &["json"])
        .save_file()
        .await
    else {
        return Ok(None);
    };
    let path = file.path().to_path_buf();
    let write = path.clone();
    ui::blocking(move || {
        let format = Format::from_path(&write).map_err(|e| e.to_string())?;
        let bytes = access::export_entries(&entries, format).map_err(|e| e.to_string())?;
        srv_core::dirs::write_atomic(&write, &bytes, false).map_err(|e| e.to_string())
    })
    .await?;
    Ok(Some(path))
}
