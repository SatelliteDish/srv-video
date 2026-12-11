//! Your accounts: the panel at the bottom of the sidebar (in both modes), the profile menu it
//! opens, and the account pages (settings, new account, import, and setting up another device).
//!
//! An account is an RSA keypair; its fingerprint is your id on every host. You can keep
//! several on this computer and switch between them. Watching needs none; hosting,
//! commenting and rating need one.
use iced::{
    Alignment::Center,
    Element,
    Length::Fill,
    Task,
    widget::{button, column, container, row, rule, scrollable, space, text, text_input},
};
use srv_core::account::{self, ANONYMOUS, Account, Profiles, profiles::Added};
use std::path::PathBuf;

use crate::{icon, transfer, ui};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Settings,
    New,
    Import,
    Transfer,
}

#[derive(Debug, Default)]
pub struct AccountState {
    profiles: Vec<Account>,
    active: Option<Account>,
    loaded: bool,
    menu_open: bool,
    page: Option<Page>,
    /// The settings page's username field.
    username: String,
    new_name: String,
    import_name: String,
    /// The picked key file and its contents.
    import_key: Option<(PathBuf, String)>,
    /// A key is being generated.
    busy: bool,
    status: Option<Result<String, String>>,
    transfer: transfer::State,
}

#[derive(Debug, Clone)]
pub enum Message {
    Loaded(Result<(Vec<Account>, Option<Account>), String>),
    ToggleMenu,
    Switch(String),
    OpenPage(Page),
    ClosePage,
    Username(String),
    Save,
    NewName(String),
    Create,
    Created(Result<Account, String>),
    ImportName(String),
    PickKey,
    KeyPicked(Option<(PathBuf, Result<String, String>)>),
    Import,
    Copy(String),
    Export,
    Exported(Result<Option<PathBuf>, String>),
    Transfer(transfer::Message),
}

/// Reads the stored accounts; run off the UI thread.
pub fn load() -> Task<Message> {
    Task::perform(
        ui::blocking(|| {
            let profiles = Profiles::open().map_err(|e| e.to_string())?;
            Ok((profiles.list().map_err(|e| e.to_string())?, profiles.active().map_err(|e| e.to_string())?))
        }),
        Message::Loaded,
    )
}

fn name_or_none(name: &str) -> Option<String> {
    Some(name.trim().to_string()).filter(|s| !s.is_empty())
}

impl AccountState {
    pub fn active(&self) -> Option<&Account> {
        self.active.as_ref()
    }

    pub fn is_page_open(&self) -> bool {
        self.page.is_some()
    }

    pub fn close_page(&mut self) {
        self.page = None;
        // Whatever it was doing, nobody can see it any more.
        self.transfer = transfer::State::default();
    }

    /// Opens the profile menu, e.g. when something needs an account.
    pub fn open_menu(&mut self) {
        self.menu_open = true;
    }

    fn set_active(&mut self, account: Option<Account>) {
        self.username = account.as_ref().and_then(|a| a.username.clone()).unwrap_or_default();
        self.active = account;
    }

    /// Re-reads the list after a change, keeping `active`.
    fn refresh(&mut self) {
        match Profiles::open().and_then(|p| p.list()) {
            Ok(list) => self.profiles = list,
            Err(e) => self.status = Some(Err(format!("Could not list your accounts: {e}"))),
        }
    }

    /// Stores a new or imported account and switches to it.
    fn add(&mut self, account: Account) -> Result<Added, String> {
        let added = Profiles::open().and_then(|p| p.add(account.clone())).map_err(|e| e.to_string())?;
        self.set_active(Some(account));
        self.refresh();
        Ok(added)
    }

