//! The Feed page: create a feed, or edit/delete the one selected in the sidebar.
use iced::{
    Alignment::Center,
    Element,
    Length::Fill,
    Task,
    widget::{button, column, row, scrollable, text, text_input},
};
use srv_core::api::feeds::{FeedFields, FeedInfo};

use super::Ctx;
use crate::{icon, ui};

#[derive(Debug, Default)]
pub struct State {
    /// `None` while creating a new feed.
    editing: Option<String>,
    slug: String,
    /// Whether the slug was typed, rather than suggested from the title.
    slug_edited: bool,
    title: String,
    link: String,
    description: String,
    image: String,
    busy: bool,
    confirm_delete: bool,
    notice: Option<Result<String, String>>,
}

#[derive(Debug, Clone)]
pub enum Message {
    Slug(String),
    Title(String),
    Link(String),
    Description(String),
    Image(String),
    Submit,
    Saved(Result<FeedInfo, String>),
    Delete,
    ConfirmDelete(bool),
    Deleted(Result<(), String>),
    CopyUrl(String),
}

fn wrap(msg: Message) -> super::Message {
    super::Message::Feed(msg)
}

/// A URL-safe slug suggestion: "My Cat Videos!" → "my-cat-videos".
fn suggest_slug(title: &str) -> String {
    let mut slug = String::new();
    for c in title.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.trim_end_matches('-').chars().take(64).collect()
}

impl State {
    pub fn is_creating(&self) -> bool {
        self.editing.is_none()
    }

    pub fn start_create(&mut self) {
        *self = Self::default();
    }

    pub fn edit(&mut self, feed: &FeedInfo) {
        if self.editing.as_deref() == Some(feed.slug.as_str()) && self.busy {
            return;
        }
        let FeedFields { title, link, description, image } = feed.fields.clone();
        *self = Self {
            editing: Some(feed.slug.clone()),
            slug: feed.slug.clone(),
            title,
            link,
            description,
            image: image.unwrap_or_default(),
            ..Self::default()
        };
    }

    fn fields(&self) -> FeedFields {
        FeedFields {
            title: self.title.trim().to_string(),
            link: self.link.trim().to_string(),
            description: self.description.trim().to_string(),
            image: Some(self.image.trim().to_string()).filter(|s| !s.is_empty()),
        }
    }

    pub fn update(&mut self, msg: Message, ctx: &Ctx) -> Task<super::Message> {
        match msg {
            Message::Slug(v) => {
                self.slug = v;
                self.slug_edited = true;
            }
            Message::Title(v) => {
                if self.is_creating() && !self.slug_edited {
                    self.slug = suggest_slug(&v);
                }
                self.title = v;
            }
            Message::Link(v) => self.link = v,
            Message::Description(v) => self.description = v,
            Message::Image(v) => self.image = v,
            Message::Submit => {
                let Some(client) = ctx.client.cloned() else { return Task::none() };
                let (slug, fields, editing) = (self.slug.trim().to_string(), self.fields(), self.editing.is_some());
                self.busy = true;
                return Task::perform(
                    async move {
                        let result = if editing { client.update_feed(&slug, fields).await } else { client.create_feed(&slug, fields).await };
                        result.map_err(|e| e.to_string())
                    },
                    |r| wrap(Message::Saved(r)),
                );
            }
            Message::Saved(result) => {
                self.busy = false;
                match result {
                    Ok(feed) => {
                        let created = self.is_creating();
                        self.edit(&feed);
                        self.notice = Some(Ok(if created { "Feed created" } else { "Saved" }.into()));
                        return Task::done(super::Message::ReloadFeeds(Some(feed.slug)));
                    }
                    Err(e) => self.notice = Some(Err(e)),
                }
            }
            Message::Delete => self.confirm_delete = true,
            Message::ConfirmDelete(false) => self.confirm_delete = false,
            Message::ConfirmDelete(true) => {
                let (Some(client), Some(slug)) = (ctx.client.cloned(), self.editing.clone()) else { return Task::none() };
                self.busy = true;
                return Task::perform(
                    async move { client.delete_feed(&slug).await.map_err(|e| e.to_string()) },
                    |r| wrap(Message::Deleted(r)),
                );
            }
            Message::Deleted(Ok(())) => {
                self.start_create();
                return Task::done(super::Message::ReloadFeeds(None));
            }
            Message::Deleted(Err(e)) => {
                self.busy = false;
                self.confirm_delete = false;
                self.notice = Some(Err(e));
            }
            Message::CopyUrl(url) => {
                self.notice = Some(Ok("Feed URL copied".into()));
                return iced::clipboard::write(url);
            }
        }
        Task::none()
    }

