//! Your account: the panel at the bottom of the sidebar (in both modes) and the account page
//! it opens. The account is an RSA keypair; its fingerprint is your id on every host.
use iced::{
    Alignment::Center,
    Element,
    Length::Fill,
    Task,
    widget::{button, column, container, row, scrollable, text, text_input},
};
use srv_core::account::{self, Account};
use std::path::PathBuf;

use crate::{icon, ui};

#[derive(Debug, Default)]
pub struct AccountState {
    account: Option<Account>,
    pub page_open: bool,
    username: String,
    pfp: String,
    description: String,
    status: Option<Result<String, String>>,
}

#[derive(Debug, Clone)]
pub enum Message {
    OpenPage,
    ClosePage,
    Username(String),
    Pfp(String),
    Description(String),
    Save,
    Copy(String),
    Export,
    Exported(Result<Option<PathBuf>, String>),
}

impl AccountState {
    pub fn set(&mut self, account: Account) {
        self.username = account.username.clone().unwrap_or_default();
        self.pfp = account.pfp.clone().unwrap_or_default();
        self.description = account.description.clone().unwrap_or_default();
        self.account = Some(account);
    }

    pub fn update(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::OpenPage => self.page_open = true,
            Message::ClosePage => self.page_open = false,
            Message::Username(v) => self.username = v,
            Message::Pfp(v) => self.pfp = v,
            Message::Description(v) => self.description = v,
            Message::Save => {
                let Some(account) = &mut self.account else { return Task::none() };
                let non_empty = |s: &str| Some(s.trim().to_string()).filter(|s| !s.is_empty());
                account.username = non_empty(&self.username);
                account.pfp = non_empty(&self.pfp);
                account.description = non_empty(&self.description);
                self.status = Some(account.save().map(|()| "Saved".into()).map_err(|e| e.to_string()));
            }
            Message::Copy(value) => {
                self.status = Some(Ok("Copied to the clipboard".into()));
                return iced::clipboard::write(value);
            }
            Message::Export => {
                let Some(account) = &self.account else { return Task::none() };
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

    /// The bottom-of-sidebar panel.
    pub fn panel(&self) -> Element<'_, Message> {
        let (name, id) = match &self.account {
            Some(a) => (
                a.username.clone().unwrap_or_else(|| "Anonymous".into()),
                account::short_fingerprint(&a.fingerprint()),
            ),
            None => ("Loading account…".into(), String::new()),
        };
        container(
            row![
                ui::fixed_square(ui::glyph(icon::user()).size(20), 36.0),
                column![text(name).size(14), ui::subtle(id)].width(Fill),
                button(ui::glyph(icon::settings()))
                    .style(button::text)
                    .on_press_maybe(self.account.as_ref().map(|_| Message::OpenPage)),
            ]
            .spacing(8)
            .align_y(Center),
        )
        .padding(8)
        .style(container::rounded_box)
        .into()
    }

    pub fn page(&self) -> Element<'_, Message> {
        let Some(account) = &self.account else {
            return ui::empty_state(icon::user(), "Loading your account…", None);
        };
        let fingerprint = account.fingerprint();
        let public_key = account::public_key_to_pem(&account.public_key());

        let status = self.status.as_ref().map(|s| match s {
            Ok(m) => ui::notice(icon::check(), m.as_str()),
            Err(e) => ui::notice(icon::alert(), e.as_str()),
        });

        let content = column![
            row![ui::heading("Account").width(Fill), button(text("Close")).on_press(Message::ClosePage)].align_y(Center),
            ui::subtle("Your account is a keypair stored on this computer. Hosts know you by its fingerprint."),
            ui::field("Username", text_input("Anonymous", &self.username).on_input(Message::Username)),
            ui::field("Profile picture URL", text_input("https://…", &self.pfp).on_input(Message::Pfp)),
            ui::field("About you", text_input("", &self.description).on_input(Message::Description)),
            button(text("Save profile")).on_press(Message::Save),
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
        .push(status)
        .spacing(ui::SPACING + 4)
        .max_width(720);

        scrollable(container(content).padding(ui::PAGE_PADDING)).into()
    }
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