    pub fn update(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::Loaded(Ok((profiles, active))) => {
                self.profiles = profiles;
                self.set_active(active);
                self.loaded = true;
            }
            Message::Loaded(Err(e)) => {
                self.loaded = true;
                self.status = Some(Err(format!("Could not load your accounts: {e}")));
                self.page = Some(Page::Settings);
            }
            Message::ToggleMenu => self.menu_open = !self.menu_open,
            Message::Switch(fingerprint) => {
                self.menu_open = false;
                let Some(account) = self.profiles.iter().find(|a| a.fingerprint() == fingerprint).cloned() else {
                    return Task::none();
                };
                match Profiles::open().and_then(|p| p.set_active(&fingerprint)) {
                    Ok(()) => {
                        self.set_active(Some(account));
                        self.status = None;
                    }
                    Err(e) => self.status = Some(Err(format!("Could not switch accounts: {e}"))),
                }
            }
            Message::OpenPage(page) => {
                self.menu_open = false;
                self.status = None;
                self.close_page();
                self.page = Some(page);
                if page == Page::Transfer {
                    return self.transfer.open().map(Message::Transfer);
                }
            }
            Message::Transfer(msg) => return self.transfer.update(msg).map(Message::Transfer),
            Message::ClosePage => self.close_page(),
            Message::Username(v) => self.username = v,
            Message::Save => {
                let Some(account) = &mut self.active else { return Task::none() };
                account.username = name_or_none(&self.username);
                self.status = Some(account.save().map(|()| "Saved".into()).map_err(|e| e.to_string()));
                self.refresh();
            }
            Message::NewName(v) => self.new_name = v,
            Message::Create => {
                if self.busy {
                    return Task::none();
                }
                self.busy = true;
                self.status = None;
                let name = name_or_none(&self.new_name);
                return Task::perform(
                    ui::blocking(move || {
                        let mut account = Account::new().map_err(|e| e.to_string())?;
                        account.username = name;
                        Ok(account)
                    }),
                    Message::Created,
                );
            }
            Message::Created(result) => {
                self.busy = false;
                match result.and_then(|account| self.add(account)) {
                    Ok(_) => {
                        self.new_name.clear();
                        self.page = Some(Page::Settings);
                        self.status = Some(Ok("Account created. Export its key to back it up.".into()));
                    }
                    Err(e) => self.status = Some(Err(format!("Could not create the account: {e}"))),
                }
            }
            Message::ImportName(v) => self.import_name = v,
            Message::PickKey => return Task::perform(pick_key(), Message::KeyPicked),
            Message::KeyPicked(None) => {}
            Message::KeyPicked(Some((path, Ok(pem)))) => {
                self.status = None;
                self.import_key = Some((path, pem));
            }
            Message::KeyPicked(Some((path, Err(e)))) => {
                self.status = Some(Err(format!("Could not read {}: {e}", path.display())));
            }
            Message::Import => {
                let Some((_, pem)) = &self.import_key else { return Task::none() };
                let mut account = match Account::import_private_key(pem) {
                    Ok(account) => account,
                    Err(e) => {
                        self.status = Some(Err(format!("That file isn't a usable private key ({e})")));
                        return Task::none();
                    }
                };
                account.username = name_or_none(&self.import_name);
                match self.add(account) {
                    Ok(added) => {
                        self.import_name.clear();
                        self.import_key = None;
                        self.page = Some(Page::Settings);
                        self.status = Some(Ok(match added {
                            Added::New => "Account imported".into(),
                            Added::Existing => "That account was already here; switched to it with the new name".into(),
                        }));
                    }
                    Err(e) => self.status = Some(Err(format!("Could not import the account: {e}"))),
                }
            }
            Message::Copy(value) => {
                self.status = Some(Ok("Copied to the clipboard".into()));
                return iced::clipboard::write(value);
            }
            Message::Export => {
                let Some(account) = &self.active else { return Task::none() };
                let pem = match account.export_private_key() {
                    Ok(pem) => pem,
                    Err(e) => {
                        self.status = Some(Err(e.to_string()));
                        return Task::none();
                    }
                };
                return Task::perform(export(pem), Message::Exported);
            }
            Message::Exported(result) => {
                self.status = match result {
                    Ok(Some(path)) => Some(Ok(format!("Private key saved to {}. Keep it secret.", path.display()))),
                    Ok(None) => None,
                    Err(e) => Some(Err(e)),
                }
            }
        }
        Task::none()
    }

    /// The bottom-of-sidebar panel, with the profile menu above it when open.
    pub fn panel(&self) -> Element<'_, Message> {
        let (name, detail) = match &self.active {
            Some(a) => (a.display_name().to_string(), account::short_fingerprint(&a.fingerprint())),
            None if !self.loaded => ("Loading…".into(), String::new()),
            None => ("No account".into(), "Watching anonymously".into()),
        };
        let current = button(
            row![
                ui::glyph(icon::user()),
                column![text(ui::truncate(&name, 22)).size(14), ui::subtle(detail)].width(Fill),
                ui::glyph(icon::chevrons_up_down()).color(ui::GRAY),
            ]
            .spacing(8)
            .align_y(Center),
        )
        .width(Fill)
        .style(button::text)
        .on_press_maybe(self.loaded.then_some(Message::ToggleMenu));

        let mut panel = column![].spacing(6);
        if self.menu_open {
            panel = panel.push(self.menu());
        }
        panel.push(container(current).padding(2).style(container::rounded_box)).into()
    }

    fn menu(&self) -> Element<'_, Message> {
        let active = self.active.as_ref().map(Account::fingerprint);
        let profiles = self.profiles.iter().map(|a| {
            let fingerprint = a.fingerprint();
            let is_active = active.as_deref() == Some(fingerprint.as_str());
            let mark: Element<'_, Message> =
                if is_active { ui::glyph(icon::check()).into() } else { space().width(16).into() };
            button(
                row![
                    mark,
                    column![
                        text(ui::truncate(a.display_name(), 22)).size(14),
                        ui::subtle(account::short_fingerprint(&fingerprint)),
                    ]
                ]
                .spacing(8)
                .align_y(Center),
            )
            .width(Fill)
            .style(button::text)
            .on_press(Message::Switch(fingerprint))
            .into()
        });

        let item = |glyph, label, page| ui::menu_item(glyph, label, false, None, Message::OpenPage(page));
        let mut menu = column![].extend(profiles).spacing(2);
        if !self.profiles.is_empty() {
            menu = menu.push(rule::horizontal(1));
        }
        menu = menu.push(item(icon::user_plus(), "New account…", Page::New)).push(item(icon::key(), "Import account…", Page::Import))
            .push(item(icon::smartphone(), "Other devices…", Page::Transfer));
        if self.active.is_some() {
            menu = menu.push(item(icon::settings(), "Account settings", Page::Settings));
        }
        container(menu).padding(6).width(Fill).style(container::bordered_box).into()
    }

    pub fn page(&self) -> Element<'_, Message> {
        let content = match self.page {
            Some(Page::New) => self.new_page(),
            Some(Page::Import) => self.import_page(),
            Some(Page::Transfer) => column![Self::header("Other devices"), self.transfer.view().map(Message::Transfer)],
            _ => self.settings_page(),
        };
        let status = self.status.as_ref().map(|s| match s {
            Ok(m) => ui::notice(icon::check(), m.as_str()),
            Err(e) => ui::notice(icon::alert(), e.as_str()),
        });
        scrollable(container(content.push(status).spacing(ui::SPACING + 4).max_width(720)).padding(ui::PAGE_PADDING)).into()
    }

    fn header<'a>(title: &'a str) -> Element<'a, Message> {
        row![ui::heading(title).width(Fill), button(text("Close")).on_press(Message::ClosePage)].align_y(Center).into()
    }

    fn new_page(&self) -> iced::widget::Column<'_, Message> {
        let create = (!self.busy).then_some(Message::Create);
        column![
            Self::header("New account"),
            ui::subtle("Creates a new keypair on this computer. Hosts know you by its fingerprint."),
            ui::field(
                "Name",
                text_input(ANONYMOUS, &self.new_name).on_input(Message::NewName).on_submit_maybe(create.clone()),
            ),
            ui::subtle("Shown on your comments. You can change it later; it updates on a host the next time you comment there."),
            ui::icon_button(icon::user_plus(), if self.busy { "Creating…" } else { "Create account" }, create)
                .style(button::primary),
        ]
    }

    fn import_page(&self) -> iced::widget::Column<'_, Message> {
        let picked = match &self.import_key {
            Some((path, _)) => text(path.display().to_string()).size(13),
            None => ui::subtle("No file chosen"),
        };
        column![
            Self::header("Import account"),
            ui::subtle("Use a private key exported from srv on another computer. Names aren't part of the key, so choose one here."),
            ui::field(
                "Private key",
                row![ui::icon_button(icon::folder_open(), "Choose key file…", Some(Message::PickKey)), picked]
                    .spacing(10)
                    .align_y(Center),
            ),
            ui::field("Name", text_input(ANONYMOUS, &self.import_name).on_input(Message::ImportName)),
            ui::icon_button(icon::key(), "Import account", self.import_key.is_some().then_some(Message::Import))
                .style(button::primary),
        ]
    }

    fn settings_page(&self) -> iced::widget::Column<'_, Message> {
        let Some(account) = &self.active else {
            return column![
                Self::header("Account"),
                ui::subtle("You don't have an account on this computer yet. Watching doesn't need one; hosting, commenting and rating do."),
                row![
                    ui::icon_button(icon::user_plus(), "New account…", Some(Message::OpenPage(Page::New))),
                    ui::icon_button(icon::key(), "Import account…", Some(Message::OpenPage(Page::Import))),
                ]
                .spacing(8),
            ];
        };
        let fingerprint = account.fingerprint();
        let public_key = account::public_key_to_pem(&account.public_key());
        column![
            Self::header("Account"),
            ui::subtle("Your account is a keypair stored on this computer. Hosts know you by its fingerprint."),
            ui::field(
                "Name",
                row![
                    text_input(ANONYMOUS, &self.username).on_input(Message::Username).on_submit(Message::Save),
                    button(text("Save")).on_press(Message::Save),
                ]
                .spacing(8),
            ),
            ui::field(
                "Fingerprint",
                row![
                    text(fingerprint.clone()).font(iced::Font::MONOSPACE).size(13).width(Fill),
                    ui::icon_button(icon::copy(), "Copy", Some(Message::Copy(fingerprint))),
                ]
                .spacing(8)
                .align_y(Center),
            ),
            ui::field(
                "Public key",
                column![
                    text(public_key.clone()).font(iced::Font::MONOSPACE).size(11),
                    ui::icon_button(icon::copy(), "Copy public key", Some(Message::Copy(public_key))),
                ]
                .spacing(8),
            ),
            ui::field(
                "Back up",
                column![
                    ui::subtle("Anyone with this file can act as you. Losing it loses the account and the feeds it owns."),
                    ui::icon_button(icon::folder_open(), "Export private key…", Some(Message::Export)),
                ]
                .spacing(8),
            ),
        ]
    }
}

async fn pick_key() -> Option<(PathBuf, Result<String, String>)> {
    let file = rfd::AsyncFileDialog::new()
        .set_title("Import private key")
        .add_filter("Private key", &["pem"])
        .pick_file()
        .await?;
    let path = file.path().to_path_buf();
    let contents = read_file(&path).await;
    Some((path, contents))
}

async fn read_file(path: &std::path::Path) -> Result<String, String> {
    let path = path.to_path_buf();
    ui::blocking(move || std::fs::read_to_string(&path).map_err(|e| e.to_string())).await
}

async fn export(pem: String) -> Result<Option<PathBuf>, String> {
    let Some(file) = rfd::AsyncFileDialog::new()
        .set_title("Export private key")
        .set_file_name("srv-account.pem")
        .save_file()
        .await
    else {
        return Ok(None);
    };
    let path = file.path().to_path_buf();
    srv_core::dirs::write_atomic(&path, pem.as_bytes(), true).map_err(|e| e.to_string())?;
    Ok(Some(path))
}