    pub fn view<'a>(&'a self, ctx: Ctx<'a>) -> Element<'a, super::Message> {
        let creating = self.is_creating();
        let input = |placeholder, value: &'a str, msg: fn(String) -> Message| {
            text_input(placeholder, value).on_input(move |v| wrap(msg(v)))
        };

        let mut page = column![ui::heading(if creating { "New feed" } else { "Feed" })].spacing(ui::SPACING + 4).max_width(720);

        if let (false, Some(client)) = (creating, ctx.client) {
            let url = client.public_feed_url(&self.slug);
            page = page.push(ui::field(
                "Viewers follow",
                row![
                    text(url.clone()).font(iced::Font::MONOSPACE).width(Fill),
                    ui::icon_button(icon::copy(), "Copy", Some(wrap(Message::CopyUrl(url)))),
                ]
                .spacing(8)
                .align_y(Center),
            ));
        }

        page = page.push(ui::field("Title", input("My videos", &self.title, Message::Title)));
        if creating {
            page = page
                .push(ui::field("Slug (in the feed's URL; can't be changed later)", input("my-videos", &self.slug, Message::Slug)))
                .push(ui::subtle("Lowercase letters, digits and dashes."));
        }
        page = page
            .push(ui::field("Description", input("What's this feed about?", &self.description, Message::Description)))
            .push(ui::field("Website (optional)", input("https://…", &self.link, Message::Link)))
            .push(ui::field("Image URL (optional)", input("https://…", &self.image, Message::Image)));

        let can_submit = !self.busy && !self.title.trim().is_empty() && !self.slug.trim().is_empty();
        let mut actions = row![button(text(if creating { "Create feed" } else { "Save" })).on_press_maybe(can_submit.then_some(wrap(Message::Submit)))].spacing(8);
        if !creating {
            actions = actions.push(
                button(row![ui::glyph(icon::trash()), text("Delete feed")].spacing(8))
                    .style(button::danger)
                    .on_press_maybe((!self.busy).then_some(wrap(Message::Delete))),
            );
        }
        page = page.push(actions);

        if self.confirm_delete {
            page = page.push(
                column![
                    ui::notice(icon::alert(), format!("Delete \"{}\" and all of its videos? This can't be undone.", self.title)),
                    row![
                        button(text("Delete")).style(button::danger).on_press(wrap(Message::ConfirmDelete(true))),
                        button(text("Keep it")).style(button::secondary).on_press(wrap(Message::ConfirmDelete(false))),
                    ]
                    .spacing(8),
                ]
                .spacing(8),
            );
        }
        if let Some(notice) = &self.notice {
            page = page.push(match notice {
                Ok(m) => ui::notice(icon::check(), m.as_str()),
                Err(e) => ui::notice(icon::alert(), e.as_str()),
            });
        }
        scrollable(page).into()
    }
}

#[cfg(test)]
mod tests {
    use super::suggest_slug;

    #[test]
    fn slugs_from_titles() {
        assert_eq!(suggest_slug("My Cat Videos!"), "my-cat-videos");
        assert_eq!(suggest_slug("  --Hello,   World--  "), "hello-world");
        assert_eq!(suggest_slug("Ünïcode"), "n-code");
        assert_eq!(suggest_slug(""), "");
    }
}
